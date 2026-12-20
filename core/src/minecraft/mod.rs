pub use bamboo_account::account;
#[cfg(any(target_os = "android", all(test, target_os = "linux")))]
pub mod android_storage;
pub(crate) mod artifact_download;
pub mod curseforge;
#[cfg(any(target_os = "linux", target_os = "android"))]
pub mod dedup;
pub mod diagnostics;

pub use bamboo_instance::game_directory;
pub use bamboo_java::java;
pub mod lan;
pub mod launch;
use bamboo_loaders as loaders;

use bamboo_instance::manifest;
pub mod migration;

pub mod mod_icon;
pub mod modrinth;
pub use bamboo_multiplayer::multiplayer;
mod pack;
pub mod pack_games;
pub use bamboo_instance::settings;
pub use bamboo_storage::snapshots;
pub use bamboo_storage::storage;
pub use bamboo_world::world;

use crate::download as transfer;

use std::{
    collections::{BTreeMap, HashSet},
    fs::File,
    io::BufReader,
    path::{Path, PathBuf},
    sync::{
        Arc,
        mpsc::{self, Receiver, TryRecvError},
    },
};

use anyhow::{Context as _, Result, anyhow, ensure};

use files::FileSpec;
use manifest::{Platform, Profile, library_path, safe_name};
use settings::GameDownloadSource;

pub use loaders::{Loader, LoaderBuild, LoaderCatalog, LoaderSelection};
pub use manifest::Version;

pub use bamboo_install::{cached_versions, is_april_version, versions};
pub use bamboo_platform::{data_dir, private_data_dir};

pub fn required_java_for(version: &Version, source: GameDownloadSource) -> Result<Option<u8>> {
    let root = data_dir()?.join("minecraft");
    let profile = read_profile(version, &root, &Control::with_source(source))?;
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

use bamboo_install::{Control, asset_files, download, files, local_mods, version_catalog};
pub use bamboo_install::{PackRuntime, Progress, Stage};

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
        Self::start_mod_updates_with_commit(options, request, |_, _| Ok(()))
    }

    pub fn start_mod_updates_with_commit(
        options: DownloadOptions,
        request: modrinth::ModUpdateRequest,
        commit: impl FnOnce(&std::path::Path, &modrinth::StagedModUpdates) -> Result<()>
        + Send
        + 'static,
    ) -> Result<Self> {
        Self::spawn(options, "modrinth-update", move |control| {
            let destination = request.directory.clone();
            let staged = modrinth::stage_mod_updates(request, control)?;
            control.checkpoint()?;
            commit(&destination, &staged)?;

            Ok(InstallResult::ModUpdates(staged))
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
        let control = Control::for_install(source, options.cache);
        control.set_paused(options.paused);
        let control = Arc::new(control);
        let worker = control.clone();
        let (sender, result) = mpsc::channel();
        let name = name.to_owned();

        transfer::spawn(async move {
            // Paused jobs consume no blocking thread. Bound synchronous install
            // plans independently of the filesystem and HTTP permits they use.
            static PLANS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(16);
            let outcome = async {
                let permit = loop {
                    worker.ready().await?;

                    match worker.until_interrupted(PLANS.acquire()).await {
                        Err(e) if e.is::<transfer::Paused>() => continue,
                        result => break result??,
                    }
                };

                tokio::task::spawn_blocking(move || {
                    let _permit = permit;
                    worker.checkpoint()?;
                    let result = run(&worker);
                    worker.finish_cache();

                    result
                })
                .await
                .context(name)?
            }
            .await;
            let _ = sender.send(outcome);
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

fn read_profile(version: &Version, root: &Path, control: &Control) -> Result<Profile> {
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
    profile_file.fetch(root, control, None)?;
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
    let mut profile = read_profile(version, root, control)?;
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
    let prepared = download::install(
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
                    download::prepare_step(control, || {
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
                    })
                });
                #[cfg(target_os = "android")]
                let _ = scope;

                let prepared = download::prepare_step(control, || {
                    let Some(selection) = loader else {
                        drop(dependencies);
                        return Ok::<_, anyhow::Error>(None);
                    };

                    let plan = loaders::prepare(root, version_id, selection, &platform, control)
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
                });
                #[cfg(not(target_os = "android"))]
                let runtime = java.join().expect("Java preparation worker");
                let prepared = prepared?;
                #[cfg(not(target_os = "android"))]
                let runtime = runtime?;

                let Some((plan, mappings)) = prepared else {
                    return Ok(None);
                };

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

                if has_processors {
                    control.phase_finished(Stage::Processors);
                }

                Ok(Some((plan, generated)))
            })
        },
    )?;

    // All producers, including the pack files and assets, must succeed before
    // a loader profile or integrity record can advertise a completed install.
    control.checkpoint()?;

    let launch_version = if let Some((mut plan, generated)) = prepared {
        plan.write_profile(root, generated, control)?;
        plan.id
    } else {
        version_id.to_owned()
    };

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

#[cfg(test)]
#[path = "../../../test/core/minecraft/jobs.rs"]
mod job_tests;
