pub mod account;
pub(crate) mod artifact_download;
pub mod curseforge;
#[cfg(any(target_os = "linux", target_os = "android"))]
pub mod dedup;
mod download;
mod files;
pub mod game_directory;
pub mod java;
pub mod launch;
mod loaders;
mod local_mods;
mod manifest;
pub mod migration;
mod mirror;
pub mod mod_icon;
pub mod modrinth;
pub mod multiplayer;
mod pack;
pub mod pack_games;
pub mod settings;
mod transfer;
pub mod world;

use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, File},
    io::{BufReader, Read as _, Write as _},
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, TryRecvError},
    },
    thread,
};

use anyhow::{Context as _, Result, anyhow, ensure};

use files::FileSpec;
use manifest::{AssetIndex, Manifest, Platform, Profile, library_path, safe_name};
use settings::GameDownloadSource;

pub use loaders::{Loader, LoaderBuild, LoaderCatalog, LoaderSelection};
pub use manifest::Version;

const VERSION_MANIFEST: &str = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";
const WORKERS: usize = 12;
// Keep a bounded lookahead when running files yield their execution permits.
const TRACKED_DOWNLOADS: usize = 2 * WORKERS;
const RUNTIME_WORKER: usize = usize::MAX;

#[cfg(target_os = "android")]
pub fn data_dir() -> Result<PathBuf> {
    crate::android::EXTERNAL_FILES
        .get()
        .cloned()
        .context(tr!("Android 应用专属存储不可用，请检查设备存储后重试"))
}

#[cfg(target_os = "android")]
pub fn private_data_dir() -> Result<PathBuf> {
    crate::android::PRIVATE_FILES
        .get()
        .cloned()
        .context(tr!("找不到 Android 内部应用数据目录"))
}

#[cfg(not(target_os = "android"))]
pub use data_dir as private_data_dir;

#[cfg(not(target_os = "android"))]
pub fn data_dir() -> Result<PathBuf> {
    let preview = std::env::var_os("BAMBOO_CURSEFORGE_PREVIEW").is_some();
    if preview {
        if let Some(path) = std::env::var_os("BAMBOO_CURSEFORGE_PREVIEW_DATA") {
            let path = PathBuf::from(path);
            ensure!(
                path.is_absolute(),
                tr!("CurseForge 预览数据目录需使用绝对路径")
            );
            return Ok(path);
        }
    }
    let directory = if preview {
        "BambooLauncherPreview"
    } else {
        "BambooLauncher"
    };
    dirs::data_local_dir()
        .map(|path| path.join(directory))
        .context(tr!("找不到启动器数据目录"))
}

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

fn version_catalog(control: &Control) -> Result<Vec<Version>> {
    let cache = private_data_dir()
        .ok()
        .map(|dir| dir.join("minecraft-version-catalog.json"));
    with_version_cache(cache.as_deref(), control, || {
        files::game_metadata(&files::agent(), VERSION_MANIFEST, control, |bytes| {
            let versions = parse_version_catalog(&bytes)?;
            Ok((bytes, versions))
        })
        .context(tr!("读取 Mojang 官方版本目录"))
    })
}

fn parse_version_catalog(bytes: &[u8]) -> Result<Vec<Version>> {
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
#[path = "../../../test/core/minecraft/version_catalog.rs"]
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

pub fn required_java_for(version: &Version, source: GameDownloadSource) -> Result<Option<u8>> {
    let root = data_dir()?.join("minecraft");
    let profile = read_profile(
        version,
        &files::agent(),
        &root,
        &Control::with_source(source),
    )?;
    #[cfg(target_os = "android")]
    launch::check_android_profile(&profile, None)?;
    Ok(java_requirement(&profile))
}

fn java_requirement(profile: &Profile) -> Option<u8> {
    profile
        .java_version
        .as_ref()
        .map(|java| java.major_version)
        .or_else(|| (!cfg!(target_os = "android")).then_some(8))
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
struct Control {
    http_hosts: transfer::JobHosts,
    admission: transfer::Admission,
    mirror: Option<Arc<mirror::Mirror>>,
    download_cache: Option<PathBuf>,
    runtime_cache: Option<PathBuf>,
    progress: Mutex<ProgressState>,
    cancelled: Arc<AtomicBool>,
    paused: Mutex<bool>,
    resume: Condvar,
    changed: tokio::sync::watch::Sender<u64>,
}

impl Control {
    fn with_source(source: GameDownloadSource) -> Self {
        Self {
            mirror: (source != GameDownloadSource::Official)
                .then(|| Arc::new(mirror::Mirror::new(source))),
            ..Self::default()
        }
    }

    fn stage(&self, stage: Stage, file: Option<String>) {
        let mut progress = self.progress.lock().unwrap();
        progress.completed.stage = stage;
        progress.completed.file = file;
    }

    fn totals(&self, files: usize, bytes: u64) {
        let mut progress = self.progress.lock().unwrap();
        progress.completed.total_files = files;
        progress.completed.total_bytes = bytes;
    }

    fn pack_runtime(&self, game: &str, loader: Option<&LoaderSelection>) {
        self.progress.lock().unwrap().completed.pack_runtime = Some(PackRuntime {
            game: game.to_owned(),
            loader: loader.cloned(),
        });
    }

    fn begin(&self, worker: usize, label: &str) {
        self.begin_in(worker, label, None);
    }

    fn begin_in(&self, worker: usize, label: &str, stage: Option<Stage>) {
        self.progress.lock().unwrap().active.insert(
            worker,
            ActiveFile {
                label: label.to_owned(),
                bytes: 0,
                stage,
            },
        );
    }

    fn received(&self, worker: usize, bytes: u64) {
        if let Some(file) = self.progress.lock().unwrap().active.get_mut(&worker) {
            file.bytes = bytes;
        }
    }

    fn end(&self, worker: usize, verified: Option<u64>) {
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

    fn wake(&self) {
        self.changed
            .send_modify(|generation| *generation = generation.wrapping_add(1));
    }

    fn phase_finished(&self, stage: Stage) {
        self.progress.lock().unwrap().complete_phase(Some(stage), 1);
        self.wake();
    }

    async fn wait_downloads(&self, stages: &[Stage]) -> Result<()> {
        let mut changes = self.changed.subscribe();
        loop {
            self.ready().await?;
            if stages
                .iter()
                .all(|stage| !self.progress.lock().unwrap().pending.contains_key(stage))
            {
                return Ok(());
            }
            changes.changed().await?;
        }
    }

    fn snapshot(&self) -> Progress {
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

    fn check_cancelled(&self) -> Result<()> {
        ensure!(!self.cancelled.load(Ordering::Relaxed), tr!("已取消下载"));
        Ok(())
    }

    fn checkpoint(&self) -> Result<()> {
        let mut paused = self.paused.lock().unwrap();
        while *paused && !self.cancelled.load(Ordering::Relaxed) {
            paused = self.resume.wait(paused).unwrap();
        }
        self.check_cancelled()
    }

    async fn ready(&self) -> Result<()> {
        let mut changes = self.changed.subscribe();
        loop {
            self.check_cancelled()?;
            if !*self.paused.lock().unwrap() {
                return Ok(());
            }
            changes.changed().await?;
        }
    }

    async fn until_interrupted<F: std::future::Future>(&self, work: F) -> Result<F::Output> {
        let mut changes = self.changed.subscribe();
        tokio::pin!(work);
        loop {
            self.check_cancelled()?;
            if *self.paused.lock().unwrap() {
                return Err(transfer::Paused.into());
            }
            tokio::select! {
                result = &mut work => return Ok(result),
                change = changes.changed() => change?,
            }
        }
    }

    fn set_paused(&self, paused: bool) {
        *self.paused.lock().unwrap() = paused;
        self.wake();
        self.resume.notify_all();
    }

    fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
        self.set_paused(false);
    }
}

pub struct InstalledVersion {
    pub required_java: Option<u8>,
    pub launch_version: String,
}

pub struct Job<T = InstallResult> {
    control: Arc<Control>,
    result: Receiver<Result<T>>,
}

#[derive(Default)]
pub struct DownloadOptions {
    pub cache: Option<PathBuf>,
    pub paused: bool,
}

pub enum InstallResult {
    Instance(InstalledVersion),
    Migration(migration::StagedMigration),
    Java,
    Mods(modrinth::StagedMods),
    ModUpdates(modrinth::StagedModUpdates),
    Content(modrinth::StagedContent),
    World(world::StagedWorld),
    Pack(modrinth::StagedPack),
    PackUpdated(modrinth::StagedPack),
}

impl Job {
    pub fn start_migration(
        options: DownloadOptions,
        profile: migration::Profile,
        root: PathBuf,
        source: GameDownloadSource,
    ) -> Result<Self> {
        Self::spawn_with_source(options, "minecraft-migration", source, move |control| {
            migration::stage(&profile, &root, control).map(InstallResult::Migration)
        })
    }

    pub fn start_local_mods(
        options: DownloadOptions,
        request: migration::LocalMods,
    ) -> Result<Self> {
        Self::spawn(options, "local-mod-import", move |control| {
            migration::stage_local_mods(&request, control).map(InstallResult::Mods)
        })
    }

    pub fn start_local_pack(
        options: DownloadOptions,
        request: migration::LocalPack,
        root: PathBuf,
        source: GameDownloadSource,
    ) -> Result<Self> {
        Self::spawn_with_source(options, "local-pack-import", source, move |control| {
            migration::stage_local_pack(request, &root, control).map(InstallResult::Pack)
        })
    }

    pub fn start(
        options: DownloadOptions,
        version: Version,
        loader: Option<LoaderSelection>,
        root: PathBuf,
        source: GameDownloadSource,
        #[cfg(not(target_os = "android"))] selected_java: settings::JavaChoice,
    ) -> Result<Self> {
        Self::spawn_with_source(options, "minecraft-download", source, move |control| {
            let installed = install(
                &version,
                loader.as_ref(),
                &root.join("minecraft"),
                None,
                #[cfg(not(target_os = "android"))]
                &selected_java,
                control,
            )?;
            control.stage(Stage::Save, None);
            Ok(InstallResult::Instance(installed))
        })
    }

    #[cfg(not(target_os = "android"))]
    pub fn start_java(
        options: DownloadOptions,
        release: java::Release,
        root: PathBuf,
    ) -> Result<Self> {
        Self::spawn(options, "java-install", move |control| {
            java::install_release(&root.join("runtimes"), &release, control)?;
            Ok(InstallResult::Java)
        })
    }

    #[cfg(target_os = "android")]
    pub fn start_java(options: DownloadOptions, major: u8) -> Result<Self> {
        Self::spawn(options, "java-extract", move |control| {
            java::bundled_runtime(&settings::JavaChoice::Major(major), major, control)?;
            Ok(InstallResult::Java)
        })
    }

    pub fn start_mod(options: DownloadOptions, request: modrinth::InstallRequest) -> Result<Self> {
        Self::spawn(options, "modrinth-download", move |control| {
            modrinth::stage_install(request, control).map(InstallResult::Mods)
        })
    }

    pub fn start_mod_updates(
        options: DownloadOptions,
        request: modrinth::ModUpdateRequest,
    ) -> Result<Self> {
        Self::spawn(options, "modrinth-update", move |control| {
            modrinth::stage_mod_updates(request, control).map(InstallResult::ModUpdates)
        })
    }

    pub fn start_content(
        options: DownloadOptions,
        request: modrinth::ContentRequest,
    ) -> Result<Self> {
        Self::spawn(options, "modrinth-content", move |control| {
            modrinth::stage_content(request, control).map(InstallResult::Content)
        })
    }

    pub fn start_world(options: DownloadOptions, request: world::WorldRequest) -> Result<Self> {
        Self::spawn(options, "world-import", move |control| {
            world::stage_world(request, control).map(InstallResult::World)
        })
    }

    pub fn start_curseforge_resource(
        options: DownloadOptions,
        request: curseforge::ResourceRequest,
    ) -> Result<Self> {
        Self::spawn(options, "curseforge-resource", move |control| {
            curseforge::stage_resource(request, control)
        })
    }

    pub fn start_pack(
        options: DownloadOptions,
        request: modrinth::PackRequest,
        root: PathBuf,
        source: GameDownloadSource,
    ) -> Result<Self> {
        Self::spawn_with_source(options, "modrinth-pack", source, move |control| {
            modrinth::stage_pack(request, &root, control).map(InstallResult::Pack)
        })
    }

    pub fn start_pack_update(
        options: DownloadOptions,
        plan: Arc<modrinth::PackUpdatePlan>,
        root: PathBuf,
        source: GameDownloadSource,
        #[cfg(not(target_os = "android"))] java: settings::JavaChoice,
        commit: impl FnOnce(&modrinth::PackUpdatePlan, &modrinth::StagedPack) -> Result<()>
        + Send
        + 'static,
    ) -> Result<Self> {
        Self::spawn_with_source(options, "modrinth-pack-update", source, move |control| {
            let staged = plan.stage(
                &root,
                #[cfg(not(target_os = "android"))]
                java,
                control,
            )?;
            control.checkpoint()?;
            commit(&plan, &staged)?;
            Ok(InstallResult::PackUpdated(staged))
        })
    }

    pub fn start_curseforge_pack(
        options: DownloadOptions,
        request: curseforge::PackRequest,
        root: PathBuf,
        source: GameDownloadSource,
    ) -> Result<Self> {
        Self::spawn_with_source(options, "curseforge-pack", source, move |control| {
            curseforge::stage_pack(request, &root, control).map(InstallResult::Pack)
        })
    }
}

impl<T: Send + 'static> Job<T> {
    pub(crate) fn background(
        name: &str,
        run: impl FnOnce() -> Result<T> + Send + 'static,
    ) -> Result<Self> {
        Self::spawn(DownloadOptions::default(), name, move |_| run())
    }

    fn spawn(
        options: DownloadOptions,
        name: &str,
        run: impl FnOnce(&Control) -> Result<T> + Send + 'static,
    ) -> Result<Self> {
        Self::spawn_with_source(options, name, GameDownloadSource::Official, run)
    }

    fn spawn_with_source(
        options: DownloadOptions,
        name: &str,
        source: GameDownloadSource,
        run: impl FnOnce(&Control) -> Result<T> + Send + 'static,
    ) -> Result<Self> {
        let mut control = Control::with_source(source);
        if options.cache.is_some() {
            control.runtime_cache = data_dir().ok().map(|path| path.join("minecraft"));
        }
        control.download_cache = options.cache;
        control.set_paused(options.paused);
        let control = Arc::new(control);
        let worker = control.clone();
        let (sender, result) = mpsc::channel();
        thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || {
                let _ = sender.send(worker.checkpoint().and_then(|()| run(&worker)));
            })
            .context(tr!("启动下载任务"))?;
        Ok(Self { control, result })
    }

    pub fn progress(&self) -> Progress {
        self.control.snapshot()
    }

    pub fn result(&self) -> Option<Result<T>> {
        match self.result.try_recv() {
            Ok(result) => Some(result),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err(anyhow!(tr!("下载任务意外中断")))),
        }
    }

    pub(crate) fn wait_result(&self) -> Result<T> {
        self.result.recv().context(tr!("下载任务意外中断"))?
    }

    pub fn set_paused(&self, paused: bool) {
        self.control.set_paused(paused);
    }

    pub fn cancel(&self) {
        self.control.cancel();
    }
}

impl<T> Drop for Job<T> {
    fn drop(&mut self) {
        self.control.cancel();
    }
}

fn read_profile(
    version: &Version,
    agent: &ureq::Agent,
    root: &Path,
    control: &Control,
) -> Result<Profile> {
    let version_id = safe_name(&version.id)?;
    let version_dir = Path::new("versions").join(version_id);
    let label = format!("{version_id}.json");
    let profile_file = FileSpec::new(
        version_dir.join(&label),
        label,
        version.url.clone(),
        version.sha1.clone(),
        None,
    );
    control.stage(Stage::Metadata, Some(profile_file.label.clone()));
    profile_file.fetch(agent, root, control, None)?;
    let profile: Profile =
        serde_json::from_reader(BufReader::new(File::open(root.join(&profile_file.path))?))
            .context("解析 Minecraft 版本资料")?;
    ensure!(profile.id == version_id, "官方版本资料的版本号不匹配");
    loaders::ProfileIntegrity::remember_vanilla(root, version_id, &version.sha1, control)?;
    Ok(profile)
}

fn install(
    version: &Version,
    loader: Option<&LoaderSelection>,
    root: &Path,
    pack_files: Option<(&Path, &[FileSpec])>,
    #[cfg(not(target_os = "android"))] selected_java: &settings::JavaChoice,
    control: &Control,
) -> Result<InstalledVersion> {
    let platform = Platform::current()?;
    let agent = files::agent();
    let mut profile = read_profile(version, &agent, root, control)?;
    let version_id = version.id.as_str();
    let version_dir = Path::new("versions").join(version_id);
    let required_java = java_requirement(&profile);
    let index_id = safe_name(&profile.asset_index.id)?;
    let index = FileSpec::artifact(
        Path::new("assets")
            .join("indexes")
            .join(format!("{index_id}.json")),
        format!("资源索引 {index_id}.json"),
        profile.asset_index.artifact.clone(),
    );
    let client = FileSpec::artifact(
        version_dir.join(format!("{version_id}.jar")),
        format!("{version_id}.jar"),
        profile.downloads.client.clone(),
    );
    let vanilla = if loader.is_none() {
        installation_libraries(&mut profile, &platform, None)?
    } else {
        Vec::new()
    };
    let mut groups = vec![
        download::Group {
            root,
            stage: Stage::Client,
            files: std::slice::from_ref(&client),
        },
        download::Group {
            root,
            stage: Stage::Libraries,
            files: &vanilla,
        },
    ];
    if let Some((root, files)) = pack_files {
        groups.push(download::Group {
            root,
            stage: Stage::PackFiles,
            files,
        });
    }
    let has_processors = loader.is_some_and(|s| {
        matches!(
            s.loader,
            Loader::Forge | Loader::NeoForge | Loader::OptiFine
        )
    });
    let launch_version = download::install(
        root,
        &index,
        &groups,
        loader.is_some(),
        has_processors,
        control,
        |dependencies| {
            std::thread::scope(|scope| {
                #[cfg(not(target_os = "android"))]
                let java = scope.spawn(|| {
                    let runtime = java::resolve_runtime(
                        &root.with_file_name("runtimes"),
                        selected_java,
                        required_java.unwrap_or(8),
                        control,
                    )
                    .context(tr!("准备游戏所需 Java"))?;
                    if required_java.unwrap_or(8) == 8
                        && loader.is_some_and(|s| {
                            matches!(s.loader, Loader::LiteLoader | Loader::OptiFine)
                        })
                    {
                        ensure!(runtime.major == 8, tr!("此独立加载器需要使用 Java 8"));
                    }
                    download::runtime_ready(control);
                    Ok::<_, anyhow::Error>(runtime)
                });
                #[cfg(target_os = "android")]
                let _ = scope;

                let prepared = (|| {
                    let Some(selection) = loader else {
                        drop(dependencies);
                        return Ok::<_, anyhow::Error>(None);
                    };
                    let plan =
                        loaders::prepare(&agent, root, version_id, selection, &platform, control)
                            .with_context(|| {
                            format!(
                                "准备 {} {} 的安装配置",
                                selection.loader.label(),
                                selection.build
                            )
                        })?;
                    let mappings =
                        plan.mappings(version_id, profile.downloads.client_mappings.as_ref())?;
                    let mut loader_files = plan.files.clone();
                    if let Some(file) = &mappings {
                        loader_files.retain(|other| other.path != file.path);
                        loader_files.push(file.clone());
                    }
                    let mut libraries =
                        installation_libraries(&mut profile, &platform, Some((&plan, selection)))?;
                    // Layers with a shared destination have a real ordering constraint.
                    let overrides: HashSet<_> =
                        loader_files.iter().map(|file| &file.path).collect();
                    libraries.retain(|file| !overrides.contains(&file.path));
                    dependencies.discovered(&libraries, &loader_files)?;
                    Ok(Some((plan, mappings)))
                })();
                #[cfg(not(target_os = "android"))]
                let runtime = java.join().expect("Java preparation worker");
                let prepared = prepared?;
                #[cfg(not(target_os = "android"))]
                let runtime = runtime?;
                let Some((mut plan, mappings)) = prepared else {
                    return Ok(version_id.to_owned());
                };
                transfer::run(control.wait_downloads(&[
                    Stage::Client,
                    Stage::Libraries,
                    Stage::Loader,
                ]))?;
                let generated = if let Some(script) = &plan.script {
                    #[cfg(not(target_os = "android"))]
                    let _runtime_lock =
                        java::hold_runtime(&root.with_file_name("runtimes"), &runtime.executable)?;
                    let mappings = mappings.as_ref().map(|file| root.join(&file.path));
                    control.stage(Stage::Processors, None);
                    script
                        .run(
                            root,
                            version_id,
                            &root.join(&client.path),
                            mappings.as_deref(),
                            #[cfg(target_os = "android")]
                            loader.and_then(|loader| loader.java).or(required_java),
                            #[cfg(not(target_os = "android"))]
                            &runtime,
                            control,
                        )
                        .with_context(|| format!("执行 {} 安装处理器", plan.id))?
                } else {
                    BTreeMap::new()
                };
                plan.write_profile(root, generated, control)?;
                if has_processors {
                    control.phase_finished(Stage::Processors);
                }
                Ok(plan.id)
            })
        },
    )?;
    control.check_cancelled()?;
    Ok(InstalledVersion {
        required_java,
        launch_version,
    })
}

fn installation_libraries(
    profile: &mut Profile,
    platform: &Platform,
    loader: Option<(&loaders::Plan, &LoaderSelection)>,
) -> Result<Vec<FileSpec>> {
    #[cfg(target_os = "android")]
    let compatibility = launch::check_android_profile(
        profile,
        loader.map(|(plan, selection)| (plan.profile.as_slice(), selection.loader)),
    )?;
    #[cfg(not(target_os = "android"))]
    let _ = loader;
    let files = libraries(
        std::mem::take(&mut profile.libraries),
        profile.logging.take(),
        platform,
    )?;
    #[cfg(target_os = "android")]
    let files = files.into_iter().chain(compatibility).collect();
    Ok(files)
}

fn libraries(
    libraries: Vec<manifest::Library>,
    logging: Option<manifest::Logging>,
    platform: &Platform,
) -> Result<Vec<FileSpec>> {
    let mut files = BTreeMap::<PathBuf, FileSpec>::new();
    for library in &libraries {
        for artifact in library.artifacts(platform)? {
            let path = library_path(artifact.path.as_deref().context("依赖库缺少文件路径")?)?;
            let name = path.file_name().context("依赖库缺少文件名")?;
            let spec = FileSpec::artifact(
                Path::new("libraries").join(&path),
                name.to_string_lossy().into_owned(),
                artifact.clone(),
            );
            if let Some(previous) = files.get(&spec.path) {
                ensure!(
                    previous.sha1 == spec.sha1 && previous.size == spec.size,
                    "依赖库 {} 有冲突的校验值",
                    path.display()
                );
            } else {
                files.insert(spec.path.clone(), spec);
            }
        }
    }
    let mut files: Vec<_> = files.into_values().collect();
    if let Some(logging) = logging.and_then(|logging| logging.client) {
        let name = safe_name(&logging.file.id)?;
        files.push(FileSpec::artifact(
            Path::new("assets").join("log_configs").join(name),
            name.to_owned(),
            logging.file.artifact,
        ));
    }
    Ok(files)
}

fn asset_files(index: &AssetIndex) -> Result<Vec<FileSpec>> {
    let mut known = std::collections::HashMap::with_capacity(index.objects.len());
    let mut files = Vec::with_capacity(index.objects.len());
    for (label, asset) in &index.objects {
        let hash = asset.hash.to_ascii_lowercase();
        ensure!(
            hash.len() == 40 && hash.bytes().all(|byte| byte.is_ascii_hexdigit()),
            "游戏资源 {label} 的哈希无效"
        );
        if let Some(size) = known.insert(hash.clone(), asset.size) {
            ensure!(size == asset.size, "游戏资源 {label} 的大小不一致");
            continue;
        }
        let prefix = &hash[..2];
        files.push(FileSpec::new(
            Path::new("assets").join("objects").join(prefix).join(&hash),
            label.clone(),
            format!("https://resources.download.minecraft.net/{prefix}/{hash}"),
            hash,
            Some(asset.size),
        ));
    }
    Ok(files)
}

// Adjacent music files in an asset index can exceed 100 MiB per 32 entries.
// Bound both hashing work and dispatch overhead so one scanner cannot hold the tail.
fn fetch_batch(
    _agent: &ureq::Agent,
    root: &Path,
    control: &Control,
    files: &[FileSpec],
) -> Result<()> {
    download::batch(root, control, files)
}
