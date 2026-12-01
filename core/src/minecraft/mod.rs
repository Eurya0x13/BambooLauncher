pub mod account;
pub(crate) mod artifact_download;
pub mod curseforge;
#[cfg(any(target_os = "linux", target_os = "android"))]
pub mod dedup;
mod files;
pub mod game_directory;
pub mod java;
pub mod launch;
mod loaders;
mod local_mods;
mod manifest;
pub mod migration;
mod mirror;
pub mod modrinth;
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
            if let Some(path) = cache
                && let Ok(file) = File::open(path)
            {
                let mut bytes = Vec::new();
                if file
                    .take(files::METADATA_LIMIT + 1)
                    .read_to_end(&mut bytes)
                    .is_ok()
                    && let Ok(versions) = parse_version_catalog(&bytes)
                {
                    return Ok(versions);
                }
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
}

#[derive(Default)]
struct ProgressState {
    completed: Progress,
    active: [Option<ActiveFile>; TRACKED_DOWNLOADS],
}

#[derive(Default)]
struct Control {
    http_hosts: transfer::JobHosts,
    mirror: Option<mirror::Mirror>,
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
            mirror: (source != GameDownloadSource::Official).then(|| mirror::Mirror::new(source)),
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
        self.progress.lock().unwrap().active[worker] = Some(ActiveFile {
            label: label.to_owned(),
            bytes: 0,
        });
    }

    fn received(&self, worker: usize, bytes: u64) {
        if let Some(file) = &mut self.progress.lock().unwrap().active[worker] {
            file.bytes = bytes;
        }
    }

    fn end(&self, worker: usize, verified: Option<u64>) {
        let mut progress = self.progress.lock().unwrap();
        progress.active[worker] = None;
        if let Some(bytes) = verified {
            progress.completed.files += 1;
            progress.completed.bytes += bytes;
        }
    }

    fn snapshot(&self) -> Progress {
        let state = self.progress.lock().unwrap();
        let mut snapshot = state.completed.clone();
        let mut active = state.active.iter().flatten().peekable();
        if let Some(file) = active.peek() {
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
        self.changed
            .send_modify(|generation| *generation = generation.wrapping_add(1));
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
                &[],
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
    additional_files: &[FileSpec],
    #[cfg(not(target_os = "android"))] selected_java: &settings::JavaChoice,
    control: &Control,
) -> Result<InstalledVersion> {
    let platform = Platform::current()?;
    let agent = files::agent();
    let profile = read_profile(version, &agent, root, control)?;
    let version_id = version.id.as_str();
    let version_dir = Path::new("versions").join(version_id);
    let required_java = java_requirement(&profile);

    let loader_plan = loader
        .map(|selection| {
            control.stage(
                Stage::Metadata,
                Some(format!("{} {}", selection.loader.label(), selection.build)),
            );
            loaders::prepare(&agent, root, version_id, selection, &platform, control).with_context(
                || {
                    format!(
                        "准备 {} {} 的安装配置",
                        selection.loader.label(),
                        selection.build
                    )
                },
            )
        })
        .transpose()?;
    #[cfg(target_os = "android")]
    let compatibility_libraries = launch::check_android_profile(
        &profile,
        loader_plan
            .as_ref()
            .zip(loader)
            .map(|(plan, loader)| (plan.profile.as_slice(), loader.loader)),
    )?;

    let index_id = safe_name(&profile.asset_index.id)?;
    let index = FileSpec::artifact(
        Path::new("assets")
            .join("indexes")
            .join(format!("{index_id}.json")),
        format!("资源索引 {index_id}.json"),
        profile.asset_index.artifact,
    );
    control.stage(Stage::Metadata, Some(index.label.clone()));
    index.fetch(&agent, root, control, None)?;
    let assets: AssetIndex =
        serde_json::from_reader(BufReader::new(File::open(root.join(&index.path))?))
            .context("解析 Minecraft 资源索引")?;

    let client = FileSpec::artifact(
        version_dir.join(format!("{version_id}.jar")),
        format!("{version_id}.jar"),
        profile.downloads.client,
    );
    let libraries = libraries(profile.libraries, profile.logging, &platform)?;
    #[cfg(target_os = "android")]
    let libraries: Vec<_> = libraries
        .into_iter()
        .chain(compatibility_libraries)
        .collect();
    let assets = asset_files(assets)?;
    let mappings = loader_plan
        .as_ref()
        .map(|plan| plan.mappings(version_id, profile.downloads.client_mappings.as_ref()))
        .transpose()?
        .flatten();
    #[cfg(not(target_os = "android"))]
    let runtime = java::resolve_runtime(
        &root.with_file_name("runtimes"),
        selected_java,
        required_java.unwrap_or(8),
        control,
    )
    .context(tr!("准备游戏所需 Java"))?;
    #[cfg(not(target_os = "android"))]
    if required_java.unwrap_or(8) == 8
        && loader
            .is_some_and(|loader| matches!(loader.loader, Loader::LiteLoader | Loader::OptiFine))
    {
        ensure!(runtime.major == 8, tr!("此独立加载器需要使用 Java 8"));
    }
    let loader_files = loader_plan
        .as_ref()
        .map_or(&[][..], |plan| plan.files.as_slice());
    let downloaded = control.snapshot();
    let (file_count, byte_count, known) = [&client]
        .into_iter()
        .chain(libraries.iter())
        .chain(assets.iter())
        .chain(loader_files)
        .chain(mappings.iter())
        .chain(additional_files)
        .try_fold(
            (downloaded.files, downloaded.bytes, true),
            |(count, sum, known), file| {
                let bytes = sum
                    .checked_add(file.size.unwrap_or(0))
                    .context("下载文件总量过大")?;
                Ok::<_, anyhow::Error>((count + 1, bytes, known && file.size.is_some()))
            },
        )?;
    control.totals(file_count, if known { byte_count } else { 0 });

    control.stage(Stage::Client, Some(client.label.clone()));
    client.fetch(&agent, root, control, Some(0))?;
    control.stage(Stage::Libraries, None);
    fetch_batch(&agent, root, control, &libraries)?;
    control.stage(Stage::Assets, None);
    fetch_batch(&agent, root, control, &assets)?;

    let launch_version = if let Some(mut plan) = loader_plan {
        control.stage(Stage::Loader, None);
        fetch_batch(&agent, root, control, &plan.files)?;
        if let Some(file) = &mappings {
            file.fetch(&agent, root, control, Some(0))?;
        }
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
        plan.id
    } else {
        version_id.to_owned()
    };
    control.check_cancelled()?;
    Ok(InstalledVersion {
        required_java,
        launch_version,
    })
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

fn asset_files(index: AssetIndex) -> Result<Vec<FileSpec>> {
    let mut known = std::collections::HashMap::with_capacity(index.objects.len());
    let mut files = Vec::with_capacity(index.objects.len());
    for (label, asset) in index.objects {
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
            label,
            format!("https://resources.download.minecraft.net/{prefix}/{hash}"),
            hash,
            Some(asset.size),
        ));
    }
    Ok(files)
}

// Adjacent music files in an asset index can exceed 100 MiB per 32 entries.
// Bound both hashing work and dispatch overhead so one scanner cannot hold the tail.
fn cache_batches(files: &[FileSpec]) -> impl Iterator<Item = (usize, &[FileSpec])> {
    const MAX_FILES: usize = 64;
    const MAX_BYTES: u64 = 2 * 1024 * 1024;
    let mut offset = 0;
    std::iter::from_fn(move || {
        let start = offset;
        let mut bytes = 0;
        for spec in files[start..].iter().take(MAX_FILES) {
            let cost = spec.size.unwrap_or(MAX_BYTES).min(MAX_BYTES);
            if offset > start && bytes + cost > MAX_BYTES {
                break;
            }
            bytes += cost;
            offset += 1;
        }
        (offset > start).then(|| (start, &files[start..offset]))
    })
}

fn fetch_batch(
    _agent: &ureq::Agent,
    root: &Path,
    control: &Control,
    files: &[FileSpec],
) -> Result<()> {
    use futures_util::{StreamExt as _, stream};
    use std::cell::RefCell;

    // Persistent tickets sync each verified download before publication. Retain
    // their existing verification path while those writes are in flight.
    let persistent = control.download_cache.is_some();
    let check_limit = if persistent {
        transfer::BASE_CACHE_LIMIT
    } else {
        *transfer::CACHE_CHECK_LIMIT
    };
    let error = RefCell::new(None);
    let fail = |cause| {
        let mut error = error.borrow_mut();
        if error.is_none() {
            *error = Some(cause);
            control.cancel();
        }
    };
    transfer::run(async {
        // Verify a group per blocking-pool dispatch. Start transfers as soon as any
        // group yields misses, while other groups are still checking the local cache.
        let groups = stream::iter(cache_batches(files))
            .take_while(|_| std::future::ready(error.borrow().is_none()))
            .map(|(start, batch)| async move {
                control.ready().await?;
                let root = root.to_owned();
                let specs = batch.to_vec();
                let local = Control {
                    cancelled: control.cancelled.clone(),
                    ..Control::default()
                };
                let (hits, bytes, misses) = transfer::check_cache(move || {
                    let mut misses = Vec::new();
                    let mut bytes = 0;
                    let mut buffer = (!persistent).then(|| Box::new([0; files::BUFFER_SIZE]));
                    for (i, spec) in specs.iter().enumerate() {
                        local.check_cancelled()?;
                        if let Some(n) = spec
                            .cached_with_buffer(
                                &root.join(&spec.path),
                                &local,
                                buffer.as_deref_mut(),
                            )
                            .with_context(|| format!("检查 {}", spec.label))?
                        {
                            bytes += n;
                        } else {
                            misses.push(start + i);
                        }
                    }
                    Ok((specs.len() - misses.len(), bytes, misses))
                })
                .await?;
                if hits > 0 {
                    let mut state = control.progress.lock().unwrap();
                    state.completed.files += hits;
                    state.completed.bytes += bytes;
                }
                Ok::<_, anyhow::Error>(misses)
            })
            .buffer_unordered(check_limit);
        let slots = RefCell::new((0..TRACKED_DOWNLOADS).rev().collect::<Vec<_>>());
        let admission = tokio::sync::Semaphore::new(WORKERS);
        groups
            .flat_map(|result| {
                stream::iter(result.unwrap_or_else(|e| {
                    fail(e);
                    Vec::new()
                }))
            })
            .for_each_concurrent(TRACKED_DOWNLOADS, |index| {
                let slots = &slots;
                let fail = &fail;
                let admission = &admission;
                async move {
                    let slot = slots.borrow_mut().pop().unwrap();
                    if let Err(e) = files[index]
                        .fetch_checked_slot(root, control, slot, admission)
                        .await
                    {
                        fail(e);
                    }
                    slots.borrow_mut().push(slot);
                }
            })
            .await;
        if let Some(e) = error.take() {
            Err(e)
        } else {
            control.check_cancelled()
        }
    })
}
