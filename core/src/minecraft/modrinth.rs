mod content;
mod pack;
mod repair;
mod updates;
pub use repair::{PreparedRepair, RepairFile, RepairRequest};

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
};

pub use super::pack::{PackRecord, StagedPack};
pub use content::{
    ContentKind, ContentRecord, ContentRelease, ContentRequest, PackDirectory, StagedContent,
    shader_loader_name, valid_content_name, valid_zip_name,
};
pub(super) use content::{stage_content, stage_content_file};
pub use pack::PackRequest;
pub use pack::export::{ExportFileKind, ExportOptions, ExportPlan, ExportSource};
pub(super) use pack::stage_pack;
pub use pack::update::{
    PackConflictKind, PackFileChange, PackUpdateCatalog, PackUpdatePlan, is_modrinth_pack,
    pack_file_hash, pack_update_catalog, safe_pack_update_path,
};
pub(super) use pack::{inspect_local as inspect_local_pack, stage_local as stage_local_pack};
pub(super) use updates::stage_mod_updates;
pub use updates::{
    ModFingerprints, ModUpdateChecker, ModUpdateInput, ModUpdateRequest, ModVersionCheck,
    StagedModUpdates, identify_mod_file, verify_replacement,
};

use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use tempfile::TempDir;
use url::Url;

use super::{
    Control, Loader, Stage,
    download::batch as fetch_batch,
    files::{self, FileSpec},
    transfer,
};

const API: &str = "https://api.modrinth.com/v2";
pub(super) const MAX_MODS_PER_INSTALL: usize = 64;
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

pub fn valid_filename(name: &str) -> bool {
    name.len() > 4 && name.to_ascii_lowercase().ends_with(".jar") && safe_mod_filename(name)
}

pub fn valid_mod_filename(name: &str) -> bool {
    valid_filename(name)
        || (name.len() > ".litemod".len()
            && name.to_ascii_lowercase().ends_with(".litemod")
            && safe_mod_filename(name))
}

fn safe_mod_filename(name: &str) -> bool {
    !name
        .chars()
        .any(|c| c.is_control() || "<>:\"/\\|?*".contains(c))
}

fn checked_id(id: &str) -> Result<&str> {
    ensure!(
        !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_alphanumeric()),
        "Modrinth 返回了无效的标识"
    );
    Ok(id)
}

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

#[derive(Default)]
pub struct GameVersions {
    pub names: Vec<String>,
    releases: Vec<String>,
    special: HashMap<String, SpecialVersionKind>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SpecialVersionKind {
    Preview,
    Candidate,
    Snapshot,
    Experimental,
    April,
    Legacy,
    Other,
}

impl SpecialVersionKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Preview => "预发布版",
            Self::Candidate => "候选版",
            Self::Snapshot => "快照",
            Self::Experimental => "实验版本",
            Self::April => "愚人节版",
            Self::Legacy => "远古版本",
            Self::Other => "其他版本",
        }
    }

    fn from_version(id: &str, official_type: Option<&str>) -> Option<Self> {
        let lower = id.to_ascii_lowercase();
        let weekly = matches!(
            lower.as_bytes(),
            [
                b'0'..=b'9',
                b'0'..=b'9',
                b'w',
                b'0'..=b'9',
                b'0'..=b'9',
                b'a'..=b'z'
            ]
        );
        let legacy = matches!(lower.as_bytes(), [b'a' | b'b', b'0'..=b'9', ..]);

        if crate::minecraft::is_april_version(id) {
            Some(Self::April)
        } else if lower.contains("-pre") {
            Some(Self::Preview)
        } else if lower.contains("-rc") || lower.contains("-release-candidate") {
            Some(Self::Candidate)
        } else if lower.contains("experimental") {
            Some(Self::Experimental)
        } else if official_type == Some("snapshot") || weekly || lower.contains("-snapshot") {
            Some(Self::Snapshot)
        } else if matches!(
            official_type,
            Some("alpha" | "beta" | "old_alpha" | "old_beta")
        ) || legacy
        {
            Some(Self::Legacy)
        } else if release_order(id).is_some() {
            None
        } else {
            Some(Self::Other)
        }
    }
}

fn release_order(id: &str) -> Option<Vec<u32>> {
    id.split('.')
        .map(str::parse::<u32>)
        .collect::<Result<Vec<_>, _>>()
        .ok()
}

#[derive(serde::Serialize)]
pub struct SupportedGameVersions {
    pub releases: Vec<String>,
    pub special: BTreeMap<SpecialVersionKind, Vec<String>>,
}

impl GameVersions {
    pub fn supported_labels(&self, supported: &[String]) -> SupportedGameVersions {
        let mut remaining: HashSet<_> = supported.iter().map(String::as_str).collect();
        let mut labels = Vec::new();
        let mut run = Vec::new();

        let append_run = |labels: &mut Vec<String>, run: &mut Vec<&str>| {
            if let [first, .., last] = run.as_slice() {
                labels.push(format!("{first}–{last}"));
            } else {
                labels.extend(run.iter().map(|version| (*version).to_owned()));
            }

            run.clear();
        };

        for version in &self.releases {
            if remaining.remove(version.as_str()) {
                run.push(version.as_str());
            } else {
                append_run(&mut labels, &mut run);
            }
        }

        append_run(&mut labels, &mut run);
        let mut special = BTreeMap::<_, Vec<String>>::new();
        for version in supported
            .iter()
            .filter(|version| remaining.remove(version.as_str()))
        {
            match self
                .special
                .get(version)
                .copied()
                .or_else(|| SpecialVersionKind::from_version(version, None))
            {
                Some(kind) => special.entry(kind).or_default().push(version.clone()),
                None => labels.push(version.clone()),
            }
        }

        SupportedGameVersions {
            releases: labels,
            special,
        }
    }
}

pub fn game_versions() -> Result<GameVersions> {
    #[derive(Deserialize)]
    struct Tag {
        version: String,
        version_type: String,
        #[serde(default)]
        date: String,
    }
    let mut tags: Vec<Tag> = api(&Url::parse(&format!("{API}/tag/game_version"))?)?;
    ensure!(!tags.is_empty(), "Modrinth 游戏版本目录为空");
    tags.sort_by(|a, b| b.date.cmp(&a.date));
    let mut seen = HashSet::new();
    tags.retain(|tag| seen.insert(tag.version.clone()));
    let mut releases: Vec<_> = tags
        .iter()
        .filter(|tag| tag.version_type == "release")
        .filter_map(|tag| {
            let order = release_order(&tag.version)?;
            Some((order, tag.version.clone()))
        })
        .collect();
    releases.sort_unstable();
    releases.dedup();
    let special = tags
        .iter()
        .filter_map(|tag| {
            SpecialVersionKind::from_version(&tag.version, Some(&tag.version_type))
                .map(|kind| (tag.version.clone(), kind))
        })
        .collect();

    Ok(GameVersions {
        releases: releases.into_iter().map(|(_, version)| version).collect(),
        names: tags.into_iter().map(|tag| tag.version).collect(),
        special,
    })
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
    let (width, height) = (image.width(), image.height());
    let edge = width.min(height);

    let square = if width == height {
        image
    } else {
        image.crop_imm((width - edge) / 2, (height - edge) / 2, edge, edge)
    };

    Ok(if edge > crate::images::MAX_ICON_EDGE {
        crate::images::icon_at_size(&square, crate::images::MAX_ICON_EDGE).into()
    } else {
        square
    })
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

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct ModRecord {
    pub project_id: String,
    pub version_id: String,
    pub name: String,
    pub version: String,
    pub filename: String,
}

impl ModRecord {
    /// Resolves an installed file to its platform page without guessing from its name.
    /// A CurseForge installation retains its original platform for cross-published mods.
    pub fn project_url(&self, matched_modrinth_id: Option<&str>) -> Option<String> {
        if let Some(id) = self
            .project_id
            .strip_prefix("curseforge:")
            .and_then(|id| id.parse::<std::num::NonZeroU32>().ok())
        {
            return Some(format!("https://www.curseforge.com/projects/{id}"));
        }

        let id = matched_modrinth_id.unwrap_or(&self.project_id);
        Some(format!("https://modrinth.com/mod/{}", checked_id(id).ok()?))
    }

    pub fn local(filename: &str) -> Self {
        Self {
            project_id: format!("local:{filename}"),
            version_id: String::new(),
            name: filename
                .rsplit_once('.')
                .map_or(filename, |(name, _)| name)
                .to_owned(),
            version: String::new(),
            filename: filename.to_owned(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub struct InstalledMod {
    pub record: ModRecord,
    pub enabled: bool,
}

#[derive(Clone, serde::Deserialize, serde::Serialize)]
pub struct InstallRequest {
    pub directory: PathBuf,
    pub game: String,
    pub loader: Loader,
    pub title: String,
    pub version: Arc<Version>,
    pub installed: Vec<InstalledMod>,
}

pub struct StagedMods {
    pub directory: TempDir,
    pub records: Vec<ModRecord>,
}

struct InstallPlan<'a> {
    request: &'a InstallRequest,
    installed: HashMap<&'a str, &'a InstalledMod>,
    control: &'a Control,
    resolved: HashMap<String, String>,
    files: Vec<FileSpec>,
    records: Vec<ModRecord>,
    conflicts: Vec<(String, Dependency)>,
}

impl InstallPlan<'_> {
    fn installed_version(&self, project: &str) -> Option<&InstalledMod> {
        self.installed.get(project).copied()
    }

    fn add(&mut self, title: &str, version: &Version) -> Result<()> {
        self.control.checkpoint()?;
        ensure!(
            version.compatible(&self.request.game, self.request.loader),
            "「{title}」的版本 {} 与目标实例不兼容",
            version.version_number
        );

        if let Some(resolved) = self.resolved.get(&version.project_id) {
            ensure!(resolved == &version.id, "「{title}」需要两个不同的版本");
            return Ok(());
        }

        if let Some(item) = self.installed_version(&version.project_id) {
            ensure!(
                item.record.version_id == version.id && item.enabled,
                "「{title}」需要启用兼容版本 {}，当前为 {}",
                version.version_number,
                item.record.version
            );
            return Ok(());
        }

        ensure!(
            self.resolved.len() < MAX_MODS_PER_INSTALL,
            "此模组的依赖数量过多"
        );
        let file = version.main_file().context("没有可安装的主 JAR 文件")?;
        self.resolved
            .insert(version.project_id.clone(), version.id.clone());

        for dependency in &version.dependencies {
            match dependency.dependency_type.as_str() {
                "required" => self.add_required(dependency)?,
                "incompatible" => self.conflicts.push((title.to_owned(), dependency.clone())),
                _ => {}
            }
        }

        self.files.push(FileSpec::new(
            PathBuf::from(&file.filename),
            file.filename.clone(),
            file.url.clone(),
            file.hashes.sha1.clone(),
            Some(file.size),
        ));
        self.records.push(ModRecord {
            project_id: version.project_id.clone(),
            version_id: version.id.clone(),
            name: title.to_owned(),
            version: version.version_number.clone(),
            filename: file.filename.clone(),
        });

        Ok(())
    }

    fn add_required(&mut self, dependency: &Dependency) -> Result<()> {
        self.control.checkpoint()?;

        if let Some(project) = dependency.project_id.as_deref() {
            if let Some(id) = self.resolved.get(project) {
                ensure!(
                    dependency
                        .version_id
                        .as_ref()
                        .is_none_or(|expected| expected == id),
                    "模组依赖需要同一项目的不同版本"
                );
                return Ok(());
            }

            if let Some(item) = self.installed_version(project) {
                ensure!(
                    item.enabled
                        && dependency
                            .version_id
                            .as_ref()
                            .is_none_or(|expected| expected == &item.record.version_id),
                    "请先启用「{}」的所需版本，当前为 {}",
                    item.record.name,
                    item.record.version
                );
                return Ok(());
            }
        }

        let version = if let Some(id) = dependency.version_id.as_deref() {
            let id = checked_id(id)?;
            let version: Version = api(&Url::parse(&format!("{API}/version/{id}"))?)?;
            ensure!(
                version.id == id
                    && dependency
                        .project_id
                        .as_ref()
                        .is_none_or(|id| id == &version.project_id),
                "Modrinth 返回了不匹配的依赖版本"
            );
            Arc::new(version)
        } else if let Some(project) = dependency.project_id.as_deref() {
            versions(
                ProjectType::Mod,
                project,
                Some(&self.request.game),
                Some(self.request.loader),
            )?
            .into_iter()
            .next()
            .with_context(|| format!("必需依赖 {project} 没有兼容版本"))?
        } else {
            anyhow::bail!(
                "必需依赖 {} 缺少 Modrinth 项目或版本",
                dependency.file_name.as_deref().unwrap_or("（未命名）")
            );
        };

        let project = checked_id(&version.project_id)?;
        let details: DependencyProject = api(&Url::parse(&format!("{API}/project/{project}"))?)?;

        ensure!(
            details.id == project
                && details.project_type == "mod"
                && details.client_side.as_deref() != Some("unsupported"),
            "「{}」无法作为客户端模组安装",
            details.title
        );

        self.add(&details.title, &version)
    }

    fn check_conflicts(&self) -> Result<()> {
        for (title, dependency) in &self.conflicts {
            let matches = |project: &str, version: &str| {
                (dependency.project_id.is_some() || dependency.version_id.is_some())
                    && dependency
                        .project_id
                        .as_deref()
                        .is_none_or(|id| id == project)
                    && dependency
                        .version_id
                        .as_deref()
                        .is_none_or(|id| id == version)
            };
            let planned = self
                .records
                .iter()
                .find(|item| matches(&item.project_id, &item.version_id));
            let installed = self.request.installed.iter().find(|item| {
                item.enabled && matches(&item.record.project_id, &item.record.version_id)
            });

            if let Some(name) = planned
                .map(|item| &item.name)
                .or_else(|| installed.map(|item| &item.record.name))
            {
                anyhow::bail!("「{title}」与「{name}」冲突");
            }
        }

        Ok(())
    }
}

pub(super) fn stage_install(request: InstallRequest, control: &Control) -> Result<StagedMods> {
    let (records, files) = plan_install(&request, control)?;
    stage_mod_files(&request.directory, &files, records, control)
}

fn plan_install(
    request: &InstallRequest,
    control: &Control,
) -> Result<(Vec<ModRecord>, Vec<FileSpec>)> {
    control.stage(Stage::Metadata, None);
    let mut plan = InstallPlan {
        request,
        installed: request
            .installed
            .iter()
            .rev()
            .map(|item| (item.record.project_id.as_str(), item))
            .collect(),
        control,
        resolved: HashMap::new(),
        files: Vec::new(),
        records: Vec::new(),
        conflicts: Vec::new(),
    };
    plan.add(&request.title, &request.version)?;
    plan.check_conflicts()?;
    plan.records.reverse();

    if let Ok(root) = super::data_dir() {
        super::local_mods::LocalModFiles::attach(
            &root,
            Some(&request.directory),
            &mut plan.files,
            control,
        )?;
    }

    Ok((plan.records, plan.files))
}

pub(super) fn stage_mod_files(
    instance: &Path,
    files: &[FileSpec],
    records: Vec<ModRecord>,
    control: &Control,
) -> Result<StagedMods> {
    ensure!(!files.is_empty(), "所选模组已安装");
    let mut filenames = HashSet::new();
    for record in &records {
        ensure!(
            filenames.insert(record.filename.to_lowercase()),
            "多个模组提供相同的文件名 {}",
            record.filename
        );
    }

    let directory = tempfile::Builder::new()
        .prefix(".mod-download-")
        .tempdir_in(instance)
        .context("创建模组下载临时目录")?;
    control.totals(files.len(), files.iter().filter_map(|file| file.size).sum());
    control.stage(Stage::ModFiles, None);
    fetch_batch(directory.path(), control, files)?;
    control.stage(Stage::Save, None);
    control.checkpoint()?;

    Ok(StagedMods { directory, records })
}

#[cfg(test)]
#[path = "../../../test/core/minecraft/modrinth.rs"]
mod tests;

#[cfg(target_os = "android")]
impl Version {
    pub fn android_pack_notes(&self) -> Vec<String> {
        super::diagnostics::android_pack::preview(
            self.dependencies
                .iter()
                .filter(|dep| dep.dependency_type == "required")
                .filter_map(|dep| dep.file_name.as_deref()),
        )
    }
}
