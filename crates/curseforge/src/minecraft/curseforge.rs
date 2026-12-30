mod pack;
mod resource;

use std::{env, sync::Arc};

use anyhow::{Context as _, Result, ensure};
use reqwest::header::HeaderValue;
use serde::{Deserialize, de::DeserializeOwned};
use url::{Host, Url};

use bamboo_install::valid_filename;
use bamboo_modpack::resources::{ContentKind, valid_zip_name};

pub use super::Resource;
use super::{
    Control, Loader,
    files::{self, CurseForgeAccess},
    transfer,
};
pub use pack::PackRequest;
pub use pack::stage_pack;
pub use pack::{inspect_local as inspect_local_pack, stage_local as stage_local_pack};
pub use resource::stage_resource;
pub use resource::{ResourceRequest, ResourceTarget};

const BASE: &str = "https://api.curseforge.com/v1/";
const MINECRAFT: &str = "432";
pub const PAGE_SIZE: usize = 20;
const MAX_INDEX: usize = 10_000;

#[derive(Clone)]
pub struct Client {
    base: Url,
    access: CurseForgeAccess,
}

// API authorization is scoped to this base. CDN transfers use the
// independent CurseForgeAccess policy and never inherit this header.
impl transfer::SourcePolicy for Client {
    fn allows(&self, url: &Url, redirected: bool) -> bool {
        !redirected
            && url.origin() == self.base.origin()
            && url.path().starts_with(self.base.path())
            && url.username().is_empty()
            && url.password().is_none()
            && url.fragment().is_none()
    }

    fn local(&self) -> bool {
        self.preview()
    }

    fn header(&self) -> Option<(reqwest::header::HeaderName, &HeaderValue)> {
        self.access
            .key()
            .map(|key| (reqwest::header::HeaderName::from_static("x-api-key"), key))
    }
}

// The queue restores transport configuration from the current environment.
impl serde::Serialize for Client {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_unit()
    }
}

impl<'de> Deserialize<'de> for Client {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        <()>::deserialize(deserializer)?;

        Self::from_env()
            .and_then(|client| client.context("配置 CurseForge API Key 或启动本地预览后恢复下载"))
            .map_err(serde::de::Error::custom)
    }
}

impl Client {
    pub fn from_env() -> Result<Option<Self>> {
        if let Some(preview) = env::var_os("BAMBOO_CURSEFORGE_PREVIEW") {
            let origin = Url::parse(preview.to_str().context("本地预览地址无效")?)?;
            let loopback = match origin.host() {
                Some(Host::Ipv4(ip)) => ip.is_loopback(),
                Some(Host::Ipv6(ip)) => ip.is_loopback(),
                _ => false,
            };
            ensure!(
                origin.scheme() == "http" && loopback,
                "CurseForge 预览需使用本机 HTTP 地址"
            );
            ensure!(
                origin.path() == "/"
                    && origin.username().is_empty()
                    && origin.password().is_none()
                    && origin.query().is_none()
                    && origin.fragment().is_none(),
                "CurseForge 预览地址只需主机和端口"
            );
            return Ok(Some(Self {
                base: origin.join("v1/")?,
                access: CurseForgeAccess::Preview(origin),
            }));
        }

        let mut key = match env::var("CURSEFORGE_API_KEY") {
            Ok(key) if !key.trim().is_empty() => key
                .trim()
                .parse::<HeaderValue>()
                .context("CurseForge 凭据格式无效")?,
            Ok(_) | Err(env::VarError::NotPresent) => return Ok(None),
            Err(_) => anyhow::bail!("CurseForge 凭据格式无效"),
        };
        key.set_sensitive(true);

        Ok(Some(Self {
            base: Url::parse(BASE)?,
            access: CurseForgeAccess::Official(key),
        }))
    }

    pub fn preview(&self) -> bool {
        matches!(self.access, CurseForgeAccess::Preview(_))
    }

    fn namespace(&self) -> &'static str {
        if self.preview() {
            "curseforge-preview"
        } else {
            "curseforge"
        }
    }

    pub fn record_id(&self, id: u32) -> String {
        format!("{}:{id}", self.namespace())
    }

    fn url(&self, route: &str) -> Result<Url> {
        Ok(self.base.join(route)?)
    }

    fn request<T: DeserializeOwned>(&self, url: Url, payload: Option<&[u8]>) -> Result<T> {
        let reply = transfer::run(transfer::query(
            url.as_str(),
            transfer::Policy::Source(self),
            payload,
            files::METADATA_LIMIT,
            &Control::default(),
        ))
        .context("请求 CurseForge")?;

        if matches!(reply.status.as_u16(), 401 | 403) {
            anyhow::bail!("CurseForge 未授权此请求");
        }

        serde_json::from_slice(&reply.success()?).context("读取 CurseForge 返回的数据")
    }

    fn get<T: DeserializeOwned>(&self, url: Url) -> Result<T> {
        self.request(url, None)
    }

    pub fn description(&self, id: u32) -> Result<String> {
        let url = self.url(&format!("mods/{id}/description"))?;
        Ok(self.get::<Envelope<String>>(url)?.data)
    }

    pub fn categories(&self, kind: ProjectType) -> Result<Vec<Category>> {
        let mut url = self.url("categories")?;
        url.query_pairs_mut()
            .append_pair("gameId", MINECRAFT)
            .append_pair("classId", &kind.class_id().to_string());
        let mut response: Envelope<Vec<Category>> = self.get(url)?;
        response.data.retain(|category| !category.is_class);

        Ok(response.data)
    }

    pub fn search(&self, search: &Search) -> Result<Page<Project>> {
        let mut url = self.url("mods/search")?;
        let mut query = url.query_pairs_mut();
        query
            .append_pair("gameId", MINECRAFT)
            .append_pair("classId", &search.kind.class_id().to_string())
            .append_pair("searchFilter", &search.query)
            .append_pair("index", &search.offset.to_string())
            .append_pair("pageSize", &PAGE_SIZE.to_string());

        if let Some(game) = &search.game {
            query.append_pair("gameVersion", game);

            if let Some(loader) = search.loader.and_then(loader_type) {
                query.append_pair("modLoaderType", &loader.to_string());
            }
        }

        if let Some(category) = search.category {
            query.append_pair("categoryId", &category.to_string());
        }

        if let Some(sort) = search.sort {
            query
                .append_pair("sortField", &sort.to_string())
                .append_pair("sortOrder", "desc");
        }

        drop(query);
        let mut page: Page<Project> = self.get(url)?;
        page.data.retain(|project| {
            project
                .class_id
                .is_none_or(|id| id == search.kind.class_id())
        });

        Ok(page)
    }

    pub fn versions(
        &self,
        id: u32,
        kind: ProjectType,
        game: Option<&str>,
        loader: Option<Loader>,
    ) -> Result<Vec<Arc<Release>>> {
        let mut versions = Vec::new();
        let mut offset = 0;

        loop {
            let mut url = self.url(&format!("mods/{id}/files"))?;
            {
                let mut query = url.query_pairs_mut();
                query
                    .append_pair("index", &offset.to_string())
                    .append_pair("pageSize", "50");

                if let Some(game) = game {
                    query.append_pair("gameVersion", game);

                    if let Some(loader) = loader.and_then(loader_type) {
                        query.append_pair("modLoaderType", &loader.to_string());
                    }
                }
            }
            let page: Page<Release> = self.get(url)?;
            let total = page.total();
            let count = page.data.len();

            versions.extend(
                page.data
                    .into_iter()
                    .filter(|file| {
                        file.mod_id == id
                            && file.client_file(kind)
                            && game.is_none_or(|game| file.supports_game(game))
                            && (kind != ProjectType::Mod
                                || loader.is_none_or(|loader| file.supports_loader(loader)))
                    })
                    .map(Arc::new),
            );
            offset += count;

            if count == 0 || offset >= total || offset + 50 > MAX_INDEX {
                break;
            }
        }

        versions.sort_by(|a, b| {
            (a.release_type != Some(1))
                .cmp(&(b.release_type != Some(1)))
                .then_with(|| b.file_date.cmp(&a.file_date))
        });

        Ok(versions)
    }

    fn post<T: DeserializeOwned>(&self, route: &str, body: &impl serde::Serialize) -> Result<T> {
        let url = self.url(route)?;
        let payload = serde_json::to_vec(body)?;
        self.request(url, Some(&payload))
    }

    fn required_files(&self, ids: &[u32]) -> Result<Vec<Release>> {
        let response: Envelope<Vec<Release>> =
            self.post("mods/files", &serde_json::json!({ "fileIds": ids }))?;
        Ok(response.data)
    }

    fn required_projects(&self, ids: &[u32]) -> Result<Vec<RequiredProject>> {
        let response: Envelope<Vec<RequiredProject>> =
            self.post("mods", &serde_json::json!({ "modIds": ids }))?;
        Ok(response.data)
    }

    fn required_project(&self, id: u32) -> Result<RequiredProject> {
        let project: Envelope<RequiredProject> = self.get(self.url(&format!("mods/{id}"))?)?;
        ensure!(project.data.id == id, "CurseForge 返回了不匹配的项目");
        Ok(project.data)
    }

    fn file_spec(&self, file: &Release, path: std::path::PathBuf) -> Result<files::FileSpec> {
        ensure!(file.available != Some(false), "「{}」无法下载", file.name);
        let sha1 = file
            .sha1()
            .with_context(|| format!("「{}」缺少 SHA-1", file.name))?;

        let url = if let Some(url) = file.download_url.as_deref().filter(|url| !url.is_empty()) {
            url.to_owned()
        } else {
            let result: Envelope<Option<String>> = self
                .get(self.url(&format!(
                    "mods/{}/files/{}/download-url",
                    file.mod_id, file.id
                ))?)
                .with_context(|| format!("获取「{}」的下载地址", file.name))?;

            result
                .data
                .filter(|url| !url.is_empty())
                .with_context(|| format!("「{}」无可用下载地址", file.name))?
        };

        files::FileSpec::curseforge(
            path,
            file.filename.clone(),
            url,
            sha1.to_owned(),
            file.size,
            self.access.clone(),
        )
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Search {
    pub kind: ProjectType,
    pub query: String,
    pub game: Option<String>,
    pub loader: Option<Loader>,
    pub category: Option<u32>,
    pub sort: Option<u8>,
    pub offset: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ProjectType {
    Pack,
    Mod,
    Content(ContentKind),
    World,
}

impl ProjectType {
    fn class_id(self) -> u32 {
        match self {
            Self::Pack => 4471,
            Self::Mod => 6,
            Self::Content(ContentKind::ResourcePack) => 12,
            Self::Content(ContentKind::Shader) => 6552,
            Self::Content(ContentKind::DataPack) => 6945,
            Self::World => 17,
        }
    }
}

fn loader_type(loader: Loader) -> Option<u8> {
    Some(match loader {
        Loader::Forge => 1,
        Loader::Fabric => 4,
        Loader::Quilt => 5,
        Loader::NeoForge => 6,
        Loader::Vanilla | Loader::OptiFine | Loader::LiteLoader => return None,
    })
}

#[derive(Deserialize)]
struct Envelope<T> {
    data: T,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Pagination {
    total_count: usize,
}

#[derive(Deserialize)]
pub struct Page<T> {
    pub data: Vec<T>,
    pagination: Pagination,
}

impl<T> Page<T> {
    pub fn total(&self) -> usize {
        self.pagination.total_count.min(MAX_INDEX)
    }
}

#[derive(Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Category {
    pub id: u32,
    pub name: String,
    #[serde(default)]
    is_class: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub id: u32,
    pub name: String,
    pub summary: String,
    pub download_count: Option<u64>,
    #[serde(default)]
    pub authors: Vec<ProjectAuthor>,
    class_id: Option<u32>,
    allow_mod_distribution: Option<bool>,
    is_available: Option<bool>,
    #[serde(default)]
    pub categories: Vec<Category>,
    #[serde(default)]
    latest_files_indexes: Vec<FileIndex>,
}

#[derive(Deserialize, serde::Serialize)]
pub struct ProjectAuthor {
    pub name: String,
}

impl Project {
    pub fn downloadable(&self) -> bool {
        self.is_available != Some(false) && self.allow_mod_distribution != Some(false)
    }

    pub fn games(&self, loader: Option<Loader>) -> impl Iterator<Item = &str> {
        self.latest_files_indexes
            .iter()
            .filter(move |index| {
                loader
                    .and_then(loader_type)
                    .is_none_or(|loader| index.mod_loader == Some(loader))
            })
            .map(|index| index.game_version.as_str())
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FileIndex {
    game_version: String,
    mod_loader: Option<u8>,
}

#[derive(Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Release {
    pub id: u32,
    mod_id: u32,
    #[serde(rename = "displayName")]
    pub name: String,
    #[serde(rename = "fileName")]
    pub filename: String,
    #[serde(rename = "fileLength")]
    pub size: u64,
    pub file_date: String,
    release_type: Option<u8>,
    #[serde(default)]
    pub game_versions: Vec<String>,
    #[serde(default)]
    dependencies: Vec<Dependency>,
    #[serde(rename = "isAvailable")]
    available: Option<bool>,
    is_server_pack: Option<bool>,
    download_url: Option<String>,
    #[serde(default)]
    hashes: Vec<Hash>,
}

impl Release {
    fn is_zip(&self) -> bool {
        valid_zip_name(&self.filename)
    }

    fn sha1(&self) -> Option<&str> {
        self.hashes
            .iter()
            .find(|hash| hash.algo == 1 && files::valid_hash(&hash.value))
            .map(|hash| hash.value.as_str())
    }

    fn is_client_pack(&self) -> bool {
        self.client_file(ProjectType::Pack)
    }

    fn client_file(&self, kind: ProjectType) -> bool {
        self.is_server_pack != Some(true)
            && if kind == ProjectType::Mod {
                files::valid_path_component(&self.filename) && valid_filename(&self.filename)
            } else {
                self.is_zip()
            }
    }

    pub fn supports_game(&self, game: &str) -> bool {
        self.game_versions.iter().any(|tag| tag == game)
    }

    pub fn supports_loader(&self, loader: Loader) -> bool {
        loader != Loader::Vanilla
            && self
                .game_versions
                .iter()
                .any(|tag| tag.eq_ignore_ascii_case(loader.label()))
    }

    pub fn shader_loaders(&self) -> Vec<String> {
        ["iris", "optifine", "canvas", "vanilla"]
            .into_iter()
            .filter(|loader| {
                self.game_versions
                    .iter()
                    .any(|tag| tag.eq_ignore_ascii_case(loader))
            })
            .map(str::to_owned)
            .collect()
    }

    pub fn has_required_dependencies(&self) -> bool {
        self.dependencies
            .iter()
            .any(|dependency| dependency.relation_type == Dependency::REQUIRED)
    }

    pub fn usable(&self) -> bool {
        self.available != Some(false)
            && self.sha1().is_some()
            && (1..=files::ARTIFACT_LIMIT).contains(&self.size)
    }
}

#[derive(Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct Dependency {
    mod_id: u32,
    relation_type: u8,
}

impl Dependency {
    const REQUIRED: u8 = 3;
    const INCOMPATIBLE: u8 = 5;
}

#[derive(Deserialize, serde::Serialize)]
struct Hash {
    algo: u8,
    value: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RequiredProject {
    id: u32,
    name: String,
    class_id: Option<u32>,
    allow_mod_distribution: Option<bool>,
    is_available: Option<bool>,
}

#[cfg(test)]
#[path = "../../../../test/core/minecraft/curseforge/api.rs"]
mod api_tests;
