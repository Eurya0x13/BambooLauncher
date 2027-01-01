pub mod download;
pub mod files;
pub mod local_mods;
pub mod mirror;

use anyhow::{Context as _, Result, ensure};
use bamboo_download as transfer;
use bamboo_instance::{
    LoaderSelection,
    manifest::{self, AssetIndex, Manifest, Version, safe_name},
    settings::{self, GameDownloadSource},
};
use files::FileSpec;
use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, File},
    io::{Read as _, Write as _},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

pub const VERSION_MANIFEST: &str =
    "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";
pub const RUNTIME_WORKER: usize = usize::MAX;

use bamboo_platform::private_data_dir;

pub fn versions(source: GameDownloadSource) -> Result<Vec<Version>> {
    version_catalog(&Control::with_source(source))
}

/// Let the instance wizard show the last validated catalog while refreshing.
pub fn cached_versions() -> Option<Vec<Version>> {
    read_version_cache(
        &private_data_dir()
            .ok()?
            .join("minecraft-version-catalog.json"),
    )
}

fn read_version_cache(path: &Path) -> Option<Vec<Version>> {
    let mut bytes = Vec::new();
    File::open(path)
        .ok()?
        .take(files::METADATA_LIMIT + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    parse_version_catalog(&bytes).ok()
}

pub fn version_catalog(control: &Control) -> Result<Vec<Version>> {
    let cache = private_data_dir()
        .ok()
        .map(|dir| dir.join("minecraft-version-catalog.json"));

    with_version_cache(cache.as_deref(), control, || {
        files::game_metadata(VERSION_MANIFEST, control, |bytes| {
            let versions = parse_version_catalog(&bytes)?;
            Ok((bytes, versions))
        })
        .context(tr!("读取 Mojang 官方版本目录"))
    })
}

pub fn parse_version_catalog(bytes: &[u8]) -> Result<Vec<Version>> {
    ensure!(bytes.len() as u64 <= files::METADATA_LIMIT, "版本目录过大");
    let manifest: Manifest =
        serde_json::from_slice(bytes).context(tr!("解析 Mojang 官方版本目录"))?;
    let mut seen = HashSet::new();
    let versions: Vec<_> = manifest
        .versions
        .into_iter()
        .filter(|entry| {
            safe_name(&entry.id).is_ok()
                && files::valid_hash(&entry.sha1)
                && files::official_url(&entry.url)
                && seen.insert(entry.id.clone())
        })
        .collect();

    ensure!(!versions.is_empty(), tr!("Mojang 官方版本目录为空"));

    Ok(versions)
}

fn with_version_cache(
    cache: Option<&Path>,
    control: &Control,
    fetch: impl FnOnce() -> Result<(Vec<u8>, Vec<Version>)>,
) -> Result<Vec<Version>> {
    match fetch() {
        Ok((bytes, versions)) => {
            if let Some(path) = cache
                && let Some(parent) = path.parent()
            {
                let _ = (|| -> Result<()> {
                    fs::create_dir_all(parent)?;
                    let mut staged = tempfile::NamedTempFile::new_in(parent)?;
                    staged.write_all(&bytes)?;
                    staged.as_file().sync_all()?;
                    staged.persist(path)?;

                    Ok(())
                })();
            }

            Ok(versions)
        }
        Err(network) => {
            control.check_cancelled()?;

            if let Some(versions) = cache.and_then(read_version_cache) {
                return Ok(versions);
            }

            Err(network)
        }
    }
}

#[cfg(test)]
#[path = "../../../../test/core/minecraft/version_catalog.rs"]
mod version_catalog_tests;

pub fn is_april_version(id: &str) -> bool {
    matches!(
        id,
        "26w14a"
            | "25w14craftmine"
            | "24w14potato"
            | "23w13a_or_b"
            | "22w13oneblockatatime"
            | "20w14infinite"
            | "3D Shareware v1.34"
            | "1.RV-Pre1"
            | "15w14a"
    )
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    PackArchive,
    #[default]
    Metadata,
    JavaCheck,
    JavaFiles,
    JavaSetup,
    Client,
    Libraries,
    Assets,
    Loader,
    Processors,
    ModFiles,
    ContentFile,
    WorldFiles,
    PackFiles,
    PackOverrides,
    Save,
}

impl From<Stage> for transfer::Priority {
    fn from(stage: Stage) -> Self {
        use transfer::Priority;

        match stage {
            Stage::Metadata | Stage::PackArchive => Priority::Metadata,
            Stage::JavaCheck
            | Stage::JavaFiles
            | Stage::Client
            | Stage::Libraries
            | Stage::Loader => Priority::Launch,
            _ => Priority::Content,
        }
    }
}

impl Stage {
    pub const ALL: [Self; 7 + cfg!(not(target_os = "android")) as usize] = [
        Self::Metadata,
        #[cfg(not(target_os = "android"))]
        Self::JavaCheck,
        Self::Client,
        Self::Libraries,
        Self::Assets,
        Self::Loader,
        Self::Processors,
        Self::Save,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::PackArchive => tr!("下载整合包"),
            Self::Metadata => tr!("读取版本资料"),
            #[cfg(not(target_os = "android"))]
            Self::JavaCheck => tr!("检查本机 Java"),
            #[cfg(target_os = "android")]
            Self::JavaCheck => tr!("检查内置 Java"),
            #[cfg(not(target_os = "android"))]
            Self::JavaFiles => tr!("下载 Java 运行时"),
            #[cfg(target_os = "android")]
            Self::JavaFiles => tr!("解包 Java 运行时"),
            Self::JavaSetup => tr!("安装并验证 Java"),
            Self::Client => tr!("下载客户端"),
            Self::Libraries => tr!("下载依赖库"),
            Self::Assets => tr!("下载游戏资源"),
            Self::Loader => tr!("下载加载器依赖"),
            Self::Processors => tr!("安装加载器"),
            Self::ModFiles => tr!("下载模组文件"),
            Self::ContentFile => tr!("下载内容文件"),
            Self::WorldFiles => tr!("导入存档文件"),
            Self::PackFiles => tr!("下载整合包文件"),
            Self::PackOverrides => tr!("应用整合包配置"),
            Self::Save => tr!("保存实例"),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct Progress {
    pub stage: Stage,
    pub file: Option<String>,
    pub bytes: u64,
    pub total_bytes: u64,
    pub files: usize,
    pub total_files: usize,
    pub pack_runtime: Option<PackRuntime>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct PackRuntime {
    pub game: String,
    pub loader: Option<LoaderSelection>,
}

impl Progress {
    pub fn fraction(&self) -> Option<f32> {
        if self.total_bytes != 0 {
            Some(self.bytes as f32 / self.total_bytes as f32)
        } else {
            (self.total_files != 0).then(|| self.files as f32 / self.total_files as f32)
        }
    }
}

#[derive(Default)]
struct ActiveFile {
    label: String,
    bytes: u64,
    stage: Option<Stage>,
}

#[derive(Default)]
struct ProgressState {
    completed: Progress,
    active: BTreeMap<usize, ActiveFile>,
    pending: BTreeMap<Stage, usize>,
    inventory: Option<download::Inventory>,
}

impl ProgressState {
    fn complete_phase(&mut self, stage: Option<Stage>, files: usize) -> bool {
        if let Some(stage) = stage
            && let Some(left) = self.pending.get_mut(&stage)
        {
            *left -= files;

            if *left == 0 {
                self.pending.remove(&stage);

                if self.pending.is_empty() {
                    self.completed.stage = stage;
                    self.completed.file = None;
                }

                return true;
            }
        }

        false
    }
}

#[derive(Default)]
pub struct Control {
    transport: transfer::Control,
    mirror: Option<Arc<mirror::Mirror>>,
    download_cache: Option<PathBuf>,
    runtime_cache: Option<files::RuntimeCache>,
    objects: Option<transfer::ObjectCache>,
    progress: Mutex<ProgressState>,
}

impl std::ops::Deref for Control {
    type Target = transfer::Control;

    fn deref(&self) -> &Self::Target {
        &self.transport
    }
}

impl Control {
    pub fn with_source(source: GameDownloadSource) -> Self {
        Self {
            mirror: (source != GameDownloadSource::Official)
                .then(|| Arc::new(mirror::Mirror::new(source))),
            ..Self::default()
        }
    }

    pub fn stage(&self, stage: Stage, file: Option<String>) {
        let mut progress = self.progress.lock().unwrap();
        progress.completed.stage = stage;
        progress.completed.file = file;
    }

    pub fn totals(&self, files: usize, bytes: u64) {
        let mut progress = self.progress.lock().unwrap();
        progress.completed.total_files = files;
        progress.completed.total_bytes = bytes;
    }

    pub fn pack_runtime(&self, game: &str, loader: Option<&LoaderSelection>) {
        self.progress.lock().unwrap().completed.pack_runtime = Some(PackRuntime {
            game: game.to_owned(),
            loader: loader.cloned(),
        });
    }

    pub fn begin(&self, worker: usize, label: &str) {
        self.begin_in(worker, label, None);
    }

    pub fn begin_in(&self, worker: usize, label: &str, stage: Option<Stage>) {
        self.progress.lock().unwrap().active.insert(
            worker,
            ActiveFile {
                label: label.to_owned(),
                bytes: 0,
                stage,
            },
        );
    }

    pub fn received(&self, worker: usize, bytes: u64) {
        if let Some(file) = self.progress.lock().unwrap().active.get_mut(&worker) {
            file.bytes = bytes;
        }
    }

    pub fn end(&self, worker: usize, verified: Option<u64>) {
        let mut progress = self.progress.lock().unwrap();
        let stage = progress.active.remove(&worker).and_then(|file| file.stage);

        if let Some(bytes) = verified {
            progress.completed.files += 1;
            progress.completed.bytes += bytes;

            if worker != RUNTIME_WORKER && progress.complete_phase(stage, 1) {
                drop(progress);
                self.wake();
            }
        }
    }

    pub fn phase_finished(&self, stage: Stage) {
        self.progress.lock().unwrap().complete_phase(Some(stage), 1);
        self.wake();
    }

    pub fn snapshot(&self) -> Progress {
        let state = self.progress.lock().unwrap();
        let mut snapshot = state.completed.clone();
        let active = state.active.values();

        if let Some((&stage, _)) = state.pending.first_key_value() {
            snapshot.stage = stage;
            snapshot.file = active
                .clone()
                .find(|file| file.stage == Some(stage))
                .map(|file| file.label.clone())
                .or_else(|| state.completed.file.clone());
        } else if let Some(file) = active.clone().next() {
            snapshot.file = Some(file.label.clone());
        }

        snapshot.bytes += active.map(|file| file.bytes).sum::<u64>();
        snapshot
    }
}

impl Control {
    pub fn for_install(source: GameDownloadSource, cache: Option<PathBuf>) -> Self {
        let mut control = Self::with_source(source);
        if cache.is_some()
            && let Ok(root) = bamboo_platform::data_dir()
        {
            control.runtime_cache = Some(files::RuntimeCache::new(root.join("minecraft")));
            control.objects = Some(transfer::ObjectCache::new(root.join("download-objects/v1")));
        }

        control.download_cache = cache;

        control
    }

    pub fn download_cache(&self) -> Option<&PathBuf> {
        self.download_cache.as_ref()
    }

    pub fn finish_cache(&self) {
        if let Some(cache) = &self.objects {
            cache.finish();
        }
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

pub fn asset_files(index: &AssetIndex) -> Result<Vec<FileSpec>> {
    use std::cmp::Reverse;

    let mut known = std::collections::HashMap::with_capacity(index.objects.len());

    for (label, asset) in &index.objects {
        let hash = asset.hash.to_ascii_lowercase();
        ensure!(
            hash.len() == 40 && hash.bytes().all(|byte| byte.is_ascii_hexdigit()),
            "游戏资源 {label} 的哈希无效"
        );

        let (size, _) = known.entry(hash).or_insert((asset.size, label.as_str()));
        ensure!(*size == asset.size, "游戏资源 {label} 的大小不一致");
    }

    // Co-schedule large and small assets so bandwidth-bound music files saturate
    // the link in parallel with RPS-bound tiny sounds, leaving a short small-only
    // tail so large files never stall completion at 99%.
    const LARGE_ASSET_BYTES: u64 = 256 * 1024;
    // Object paths share the same root and use the first two hash digits as
    // their directory, so ordering by normalized hash preserves path order.
    let (mut large, mut small): (Vec<_>, Vec<_>) = known
        .into_iter()
        .map(|(hash, (size, label))| (Reverse(size), hash, label))
        .partition(|(Reverse(size), ..)| *size >= LARGE_ASSET_BYTES);
    large.sort_unstable();
    small.sort_unstable();

    let make_file = |(Reverse(size), hash, label): (Reverse<u64>, String, &str)| {
        let prefix = &hash[..2];
        let mut path = PathBuf::with_capacity("assets/objects/00/".len() + hash.len());
        path.extend(["assets", "objects", prefix, hash.as_str()]);
        FileSpec::new(
            path,
            label.to_owned(),
            format!("https://resources.download.minecraft.net/{prefix}/{hash}"),
            hash,
            Some(size),
        )
    };

    let total = large.len() + small.len();
    let mut ordered = Vec::with_capacity(total);
    let mut large_iter = large.into_iter().map(make_file);
    let mut small_iter = small.into_iter().map(make_file);

    // Launch a small burst of the largest files immediately so bandwidth saturates at T=0.
    for _ in 0..4 {
        if let Some(spec) = large_iter.next() {
            ordered.push(spec);
        }
    }

    let small_remaining = small_iter.len();
    let tail_small = (small_remaining / 4).min(1000);
    let small_body = small_remaining.saturating_sub(tail_small);
    let large_remaining = large_iter.len();

    if large_remaining == 0 || small_body == 0 {
        ordered.extend(large_iter);
        ordered.extend(small_iter);
        return Ok(ordered);
    }

    let mut emitted_large = 0usize;
    for index in 0..small_body {
        if let Some(spec) = small_iter.next() {
            ordered.push(spec);
        }

        let target_large = (index + 1) * large_remaining / small_body;
        while emitted_large < target_large {
            if let Some(spec) = large_iter.next() {
                ordered.push(spec);
            }

            emitted_large += 1;
        }
    }

    ordered.extend(large_iter);
    ordered.extend(small_iter);

    Ok(ordered)
}
