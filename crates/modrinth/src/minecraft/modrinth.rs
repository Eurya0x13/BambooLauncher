mod content;
mod install;
mod pack;
mod repair;
mod updates;
mod versions;
pub use install::{InstallRequest, stage_install};
pub use repair::prepare as prepare_repair;
pub use repair::{PreparedRepair, RepairFile, RepairRequest};
pub use versions::{GameVersions, SpecialVersionKind, SupportedGameVersions, game_versions};

#[cfg(test)]
use std::collections::HashMap;
use std::{collections::HashSet, sync::Arc};

pub use super::pack::{PackRecord, StagedPack};
pub use bamboo_modpack::resources::{
    ContentKind, ContentRecord, ContentRelease, InstalledMod, MAX_MODS_PER_INSTALL, PackDirectory,
    StagedContent, StagedMods, stage_content_file, stage_mod_files, valid_content_name,
    valid_zip_name,
};
pub use content::{ContentRequest, shader_loader_name, stage_content};
pub use pack::PackRequest;
pub use pack::export::{ExportFileKind, ExportOptions, ExportPlan, ExportSource};
pub use pack::stage_pack;
pub use pack::update::{
    PackConflictKind, PackFileChange, PackUpdateCatalog, PackUpdatePlan, is_modrinth_pack,
    pack_file_hash, pack_update_catalog, safe_pack_update_path,
};
pub use pack::{inspect_local as inspect_local_pack, stage_local as stage_local_pack};
pub use updates::stage_mod_updates;
pub use updates::{
    ModFingerprints, ModUpdateChecker, ModUpdateInput, ModUpdateRequest, ModVersionCheck,
    StagedModUpdates, identify_mod_file, verify_replacement,
};

use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use url::Url;

use super::{
    Control, Loader, Stage,
    files::{self, FileSpec},
    transfer,
};

const API: &str = "https://api.modrinth.com/v2";
pub const PAGE_SIZE: usize = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProjectType {
    Mod,
    Pack,
    Content(ContentKind),
}

impl ProjectType {
    fn code(self) -> &'static str {
        match self {
            Self::Mod => "mod",
            Self::Pack => "modpack",
            Self::Content(ContentKind::ResourcePack) => "resourcepack",
            Self::Content(ContentKind::Shader) => "shader",
            Self::Content(ContentKind::DataPack) => "datapack",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Search<'a> {
    pub kind: ProjectType,
    pub query: String,
    pub game: Option<String>,
    pub loader: Option<Loader>,
    pub category: Option<&'a str>,
    pub sort: &'a str,
    pub offset: usize,
}

#[derive(Deserialize, serde::Serialize)]
pub struct Page {
    pub hits: Vec<Project>,
    pub total_hits: usize,
}

#[derive(Deserialize, serde::Serialize)]
pub struct Project {
    pub project_id: String,
    pub slug: String,
    pub title: String,
    pub description: String,
    pub icon_url: Option<String>,
    pub author: Option<String>,
    pub downloads: Option<u64>,
    #[serde(default, rename = "versions")]
    pub game_versions: Vec<String>,
    #[serde(default)]
    pub display_categories: Vec<String>,
}

#[derive(Deserialize)]
struct DependencyProject {
    id: String,
    icon_url: Option<String>,
    title: String,
    project_type: String,
    client_side: Option<String>,
}

#[derive(Deserialize, serde::Serialize)]
pub struct Version {
    pub id: String,
    pub project_id: String,
    pub version_number: String,
    pub date_published: String,
    pub version_type: String,
    pub game_versions: Vec<String>,
    pub loaders: Vec<String>,
    environment: Option<String>,
    files: Vec<VersionFile>,
    #[serde(default)]
    dependencies: Vec<Dependency>,
}

#[derive(Deserialize, serde::Serialize)]
pub struct VersionFile {
    pub filename: String,
    pub size: u64,
    url: String,
    primary: bool,
    file_type: Option<String>,
    hashes: Hashes,
}

#[derive(Deserialize, serde::Serialize)]
struct Hashes {
    sha1: String,
    sha512: Option<String>,
}

#[derive(Clone, Deserialize, serde::Serialize)]
struct Dependency {
    project_id: Option<String>,
    version_id: Option<String>,
    file_name: Option<String>,
    dependency_type: String,
}

pub fn loader_code(loader: Loader) -> Option<&'static str> {
    match loader {
        Loader::Vanilla => None,
        Loader::Fabric => Some("fabric"),
        Loader::Forge => Some("forge"),
        Loader::NeoForge => Some("neoforge"),
        Loader::Quilt => Some("quilt"),
        Loader::LiteLoader => Some("liteloader"),
        Loader::OptiFine => None,
    }
}

impl Version {
    pub fn compatible(&self, game: &str, loader: Loader) -> bool {
        loader_code(loader).is_some_and(|code| self.matches(Some(game), Some(code)))
    }

    pub(crate) fn supports_game(&self, game: &str) -> bool {
        self.matches(Some(game), None)
    }

    pub fn supports_content(&self, kind: ContentKind, game: &str) -> bool {
        if kind == ContentKind::DataPack {
            self.matches(Some(game), Some("datapack"))
        } else {
            self.supports_game(game)
        }
    }

    fn matches(&self, game: Option<&str>, loader: Option<&str>) -> bool {
        game.is_none_or(|game| self.game_versions.iter().any(|value| value == game))
            && loader.is_none_or(|loader| self.loaders.iter().any(|value| value == loader))
            && (loader == Some("datapack")
                || !matches!(
                    self.environment.as_deref(),
                    Some("server_only" | "dedicated_server_only")
                ))
    }

    pub fn main_file(&self) -> Option<&VersionFile> {
        self.download_file(ProjectType::Mod)
    }

    pub fn download_file(&self, kind: ProjectType) -> Option<&VersionFile> {
        self.files
            .iter()
            .filter(|file| file.is_installable(kind))
            .min_by_key(|file| !file.primary)
    }

    #[cfg(target_os = "android")]
    pub fn required_filenames(&self) -> impl Iterator<Item = &str> {
        self.dependencies
            .iter()
            .filter(|dep| dep.dependency_type == "required")
            .filter_map(|dep| dep.file_name.as_deref())
    }

    pub fn required_count(&self) -> usize {
        self.dependencies
            .iter()
            .filter(|dependency| dependency.dependency_type == "required")
            .count()
    }
}

impl VersionFile {
    fn is_installable(&self, kind: ProjectType) -> bool {
        let extension = self.filename.to_ascii_lowercase();
        let supported = match kind {
            ProjectType::Mod => {
                valid_mod_filename(&self.filename)
                    && !["-sources.jar", "-javadoc.jar", "-dev.jar"]
                        .into_iter()
                        .any(|suffix| extension.ends_with(suffix))
            }
            ProjectType::Pack => {
                extension.ends_with(".mrpack")
                    && self
                        .hashes
                        .sha512
                        .as_deref()
                        .is_some_and(files::valid_sha512)
            }
            ProjectType::Content(_) => valid_zip_name(&self.filename),
        };
        let file_type = self.file_type.as_deref();
        let main_pack = matches!(kind, ProjectType::Content(ContentKind::ResourcePack))
            && self.primary
            && matches!(
                file_type,
                Some("required-resource-pack" | "optional-resource-pack")
            );

        supported
            && (main_pack || matches!(file_type, None | Some("unknown")))
            && (1..=files::ARTIFACT_LIMIT).contains(&self.size)
            && files::valid_hash(&self.hashes.sha1)
            && files::modrinth_cdn(&self.url)
    }
}

pub use bamboo_install::{valid_filename, valid_mod_filename};

use bamboo_modpack::checked_modrinth_id as checked_id;

fn api<T: DeserializeOwned>(url: &Url) -> Result<T> {
    transfer::run(api_get(url, &Control::default()))
}

async fn api_get<T: DeserializeOwned>(url: &Url, control: &Control) -> Result<T> {
    let bytes = files::official_metadata(url.as_str(), control, None)
        .await
        .context("请求 Modrinth")?;
    serde_json::from_slice(&bytes).context("解析 Modrinth 返回的数据")
}

fn post<T: DeserializeOwned>(
    control: &Control,
    endpoint: &str,
    body: &impl Serialize,
) -> Result<T> {
    let request = serde_json::to_vec(body)?;
    let bytes = transfer::run(transfer::query(
        &format!("{API}/{endpoint}"),
        transfer::Policy::Source(&files::Repository::Official),
        Some(&request),
        files::METADATA_LIMIT,
        control,
    ))
    .context("请求 Modrinth")?
    .success()?;
    serde_json::from_slice(&bytes).context("解析 Modrinth 返回的数据")
}

pub fn search(args: &Search<'_>) -> Result<Page> {
    let games = args.game.as_deref().into_iter().collect::<Vec<_>>();
    transfer::run(search_page(&Control::default(), args, &games, PAGE_SIZE))
}

async fn search_page(
    control: &Control,
    args: &Search<'_>,
    games: &[&str],
    limit: usize,
) -> Result<Page> {
    let mut facets = vec![vec![format!("project_type:{}", args.kind.code())]];
    if args.kind != ProjectType::Content(ContentKind::DataPack) {
        facets.push(vec!["client_side!=unsupported".into()]);
    }

    if !games.is_empty() {
        facets.push(
            games
                .iter()
                .map(|game| format!("versions:{game}"))
                .collect(),
        );
    }

    if let Some(loader) = args.loader.and_then(loader_code) {
        facets.push(vec![format!("categories:{loader}")]);
    }

    if let Some(category) = args.category {
        facets.push(vec![format!("categories:{category}")]);
    }

    let mut url = Url::parse(&format!("{API}/search"))?;
    url.query_pairs_mut()
        .append_pair("query", &args.query)
        .append_pair("facets", &serde_json::to_string(&facets)?)
        .append_pair("index", args.sort)
        .append_pair("limit", &limit.to_string())
        .append_pair("offset", &args.offset.to_string());

    api_get(&url, control).await
}

pub fn pack_game_versions(
    loader: Option<Loader>,
    catalog: &[String],
    initial: bool,
) -> Result<HashSet<String>> {
    if catalog.is_empty() {
        return Ok(HashSet::new());
    }

    let args = Search {
        kind: ProjectType::Pack,
        query: String::new(),
        game: None,
        loader,
        category: None,
        sort: "downloads",
        offset: 0,
    };
    let control = Control::default();

    let mut available: HashSet<_> = if initial {
        transfer::run(search_page(&control, &args, &[], 100))?
            .hits
            .into_iter()
            .flat_map(|project| project.game_versions)
            .collect()
    } else {
        HashSet::new()
    };

    let remaining: Vec<_> = catalog
        .iter()
        .filter(|name| !available.contains(*name))
        .map(String::as_str)
        .collect();

    // Split into at most four independent searches, sharing one host budget.
    let searches = remaining
        .chunks(remaining.len().div_ceil(4).max(64))
        .map(|portion| discover_pack_games(&control, &args, portion));

    for found in transfer::run(futures_util::future::try_join_all(searches))? {
        available.extend(found);
    }

    Ok(available)
}

async fn discover_pack_games(
    control: &Control,
    args: &Search<'_>,
    catalog: &[&str],
) -> Result<HashSet<String>> {
    let mut available = HashSet::<String>::new();
    for batch in catalog.chunks(64) {
        let mut remaining: Vec<_> = batch
            .iter()
            .copied()
            .filter(|name| !available.contains(*name))
            .collect();

        while !remaining.is_empty() {
            let limit = if remaining.len() == 1 { 1 } else { PAGE_SIZE };

            let page = search_page(control, args, &remaining, limit).await?;

            if page.hits.is_empty() {
                break;
            }

            let before = remaining.len();
            available.extend(
                page.hits
                    .into_iter()
                    .flat_map(|project| project.game_versions),
            );
            remaining.retain(|name| !available.contains(*name));
            ensure!(
                remaining.len() < before,
                "Modrinth 返回了不匹配的整合包版本"
            );
        }
    }

    Ok(available)
}

pub fn project_description(project: &str) -> Result<String> {
    #[derive(Deserialize)]
    struct Description {
        id: String,
        body: String,
    }
    let id = checked_id(project)?;
    let details: Description = api(&Url::parse(&format!("{API}/project/{id}"))?)?;
    ensure!(details.id == id, "Modrinth 项目不匹配");
    Ok(details.body)
}

pub fn mod_icon_url(project_id: &str) -> Option<String> {
    let id = checked_id(project_id).ok()?;
    let details: DependencyProject = api(&Url::parse(&format!("{API}/project/{id}")).ok()?).ok()?;

    if details.id != id || details.project_type != "mod" {
        return None;
    }

    details.icon_url.filter(|url| files::modrinth_cdn(url))
}

fn fetch_icon(url: &str) -> Result<Vec<u8>> {
    ensure!(files::modrinth_cdn(url), "Modrinth 图标地址无效");
    files::fetch_bytes(url, 8 * 1024 * 1024)
}

pub fn icon_png(url: &str) -> Result<Vec<u8>> {
    crate::images::thumbnail_png(&fetch_icon(url)?, 128, 128).context("无法解码 Modrinth 图标")
}

/// Bounded source shared by the list and detail pane, retaining the project's
/// centered square crop without baking in either pane's display density.
pub fn icon_artwork(url: &str) -> Result<image::DynamicImage> {
    let image = crate::images::decode(&fetch_icon(url)?).context("无法解码 Modrinth 图标")?;
    let limit = if cfg!(target_os = "android") {
        192
    } else {
        crate::images::MAX_ICON_EDGE
    };

    Ok(icon_source(image, limit))
}

fn icon_source(image: image::DynamicImage, limit: u32) -> image::DynamicImage {
    let (width, height) = (image.width(), image.height());
    let edge = width.min(height);

    let square = if width == height {
        image
    } else {
        image.crop_imm((width - edge) / 2, (height - edge) / 2, edge, edge)
    };

    if edge > limit {
        crate::images::icon_at_size(&square, limit).into()
    } else {
        square.into_rgba8().into()
    }
}

pub fn versions(
    kind: ProjectType,
    project: &str,
    game: Option<&str>,
    loader: Option<Loader>,
) -> Result<Vec<Arc<Version>>> {
    let project = checked_id(project)?;
    let loader = match kind {
        ProjectType::Content(ContentKind::DataPack) => Some("datapack"),
        _ => loader.and_then(loader_code),
    };
    let mut url = Url::parse(&format!("{API}/project/{project}/version"))?;

    {
        let mut query = url.query_pairs_mut();
        query.append_pair("include_changelog", "false");

        if let Some(game) = game {
            query.append_pair("game_versions", &serde_json::to_string(&[game])?);
        }

        if let Some(loader) = loader {
            query.append_pair("loaders", &serde_json::to_string(&[loader])?);
        }
    }
    let mut versions: Vec<Version> = api(&url)?;
    versions.retain(|version| {
        version.project_id == project
            && version.matches(game, loader)
            && version.download_file(kind).is_some()
    });
    versions.sort_by(|a, b| {
        (a.version_type != "release")
            .cmp(&(b.version_type != "release"))
            .then_with(|| b.date_published.cmp(&a.date_published))
    });

    Ok(versions.into_iter().map(Arc::new).collect())
}

pub use bamboo_modpack::ModRecord;

#[cfg(test)]
#[path = "../../../../test/core/minecraft/modrinth.rs"]
mod tests;
