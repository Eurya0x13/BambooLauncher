mod forge;
#[cfg(not(target_os = "android"))]
mod standalone;

use std::{
    cmp::Reverse,
    collections::{BTreeMap, HashMap},
    fs::{self, File},
    io::{self, BufReader},
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
    thread,
};

use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize};
use url::Url;

use super::{
    Control,
    files::{self, FileDigest, FileSpec},
    manifest::{Artifact, Library, Platform, safe_name},
    mirror::Catalog,
    settings::GameDownloadSource,
};

const FABRIC: &str = "https://meta.fabricmc.net/v2/versions/loader";
const QUILT: &str = "https://meta.quiltmc.org/v3/versions/loader";
const FORGE_META: &str = "https://files.minecraftforge.net/net/minecraftforge/forge";
const FORGE_MAVEN: &str = "https://maven.minecraftforge.net/";
const NEO_MAVEN: &str = "https://maven.neoforged.net/releases/";
pub(super) const MOJANG_MAVEN: &str = "https://libraries.minecraft.net/";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Loader {
    #[default]
    Vanilla,
    Fabric,
    Forge,
    NeoForge,
    Quilt,
    OptiFine,
    LiteLoader,
}

impl Loader {
    pub const ALL: [Self; 7] = [
        Self::Vanilla,
        Self::Fabric,
        Self::Forge,
        Self::NeoForge,
        Self::Quilt,
        Self::OptiFine,
        Self::LiteLoader,
    ];

    pub fn installable() -> impl Iterator<Item = Self> {
        Self::ALL.into_iter().filter(|loader| {
            !cfg!(target_os = "android") || !matches!(loader, Self::OptiFine | Self::LiteLoader)
        })
    }

    pub fn label(self) -> &'static str {
        tr!(self.source_label())
    }

    pub fn source_label(self) -> &'static str {
        match self {
            Self::Vanilla => "原版",
            Self::Fabric => "Fabric",
            Self::Forge => "Forge",
            Self::NeoForge => "NeoForge",
            Self::Quilt => "Quilt",
            Self::OptiFine => "OptiFine",
            Self::LiteLoader => "LiteLoader",
        }
    }

    fn meta(self) -> Option<&'static str> {
        match self {
            Self::Fabric => Some(FABRIC),
            Self::Quilt => Some(QUILT),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct LoaderBuild {
    pub version: String,
    pub stable: bool,
    pub recommended: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub struct LoaderSelection {
    pub loader: Loader,
    pub build: String,
    pub java: Option<u8>,
}

pub struct LoaderCatalog {
    game: String,
    agent: ureq::Agent,
    control: Control,
}

impl LoaderCatalog {
    pub fn new(game: String, source: GameDownloadSource) -> Self {
        Self {
            game,
            agent: files::agent(),
            control: Control::with_source(source),
        }
    }

    pub fn builds(&self, loader: Loader) -> Result<Vec<LoaderBuild>> {
        let mut builds = self.available_builds(loader)?;
        if loader == Loader::Forge
            && !builds.is_empty()
            && let Some(version) = self.forge_recommendation()
        {
            LoaderBuild::mark_recommended(&mut builds, &version);
        }
        Ok(builds)
    }

    /// Return installable versions without waiting for optional Forge promotions.
    pub fn available_builds(&self, loader: Loader) -> Result<Vec<LoaderBuild>> {
        fetch_builds(&self.agent, loader, &self.game, &self.control)
    }

    pub fn forge_recommendation(&self) -> Option<String> {
        #[derive(Deserialize)]
        struct Promotions {
            promos: HashMap<String, String>,
        }
        let key = format!("{}-recommended", self.game);
        Catalog::ForgePromos
            .fetch(
                &self.control,
                |bytes| mirror_recommendation(bytes, &key),
                || {
                    let mut value: Promotions = serde_json::from_slice(&files::fetch_metadata(
                        &self.agent,
                        &format!("{FORGE_META}/promotions_slim.json"),
                    )?)?;
                    Ok(value.promos.remove(&key))
                },
            )
            .ok()
            .flatten()
    }
}

impl LoaderBuild {
    pub fn mark_recommended(builds: &mut [Self], version: &str) {
        for build in builds {
            build.recommended = build.version == version
                || build
                    .version
                    .strip_prefix(version)
                    .is_some_and(|rest| rest.starts_with('-'));
        }
    }
}

fn fetch_builds(
    agent: &ureq::Agent,
    loader: Loader,
    game: &str,
    control: &Control,
) -> Result<Vec<LoaderBuild>> {
    safe_name(game)?;
    #[cfg(not(target_os = "android"))]
    if matches!(loader, Loader::OptiFine | Loader::LiteLoader) {
        return standalone::builds(agent, loader, game);
    }
    if let Some(meta) = loader.meta() {
        #[derive(Deserialize)]
        struct MetaBuild {
            version: String,
            stable: Option<bool>,
        }
        #[derive(Deserialize)]
        struct Pair {
            loader: MetaBuild,
        }
        let url = endpoint(meta, &[game])?;
        let pairs: Vec<Pair> = match files::game_metadata(agent, &url, control, |bytes| {
            Ok(serde_json::from_slice(&bytes)?)
        }) {
            Ok(pairs) => pairs,
            Err(error)
                if matches!(
                    error.downcast_ref::<ureq::Error>(),
                    Some(ureq::Error::StatusCode(code))
                        if *code == 404 || (loader == Loader::Fabric && *code == 400)
                ) =>
            {
                return Ok(Vec::new());
            }
            Err(error) => return Err(error),
        };
        let mut builds: Vec<_> = pairs
            .into_iter()
            .filter_map(|pair| {
                let version = pair.loader.version;
                safe_name(&version).ok()?;
                Some(LoaderBuild {
                    stable: pair.loader.stable.unwrap_or_else(|| stable(&version)),
                    version,
                    recommended: false,
                })
            })
            .collect();
        builds.sort_by_cached_key(|build| Reverse(semver::Version::parse(&build.version).ok()));
        return Ok(builds);
    }

    if loader == Loader::Forge {
        if game
            .strip_prefix("1.")
            .and_then(|game| game.split('.').next())
            .and_then(|n| n.parse::<u8>().ok())
            .is_some_and(|n| n < 6)
        {
            return Ok(Vec::new());
        }
        let prefix = format!("{game}-");
        return Catalog::Forge(game).fetch(
            control,
            |bytes| mirror_builds(bytes, game, None),
            || {
                let index: HashMap<String, Vec<String>> = serde_json::from_slice(
                    &files::fetch_metadata(agent, &format!("{FORGE_META}/maven-metadata.json"))?,
                )?;
                Ok(build_list(
                    index
                        .get(game)
                        .into_iter()
                        .flatten()
                        .rev()
                        .filter_map(|value| value.strip_prefix(&prefix)),
                ))
            },
        );
    }
    if loader == Loader::NeoForge {
        let legacy = game == "1.20.1";
        let Some(prefix) = (if legacy {
            Some(format!("{game}-"))
        } else {
            neo_prefix(game)
        }) else {
            return Ok(Vec::new());
        };
        let artifact = if legacy { "forge" } else { "neoforge" };
        return Catalog::NeoForge(game).fetch(
            control,
            |bytes| mirror_builds(bytes, game, Some((&prefix, legacy))),
            || {
                let bytes = files::fetch_metadata(
                    agent,
                    &format!("{NEO_MAVEN}net/neoforged/{artifact}/maven-metadata.xml"),
                )?;
                let index = roxmltree::Document::parse(std::str::from_utf8(&bytes)?)?;
                ensure!(
                    index.root_element().has_tag_name("metadata"),
                    "无效的 NeoForge Maven 元数据"
                );
                let versions: Vec<_> = index
                    .descendants()
                    .filter(|node| node.has_tag_name("version"))
                    .filter_map(|node| node.text())
                    .collect();
                Ok(build_list(versions.into_iter().rev().filter_map(|value| {
                    let suffix = value.strip_prefix(&prefix)?;
                    (!suffix.is_empty()).then_some(if legacy { suffix } else { value })
                })))
            },
        );
    }
    Ok(Vec::new())
}

fn mirror_recommendation(bytes: &[u8], key: &str) -> Result<Option<String>> {
    #[derive(Deserialize)]
    struct Promotion {
        name: String,
        build: Option<Build>,
    }
    #[derive(Deserialize)]
    struct Build {
        version: String,
    }
    let promos: Vec<Promotion> = serde_json::from_slice(bytes)?;
    Ok(promos
        .into_iter()
        .find(|item| item.name == key)
        .and_then(|item| item.build)
        .map(|build| build.version))
}

fn mirror_builds(bytes: &[u8], game: &str, neo: Option<(&str, bool)>) -> Result<Vec<LoaderBuild>> {
    #[derive(Deserialize)]
    struct Entry {
        mcversion: String,
        version: String,
        branch: Option<String>,
    }
    let entries: Vec<Entry> = serde_json::from_slice(bytes)?;
    let mut versions = Vec::new();
    for entry in entries {
        if entry.mcversion != game {
            continue;
        }
        let mut version = entry.version;
        match neo {
            // Legacy NeoForge entries can include the Minecraft version in the coordinate.
            Some((prefix, true)) => {
                version = version.strip_prefix(prefix).unwrap_or(&version).to_owned()
            }
            Some((prefix, false)) if !version.starts_with(prefix) => continue,
            Some(_) => {}
            None => {
                if let Some(branch) = entry.branch.filter(|s| !s.is_empty()) {
                    version.push('-');
                    version.push_str(&branch);
                }
            }
        }
        if version.starts_with(|c: char| c.is_ascii_digit()) && safe_name(&version).is_ok() {
            versions.push(version);
        }
    }
    // BMCLAPI can return builds in ingestion order, including older backfills.
    versions.sort_by_cached_key(|v| {
        Reverse((
            v.split(['.', '-'])
                .map_while(|n| n.parse::<u32>().ok())
                .collect::<Vec<_>>(),
            v.clone(),
        ))
    });
    versions.dedup();
    ensure!(!versions.is_empty(), "BMCLAPI 缺少 {game} 的加载器版本");
    Ok(build_list(versions.iter().map(String::as_str)))
}

fn stable(version: &str) -> bool {
    version.split(['-', '+']).next().is_some_and(|base| {
        let has_prerelease = version
            .to_ascii_lowercase()
            .split(['-', '.', '+'])
            .any(|part| {
                ["alpha", "beta", "rc", "pre", "snapshot"]
                    .iter()
                    .any(|marker| part.starts_with(marker))
            });
        !has_prerelease
            && base
                .bytes()
                .all(|byte| byte.is_ascii_digit() || byte == b'.')
    })
}

fn build_list<'a>(items: impl Iterator<Item = &'a str>) -> Vec<LoaderBuild> {
    items
        .filter(|value| safe_name(value).is_ok())
        .map(|version| LoaderBuild {
            version: version.to_owned(),
            stable: stable(version),
            recommended: false,
        })
        .collect()
}

fn neo_prefix(game: &str) -> Option<String> {
    let mut parts = game.split('.');
    let major: u32 = parts.next()?.parse().ok()?;
    let minor: u32 = parts.next()?.parse().ok()?;
    let patch: Option<u32> = parts.next().map(str::parse).transpose().ok()?;
    if parts.next().is_some() {
        return None;
    }
    if major == 1 {
        if (minor, patch.unwrap_or(0)) < (20, 2) {
            return None;
        }
        Some(format!("{minor}.{}.", patch.unwrap_or(0)))
    } else {
        Some(format!("{major}.{minor}.{}.", patch.unwrap_or(0)))
    }
}

fn endpoint(base: &str, components: &[&str]) -> Result<String> {
    let mut url = Url::parse(base)?;
    url.path_segments_mut()
        .map_err(|_| anyhow::anyhow!("下载地址无效"))?
        .pop_if_empty()
        .extend(components);
    Ok(url.to_string())
}

pub(super) fn coordinate_path(coordinate: &str) -> Result<PathBuf> {
    let (coordinate, extension) = coordinate.split_once('@').unwrap_or((coordinate, "jar"));
    let mut parts = coordinate.split(':');
    let group = parts.next().context("Maven group 缺失")?;
    let name = safe_name(parts.next().context("Maven artifact 缺失")?)?;
    let version = safe_name(parts.next().context("Maven version 缺失")?)?;
    let classifier = parts.next().map(safe_name).transpose()?;
    ensure!(parts.next().is_none(), "无效的 Maven 坐标 {coordinate}");
    let extension = safe_name(extension)?;
    let mut path: PathBuf = group.split('.').map(safe_name).collect::<Result<_>>()?;
    path.push(name);
    path.push(version);
    let classifier = classifier.map_or_else(String::new, |value| format!("-{value}"));
    path.push(format!("{name}-{version}{classifier}.{extension}"));
    Ok(path)
}

fn maven_url(base: &str, path: &Path) -> Result<String> {
    let base = base.replace("http://", "https://");
    let base = if base.starts_with("https://files.minecraftforge.net/maven") {
        FORGE_MAVEN
    } else {
        &base
    };
    let parts: Vec<_> = path
        .iter()
        .map(|part| part.to_str().context("Maven 路径无效"))
        .collect::<Result<_>>()?;
    endpoint(base, &parts)
}

// Maven coordinates without an embedded checksum each require a separate
// request. Resolve them concurrently, retaining declaration order for overrides.
fn resolve_libraries(
    libraries: &[&Library],
    agent: &ureq::Agent,
    fallback: &str,
    control: &Control,
) -> Result<Vec<FileSpec>> {
    let resolve = |library: &&Library| {
        control.checkpoint()?;
        legacy_library(agent, library, fallback, control)
    };
    let workers = libraries
        .iter()
        .filter(|l| !l.checksums.first().is_some_and(|s| files::valid_hash(s)))
        .take(6)
        .count();
    resolve_in_order(libraries, workers, resolve)
}

fn resolve_in_order<T: Sync, U: Send>(
    items: &[T],
    workers: usize,
    resolve: impl Fn(&T) -> Result<U> + Sync,
) -> Result<Vec<U>> {
    if workers < 2 {
        return items.iter().map(resolve).collect();
    }
    let next = AtomicUsize::new(0);
    thread::scope(|scope| {
        let mut handles = Vec::with_capacity(workers);
        for _ in 0..workers {
            handles.push(scope.spawn(|| {
                let mut local = Vec::new();
                loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some(item) = items.get(index) else {
                        break;
                    };
                    let result = resolve(item);
                    if result.is_err() {
                        next.store(items.len(), Ordering::Relaxed);
                    }
                    local.push((index, result));
                }
                local
            }));
        }
        let mut results = Vec::with_capacity(items.len());
        for handle in handles {
            results.extend(
                handle
                    .join()
                    .map_err(|_| anyhow::anyhow!("加载器依赖解析线程异常退出"))?,
            );
        }
        results.sort_unstable_by_key(|(index, _)| *index);
        results.into_iter().map(|(_, result)| result).collect()
    })
}

pub(super) fn legacy_library(
    agent: &ureq::Agent,
    library: &Library,
    fallback: &str,
    control: &Control,
) -> Result<FileSpec> {
    let path = coordinate_path(&library.name)?;
    let base = library
        .url
        .as_deref()
        .filter(|url| !url.is_empty())
        .unwrap_or(MOJANG_MAVEN);
    let url = maven_url(base, &path)?;
    let relative = Path::new("libraries").join(&path);
    if let Some(hash) = library
        .checksums
        .first()
        .filter(|hash| files::valid_hash(hash))
    {
        return Ok(FileSpec::new(
            relative,
            library.name.clone(),
            url,
            hash.clone(),
            None,
        ));
    }
    FileSpec::for_maven(agent, relative.clone(), url, control).or_else(|error| {
        if library.url.is_none() && fallback != MOJANG_MAVEN {
            FileSpec::for_maven(agent, relative, maven_url(fallback, &path)?, control)
        } else {
            Err(error)
        }
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LaunchProfile {
    id: String,
    inherits_from: String,
    main_class: String,
    libraries: Vec<Library>,
}

impl LaunchProfile {
    fn parse(bytes: &[u8], game: &str) -> Result<Self> {
        let profile: Self = serde_json::from_slice(bytes).context("解析加载器启动配置")?;
        safe_name(&profile.id)?;
        ensure!(profile.id != game, "加载器配置不能覆盖原版版本资料");
        ensure!(
            profile.inherits_from == game,
            "加载器配置继承的游戏版本与所选版本不同"
        );
        ensure!(
            !profile.main_class.trim().is_empty(),
            "加载器配置缺少入口类"
        );
        Ok(profile)
    }
}

pub(super) struct Plan {
    pub id: String,
    pub files: Vec<FileSpec>,
    pub script: Option<Script>,
    embedded: BTreeMap<PathBuf, FileDigest>,
    pub(super) profile: Vec<u8>,
}

pub(super) enum Script {
    Forge(forge::Script),
    #[cfg(not(target_os = "android"))]
    OptiFine(standalone::OptiFine),
}

impl Script {
    pub fn run(
        &self,
        root: &Path,
        game: &str,
        vanilla: &Path,
        mappings: Option<&Path>,
        #[cfg(target_os = "android")] required_java: Option<u8>,
        #[cfg(not(target_os = "android"))] runtime: &super::java::Runtime,
        control: &Control,
    ) -> Result<BTreeMap<PathBuf, FileDigest>> {
        match self {
            Self::Forge(script) => script.run(
                root,
                game,
                vanilla,
                mappings,
                #[cfg(target_os = "android")]
                required_java,
                #[cfg(not(target_os = "android"))]
                runtime,
                control,
            ),
            #[cfg(not(target_os = "android"))]
            Self::OptiFine(script) => script.run(root, vanilla, runtime, control),
        }
    }
}

#[derive(Deserialize, Serialize)]
pub(super) struct ProfileIntegrity {
    pub profile: FileDigest,
    pub outputs: BTreeMap<PathBuf, FileDigest>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub downloads: BTreeMap<PathBuf, RecordedDownload>,
}

#[derive(Deserialize, Serialize)]
pub(super) struct RecordedDownload {
    pub digest: FileDigest,
    pub url: String,
}

impl ProfileIntegrity {
    pub fn read(root: &Path, id: &str) -> Result<Option<Self>> {
        let path = integrity_path(root, id);
        let file = match File::open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let record: Self = serde_json::from_reader(BufReader::new(file))
            .with_context(|| format!("读取加载器校验记录 {}", path.display()))?;
        ensure!(
            files::valid_hash(&record.profile.sha1),
            "加载器配置校验值无效"
        );
        for (path, digest) in record.outputs.iter().chain(
            record
                .downloads
                .iter()
                .map(|(path, download)| (path, &download.digest)),
        ) {
            ensure!(
                path.starts_with("libraries")
                    && path
                        .components()
                        .all(|part| matches!(part, Component::Normal(_)))
                    && files::valid_hash(&digest.sha1),
                "加载器产物的校验记录无效：{}",
                path.display()
            );
        }
        Ok(Some(record))
    }

    fn write(&self, root: &Path, id: &str, control: &Control) -> Result<()> {
        let record = serde_json::to_vec(self)?;
        files::publish(
            &integrity_path(root, id),
            &mut record.as_slice(),
            None,
            None,
            control,
        )
        .context("保存版本校验记录")
    }

    pub fn remember_vanilla(root: &Path, id: &str, sha1: &str, control: &Control) -> Result<()> {
        let size = fs::metadata(root.join("versions").join(id).join(format!("{id}.json")))?.len();
        if Self::read(root, id).is_ok_and(|record| {
            record.is_some_and(|record| {
                record.profile.size == size
                    && record.profile.sha1.eq_ignore_ascii_case(sha1)
                    && record.outputs.is_empty()
                    && record.downloads.is_empty()
            })
        }) {
            return Ok(());
        }
        Self {
            profile: FileDigest {
                sha1: sha1.to_owned(),
                size,
            },
            outputs: BTreeMap::new(),
            downloads: BTreeMap::new(),
        }
        .write(root, id, control)
    }
}

fn integrity_path(root: &Path, id: &str) -> PathBuf {
    root.join("versions")
        .join(id)
        .join(format!("{id}.bamboo-integrity.json"))
}

impl Plan {
    pub fn mappings(&self, game: &str, artifact: Option<&Artifact>) -> Result<Option<FileSpec>> {
        if !matches!(&self.script, Some(Script::Forge(script)) if script.needs_mappings()) {
            return Ok(None);
        }
        let artifact = artifact.context("缺少官方客户端映射")?;
        Ok(Some(client_mappings(game, artifact)))
    }

    pub fn write_profile(
        &mut self,
        root: &Path,
        mut generated: BTreeMap<PathBuf, FileDigest>,
        control: &Control,
    ) -> Result<()> {
        let path = root
            .join("versions")
            .join(&self.id)
            .join(format!("{}.json", self.id));
        let profile =
            files::publish_if_damaged(&path, &mut self.profile.as_slice(), None, None, control)
                .context("保存加载器启动配置")?;
        generated.append(&mut self.embedded);
        let mut downloads = BTreeMap::new();
        for file in &self.files {
            let url = file.official_url().context("加载器依赖没有官方来源")?;
            let size = match file.size {
                Some(size) => size,
                None => fs::metadata(root.join(&file.path))?.len(),
            };
            downloads.insert(
                file.path.clone(),
                RecordedDownload {
                    digest: FileDigest {
                        sha1: file.sha1.clone(),
                        size,
                    },
                    url: url.to_owned(),
                },
            );
        }
        ProfileIntegrity {
            profile,
            outputs: generated,
            downloads,
        }
        .write(root, &self.id, control)
    }
}

pub(super) fn client_mappings(game: &str, artifact: &Artifact) -> FileSpec {
    let label = format!("{game}-client-mappings.txt");
    FileSpec::artifact(
        Path::new("versions").join(game).join(&label),
        label,
        artifact.clone(),
    )
}

pub(super) fn prepare(
    agent: &ureq::Agent,
    root: &Path,
    game: &str,
    selection: &LoaderSelection,
    platform: &Platform,
    control: &Control,
) -> Result<Plan> {
    let build = safe_name(&selection.build)?;
    if matches!(selection.loader, Loader::OptiFine | Loader::LiteLoader) {
        #[cfg(target_os = "android")]
        anyhow::bail!(tr!("此独立加载器尚未支持 Android"));
        #[cfg(not(target_os = "android"))]
        return standalone::prepare(
            agent,
            root,
            game,
            selection.loader,
            build,
            platform,
            control,
        );
    }
    if let Some(meta) = selection.loader.meta() {
        let url = endpoint(meta, &[game, build, "profile", "json"])?;
        let (bytes, profile) = files::game_metadata(agent, &url, control, |bytes| {
            let profile = LaunchProfile::parse(&bytes, game)?;
            Ok((bytes, profile))
        })?;
        let libraries: Vec<_> = profile
            .libraries
            .iter()
            .filter(|library| library.supports(platform))
            .collect();
        let mut resolved = BTreeMap::new();
        for spec in resolve_libraries(&libraries, agent, MOJANG_MAVEN, control)? {
            resolved.insert(spec.path.clone(), spec);
        }
        return Ok(Plan {
            id: profile.id,
            profile: bytes,
            files: resolved.into_values().collect(),
            script: None,
            embedded: BTreeMap::new(),
        });
    }

    let (base, group, artifact, build) = match selection.loader {
        Loader::Forge => (
            FORGE_MAVEN,
            "net.minecraftforge",
            "forge",
            format!("{game}-{build}"),
        ),
        Loader::NeoForge if game == "1.20.1" => (
            NEO_MAVEN,
            "net.neoforged",
            "forge",
            format!("{game}-{build}"),
        ),
        Loader::NeoForge => (NEO_MAVEN, "net.neoforged", "neoforge", build.to_owned()),
        _ => anyhow::bail!("无效的加载器"),
    };
    let path = coordinate_path(&format!("{group}:{artifact}:{build}:installer"))?;
    let url = maven_url(base, &path)?;
    let installer = FileSpec::for_maven(agent, Path::new("installers").join(path), url, control)?;
    installer.fetch(agent, root, control, None)?;
    forge::prepare(
        agent,
        root,
        game,
        root.join(&installer.path),
        base,
        platform,
        control,
    )
}

#[cfg(test)]
#[path = "../../../../test/core/minecraft/loaders/mod.rs"]
mod tests;
