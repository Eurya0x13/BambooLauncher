pub use bamboo_account::account;
#[cfg(any(target_os = "android", all(test, target_os = "linux")))]
pub mod android_storage;
pub use bamboo_curseforge::curseforge;
pub use bamboo_diagnostics::diagnostics;
#[cfg(any(target_os = "linux", target_os = "android"))]
pub use bamboo_modrinth::dedup;

pub use bamboo_instance::game_directory;
pub use bamboo_java::java;
pub use bamboo_lan::lan;
pub use bamboo_launch::launch;
use bamboo_loaders as loaders;

use bamboo_instance::manifest;
pub use bamboo_migration::migration;

pub use bamboo_mod_icon as mod_icon;
pub use bamboo_modrinth::modrinth;
pub use bamboo_multiplayer::multiplayer;

mod lan_install;
pub mod pack_games;
pub use bamboo_instance::settings;
pub use bamboo_storage::snapshots;
pub use bamboo_storage::storage;
pub use bamboo_world::world;

use crate::download as transfer;

use std::{
    collections::BTreeSet,
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{self, Receiver, TryRecvError},
    },
};

use anyhow::{Context as _, Result, anyhow};

use settings::GameDownloadSource;

pub use loaders::{Loader, LoaderBuild, LoaderCatalog, LoaderSelection};
pub use manifest::Version;

pub use bamboo_install::{cached_versions, is_april_version, versions};
pub use bamboo_platform::{data_dir, private_data_dir};

use bamboo_game::install;
pub use bamboo_game::{InstalledVersion, required_java_for};
use bamboo_install::Control;
pub use bamboo_install::{PackRuntime, Progress, Stage};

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

impl Job<modrinth::PreparedRepair> {
    pub fn start_repair(request: modrinth::RepairRequest) -> Result<Self> {
        Self::spawn(
            DownloadOptions::default(),
            "modrinth-repair",
            move |control| modrinth::prepare_repair(request, control),
        )
    }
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
            Ok(match curseforge::stage_resource(request, control)? {
                curseforge::Resource::Mods(mods) => InstallResult::Mods(mods),
                curseforge::Resource::Content(content) => InstallResult::Content(content),
                curseforge::Resource::World(world) => InstallResult::World(world),
            })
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
        choices: Option<BTreeSet<usize>>,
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
                choices.as_ref(),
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
    pub fn background(
        name: &str,
        run: impl FnOnce() -> Result<T> + Send + 'static,
    ) -> Result<Self> {
        Self::spawn(DownloadOptions::default(), name, move |_| run())
    }

    pub fn spawn(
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

    pub fn wait_result(&self) -> Result<T> {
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

#[cfg(test)]
#[path = "../../../../test/core/minecraft/jobs.rs"]
mod job_tests;

#[cfg(test)]
#[path = "../../../../test/core/minecraft/live_repair.rs"]
mod live_repair;
