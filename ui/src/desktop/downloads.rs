mod persistence;

use std::{
    collections::BTreeSet,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    ClipboardItem, Context, Div, FontWeight, Image, ImageFormat, InteractiveElement as _,
    IntoElement, ParentElement as _, Role, StatefulInteractiveElement as _, Styled as _, Window,
    div,
};
use serde::{Deserialize, Serialize};

use crate::{
    design_system::{
        Button, ButtonState, ButtonVariant, ControlSize, IconName, StatusTone, loading_indicator,
        palette, progress, scaled_icon, state_feedback, status, tokens::*,
    },
    minecraft::{
        self, DownloadOptions, InstallResult, Job, LoaderSelection, Progress, Stage, Version,
        curseforge, migration, modrinth, settings::GameDownloadSource, world,
    },
};

use super::{
    app_shell::{AppShell, Route, SIDEBAR_CARD_HEIGHT, SIDEBAR_SWITCH_WIDTH},
    catalog::{Loader, ResourceKind},
    create::version_kind,
    instances::DetailTab,
    model::{InstalledAsset, InstalledMod, InstalledPack, Instance, ItemId, WorldSave},
    page_scaffold::PageScaffold,
    store,
    widgets::{column, empty, muted, row},
};

enum DownloadState {
    Running {
        job: Job,
        paused: bool,
        cancelling: bool,
    },
    Failed(String),
}

pub(super) struct Download {
    pub id: ItemId,
    title: String,
    kind: DownloadKind,
    progress: Progress,
    state: DownloadState,
    source: GameDownloadSource,
    pause_changed_at: Option<Instant>,
    ticket: persistence::Ticket,
    target: persistence::Target,
}

impl Download {
    #[cfg(not(target_os = "android"))]
    pub(super) fn in_progress(&self) -> bool {
        matches!(self.state, DownloadState::Running { .. })
    }

    fn start(&mut self, paused: bool) {
        self.state = self
            .kind
            .start(self.source, self.ticket.options(paused))
            .unwrap_or_else(|error| DownloadState::Failed(format!("{error:#}")));
        self.save_failure();
    }

    fn save_failure(&self) {
        if let DownloadState::Failed(error) = &self.state
            && let Err(error) = self.save(persistence::State::Failed(error.clone()))
        {
            log::warn!("Save failed download: {error:#}");
        }
    }

    fn finish(self) {
        if let Err(error) = self.ticket.finish() {
            log::warn!("Clear download record: {error:#}");
        } else {
            self.kind.release_imports();
        }
    }

    pub(super) fn sidebar_summary(&self) -> (&str, String) {
        (&self.title, self.feedback())
    }

    pub(super) fn sidebar_priority(&self) -> u8 {
        match self.state {
            DownloadState::Running {
                cancelling: true, ..
            }
            | DownloadState::Running { paused: false, .. } => 0,
            DownloadState::Running { .. } => 1,
            DownloadState::Failed(_) => 2,
        }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum DownloadKind {
    Migration(migration::Profile),
    LocalPack(migration::LocalPack),
    LocalMods {
        request: migration::LocalMods,
        #[serde(skip, default = "restored_origin")]
        origin: Route,
    },
    Instance {
        version: Version,
        loader: Option<LoaderSelection>,
        #[cfg(not(target_os = "android"))]
        java: minecraft::settings::JavaChoice,
    },
    LoaderChange {
        version: Version,
        loader: Option<LoaderSelection>,
        #[serde(skip, default = "restored_origin")]
        origin: Route,
        #[cfg(not(target_os = "android"))]
        java: minecraft::settings::JavaChoice,
    },
    #[cfg(not(target_os = "android"))]
    Java(minecraft::java::Release),
    #[cfg(target_os = "android")]
    Java(u8),
    Mod {
        request: modrinth::InstallRequest,
        #[serde(skip, default = "restored_origin")]
        origin: Route,
    },
    ModUpdates {
        request: modrinth::ModUpdateRequest,
        #[serde(skip, default = "restored_origin")]
        origin: Route,
    },
    Pack(modrinth::PackRequest),
    PackUpdate {
        plan: Arc<modrinth::PackUpdatePlan>,
        choices: BTreeSet<usize>,
        directory: PathBuf,
        #[serde(skip, default = "restored_origin")]
        origin: Route,
        #[cfg(not(target_os = "android"))]
        java: minecraft::settings::JavaChoice,
    },
    CurseForgePack(curseforge::PackRequest),
    CurseForgeResource {
        request: curseforge::ResourceRequest,
        #[serde(skip, default = "restored_origin")]
        origin: Route,
    },
    Content {
        request: modrinth::ContentRequest,
        #[serde(skip, default = "restored_origin")]
        origin: Route,
    },
    World {
        request: world::WorldRequest,
        #[serde(skip, default = "restored_origin")]
        origin: Route,
    },
}

fn restored_origin() -> Route {
    Route::Instances
}

impl DownloadKind {
    fn creates_instance(&self) -> bool {
        matches!(
            self,
            Self::Instance { .. }
                | Self::Migration(_)
                | Self::LocalPack(_)
                | Self::Pack(_)
                | Self::CurseForgePack(_)
        )
    }

    fn with_imports(&self, action: impl Fn(&world::WorldSource)) {
        match self {
            Self::LocalPack(request) => action(request.source()),
            Self::Migration(profile) => action(profile.source()),
            Self::LocalMods { request, .. } => request.files.iter().for_each(action),
            Self::World { request, .. } => action(&request.source),
            _ => {}
        }
    }

    fn release_imports(&self) {
        self.with_imports(world::WorldSource::release_after_download);
    }

    fn start(
        &self,
        source: GameDownloadSource,
        options: DownloadOptions,
    ) -> anyhow::Result<DownloadState> {
        let paused = options.paused;
        let job = match self {
            Self::LocalPack(request) => {
                Job::start_local_pack(options, request.clone(), minecraft::data_dir()?, source)?
            }
            Self::Migration(profile) => {
                Job::start_migration(options, profile.clone(), minecraft::data_dir()?, source)?
            }
            Self::LocalMods { request, .. } => Job::start_local_mods(options, request.clone())?,
            Self::Instance {
                version,
                loader,
                #[cfg(not(target_os = "android"))]
                java,
            }
            | Self::LoaderChange {
                version,
                loader,
                #[cfg(not(target_os = "android"))]
                java,
                ..
            } => Job::start(
                options,
                version.clone(),
                loader.clone(),
                minecraft::data_dir()?,
                source,
                #[cfg(not(target_os = "android"))]
                java.clone(),
            )?,
            #[cfg(not(target_os = "android"))]
            Self::Java(release) => {
                Job::start_java(options, release.clone(), minecraft::data_dir()?)?
            }
            #[cfg(target_os = "android")]
            Self::Java(major) => Job::start_java(options, *major)?,
            Self::Mod { request, .. } => Job::start_mod(options, request.clone())?,
            Self::ModUpdates { request, .. } => Job::start_mod_updates_with_commit(
                options,
                request.clone(),
                store::commit_mod_updates,
            )?,
            Self::Pack(request) => {
                Job::start_pack(options, request.clone(), minecraft::data_dir()?, source)?
            }
            Self::PackUpdate {
                plan,
                choices,
                directory,
                #[cfg(not(target_os = "android"))]
                java,
                ..
            } => {
                let choices = choices.clone();
                let directory = directory.clone();
                Job::start_pack_update(
                    options,
                    plan.clone(),
                    minecraft::data_dir()?,
                    source,
                    #[cfg(not(target_os = "android"))]
                    java.clone(),
                    move |plan, staged| {
                        store::commit_pack_update(&directory, plan, staged, &choices)
                    },
                )?
            }
            Self::CurseForgePack(request) => Job::start_curseforge_pack(
                options,
                request.clone(),
                minecraft::data_dir()?,
                source,
            )?,
            Self::CurseForgeResource { request, .. } => {
                Job::start_curseforge_resource(options, request.clone())?
            }
            Self::Content { request, .. } => Job::start_content(options, request.clone())?,
            Self::World { request, .. } => Job::start_world(options, request.clone())?,
        };
        Ok(DownloadState::Running {
            job,
            paused,
            cancelling: false,
        })
    }

    fn stage_label(&self, stage: Stage) -> &'static str {
        match (self, stage) {
            (Self::Migration(_), Stage::PackOverrides) => tr!("复制存档和实例内容"),
            (Self::LocalMods { .. }, Stage::ModFiles) => tr!("读取本地模组"),
            (Self::LocalMods { .. }, Stage::Save) => tr!("安装模组"),
            (Self::Mod { .. }, Stage::Metadata) => tr!("解析模组与依赖"),
            (Self::Mod { .. }, Stage::Save) => tr!("安装模组"),
            (Self::ModUpdates { .. }, Stage::Metadata) => tr!("核对更新版本与依赖"),
            (Self::ModUpdates { .. }, Stage::Save) => tr!("替换模组文件"),
            (Self::PackUpdate { .. }, Stage::Save) => tr!("应用整合包更新"),
            (Self::Pack(_) | Self::CurseForgePack(_) | Self::LocalPack(_), Stage::Metadata) => {
                tr!("读取整合包配置与版本资料")
            }
            (Self::Content { .. }, Stage::Save) => tr!("安装内容"),
            (Self::World { .. }, Stage::Metadata) => tr!("读取存档文件"),
            (Self::World { .. }, Stage::Save) => tr!("保存世界存档"),
            (Self::CurseForgeResource { request, .. }, stage) => {
                use curseforge::ResourceTarget;
                match (&request.target, stage) {
                    (ResourceTarget::Mod { .. }, Stage::Metadata) => tr!("解析模组与依赖"),
                    (ResourceTarget::Mod { .. }, Stage::Save) => tr!("安装模组"),
                    (ResourceTarget::Content { .. }, Stage::Save) => tr!("安装内容"),
                    (ResourceTarget::World, Stage::ContentFile) => tr!("下载世界存档"),
                    (ResourceTarget::World, Stage::Save) => tr!("保存世界存档"),
                    _ => stage.label(),
                }
            }
            _ => stage.label(),
        }
    }

    fn initial_progress(&self) -> Progress {
        if matches!(self, Self::Java(_)) {
            return Progress {
                stage: Stage::JavaCheck,
                ..Progress::default()
            };
        }
        Progress {
            stage: match self {
                Self::LocalMods { .. } => Stage::ModFiles,
                Self::LocalPack(_) | Self::PackUpdate { .. } => Stage::Metadata,
                _ if self.is_pack() => Stage::PackArchive,
                _ => Stage::Metadata,
            },
            ..Progress::default()
        }
    }

    fn is_pack(&self) -> bool {
        matches!(
            self,
            Self::Pack(_) | Self::CurseForgePack(_) | Self::LocalPack(_) | Self::PackUpdate { .. }
        )
    }

    fn is_java_extract(&self) -> bool {
        cfg!(target_os = "android") && matches!(self, Self::Java(_))
    }

    fn needs_existing_instance(&self) -> bool {
        matches!(self, Self::PackUpdate { .. })
            || (!matches!(self, Self::Java(_) | Self::Migration(_)) && !self.is_pack())
    }

    fn stages(&self, progress: &Progress) -> Vec<Stage> {
        match self {
            Self::Migration(profile) => {
                let mut stages =
                    instance_stages(profile.loader.as_ref().map(|loader| loader.loader));
                stages.insert(stages.len() - 1, Stage::PackOverrides);
                stages
            }
            Self::LocalMods { .. } => vec![Stage::ModFiles, Stage::Save],
            Self::Java(_) => vec![Stage::JavaCheck, Stage::JavaFiles, Stage::JavaSetup],
            Self::Instance { loader, .. } | Self::LoaderChange { loader, .. } => {
                instance_stages(loader.as_ref().map(|loader| loader.loader))
            }
            Self::Mod { .. } | Self::ModUpdates { .. } => {
                vec![Stage::Metadata, Stage::ModFiles, Stage::Save]
            }
            Self::Content { .. } => vec![Stage::Metadata, Stage::ContentFile, Stage::Save],
            Self::World { .. } => vec![Stage::Metadata, Stage::WorldFiles, Stage::Save],
            Self::CurseForgeResource { request, .. } => match &request.target {
                curseforge::ResourceTarget::Mod { .. } => {
                    vec![Stage::Metadata, Stage::ModFiles, Stage::Save]
                }
                curseforge::ResourceTarget::Content { .. } => {
                    vec![Stage::Metadata, Stage::ContentFile, Stage::Save]
                }
                curseforge::ResourceTarget::World => {
                    vec![
                        Stage::Metadata,
                        Stage::ContentFile,
                        Stage::WorldFiles,
                        Stage::Save,
                    ]
                }
            },
            Self::Pack(_)
            | Self::CurseForgePack(_)
            | Self::LocalPack(_)
            | Self::PackUpdate { .. } => {
                let mut stages = Vec::new();
                if !matches!(self, Self::LocalPack(_) | Self::PackUpdate { .. }) {
                    stages.push(Stage::PackArchive);
                }
                if let Some(runtime) = &progress.pack_runtime {
                    stages.extend(instance_stages(
                        runtime.loader.as_ref().map(|loader| loader.loader),
                    ));
                } else if let Self::LocalPack(request) = self {
                    stages.extend(instance_stages(
                        request.preview.loader.as_ref().map(|loader| loader.loader),
                    ));
                } else {
                    stages.extend(Stage::ALL);
                }
                stages.splice(
                    stages.len() - 1..stages.len() - 1,
                    [Stage::PackFiles, Stage::PackOverrides],
                );
                stages
            }
        }
    }

    fn queue_stage(&self, stage: Stage) -> Stage {
        #[cfg(not(target_os = "android"))]
        if !matches!(self, Self::Java(_)) && matches!(stage, Stage::JavaFiles | Stage::JavaSetup) {
            return Stage::JavaCheck;
        }
        stage
    }

    fn queue_label(&self, stage: Stage) -> &'static str {
        #[cfg(not(target_os = "android"))]
        if !matches!(self, Self::Java(_)) && stage == Stage::JavaCheck {
            return tr!("准备 Java");
        }
        self.stage_label(stage)
    }
}

fn instance_stages(loader: Option<Loader>) -> Vec<Stage> {
    Stage::ALL
        .into_iter()
        .filter(|stage| match stage {
            Stage::Loader => loader.is_some(),
            Stage::Processors => matches!(loader, Some(Loader::Forge | Loader::NeoForge)),
            _ => true,
        })
        .collect()
}

fn runtime_label(game: &str, loader: Option<&LoaderSelection>) -> String {
    match loader {
        Some(loader) => format!(
            "Minecraft {game} - {} {}",
            loader.loader.label(),
            loader.build
        ),
        None => tr_format!("Minecraft {game} - 原版", game = game),
    }
}

impl Download {
    pub(super) fn fraction(&self) -> Option<f32> {
        if matches!(self.progress.stage, Stage::JavaCheck | Stage::JavaSetup) {
            return None;
        }
        if matches!(
            self.progress.stage,
            Stage::Metadata | Stage::Processors | Stage::PackOverrides | Stage::Save
        ) {
            None
        } else {
            self.progress
                .fraction()
                .map(|fraction| fraction.clamp(0., 1.))
        }
    }

    fn stage(&self) -> &'static str {
        match &self.state {
            DownloadState::Running {
                cancelling: true, ..
            } => tr!("正在取消"),
            DownloadState::Running { paused: true, .. } => tr!("暂停队列"),
            DownloadState::Running { .. } => self.kind.stage_label(self.progress.stage),
            DownloadState::Failed(_) => tr!("安装失败"),
        }
    }

    fn tone(&self) -> StatusTone {
        match self.state {
            DownloadState::Failed(_) => StatusTone::Danger,
            DownloadState::Running { paused: true, .. }
            | DownloadState::Running {
                cancelling: true, ..
            } => StatusTone::Warning,
            DownloadState::Running { .. } => StatusTone::Active,
        }
    }

    fn percent(&self) -> String {
        self.fraction().map_or_else(
            || "—".to_owned(),
            |fraction| format!("{:.0}%", fraction * 100.),
        )
    }

    fn feedback(&self) -> String {
        if matches!(self.state, DownloadState::Failed(_)) {
            tr_format!("失败 - {}", self.kind.stage_label(self.progress.stage))
        } else {
            self.stage().into()
        }
    }
}

impl AppShell {
    pub(super) fn start_local_pack(
        &mut self,
        request: migration::LocalPack,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = self.library.allocate_id();
        self.start_download(
            id,
            request.title.clone(),
            DownloadKind::LocalPack(request),
            window,
            cx,
        );
    }
    pub(super) fn start_migration(
        &mut self,
        name: String,
        profile: migration::Profile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = self.library.allocate_id();
        self.start_download(id, name, DownloadKind::Migration(profile), window, cx);
    }

    pub(super) fn start_local_mods(
        &mut self,
        id: ItemId,
        request: migration::LocalMods,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_download(
            id,
            tr!("导入本地模组").to_owned(),
            DownloadKind::LocalMods {
                request,
                origin: self.detail.origin,
            },
            window,
            cx,
        );
    }
    pub(super) fn sync_shared_content(
        &mut self,
        id: ItemId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(path) = self.library.sync_shared_content(id)
            && let Route::Detail(active) = self.route
            && self
                .library
                .instance(active)
                .and_then(Instance::content_directory)
                == Some(path.as_path())
        {
            self.sync_content_worlds(active, window, cx);
            self.prune_mod_selection(cx);
        }
        cx.notify();
    }

    pub(super) fn instance_busy(&self, id: ItemId) -> bool {
        let directory = self
            .library
            .instance(id)
            .and_then(Instance::content_directory);
        if directory.is_some_and(|dir| self.repairing.contains(dir))
            || self.game_launch.uses(id, directory)
        {
            return true;
        }
        self.downloads.iter().any(|job| {
            matches!(job.state, DownloadState::Running { .. })
                && (job.id == id
                    || directory.is_some_and(|path| {
                        self.library
                            .instance(job.id)
                            .and_then(Instance::content_directory)
                            == Some(path)
                    }))
        })
    }

    pub(super) fn forget_failed_download(&mut self, id: ItemId) {
        if let Some(index) = self
            .downloads
            .iter()
            .position(|job| job.id == id && matches!(job.state, DownloadState::Failed(_)))
        {
            self.downloads.remove(index).finish();
        }
    }

    pub(super) fn instance_install_state(&self, id: ItemId) -> Option<(&'static str, StatusTone)> {
        let job = self.downloads.iter().find(|job| job.id == id)?;
        Some((job.stage(), job.tone()))
    }

    pub(super) fn instance_download_button(
        &self,
        id: ItemId,
        cx: &Context<Self>,
    ) -> Option<Button> {
        let job = self.downloads.iter().find(|job| job.id == id)?;
        Some(
            Button::new(
                "view-instance-progress",
                if matches!(job.state, DownloadState::Failed(_)) {
                    tr!("查看错误")
                } else {
                    tr!("查看进度")
                },
            )
            .footer_action()
            .variant(ButtonVariant::Outline)
            .on_click(cx.listener(move |view, _, window, cx| view.open_download(id, window, cx))),
        )
    }

    pub(super) fn download_feedback(
        &self,
        id: ItemId,
    ) -> Option<(String, StatusTone, Option<f32>)> {
        let job = self.downloads.iter().find(|job| job.id == id)?;
        let tone = job.tone();
        Some((
            job.feedback(),
            tone,
            job.fraction()
                .filter(|_| !matches!(tone, StatusTone::Danger)),
        ))
    }

    pub(super) fn install_instance(
        &mut self,
        mut instance: Instance,
        version: Version,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if instance.version != version.id {
            self.notify_warning(tr!("选择的版本和实例配置不一致"), cx);
            return;
        }
        let java = instance
            .options
            .resolve(&self.game_settings.saved.game)
            .java;
        let location = self.game_settings.saved.isolation.location(instance.loader);
        if let Err(error) = self.apply_storage_policy(&mut instance, location) {
            self.notify_error(
                tr_format!("无法确定实例目录 - {error:#}", error = error),
                cx,
            );
            return;
        }
        let loader = if instance.loader == Loader::Vanilla {
            None
        } else {
            let Some(build) = &instance.build else {
                self.notify_warning(tr!("请先选择加载器版本"), cx);
                return;
            };
            Some(LoaderSelection {
                loader: instance.loader,
                build: build.clone(),
                java: match java {
                    minecraft::settings::JavaChoice::Major(major) => Some(major),
                    _ => None,
                },
            })
        };
        let id = instance.id;
        let title = instance.name.clone();
        self.library.instances.insert(0, instance);
        self.instance_list
            .refresh(&self.library.instances, window, cx);
        self.start_download(
            id,
            title,
            DownloadKind::Instance {
                version,
                loader,
                #[cfg(not(target_os = "android"))]
                java,
            },
            window,
            cx,
        );
    }

    pub(super) fn install_loader_change(
        &mut self,
        id: ItemId,
        version: Version,
        mut loader: Option<LoaderSelection>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(instance) = self.library.instance(id) else {
            return false;
        };
        if self.instance_busy(id) || instance.directory.is_none() || instance.version != version.id
        {
            return false;
        }
        let java = instance
            .options
            .resolve(&self.game_settings.saved.game)
            .java;
        if let Some(selection) = &mut loader
            && let minecraft::settings::JavaChoice::Major(major) = java
        {
            selection.java = Some(major);
        }
        self.start_download(
            id,
            instance.name.clone(),
            DownloadKind::LoaderChange {
                version,
                loader,
                origin: self.detail.origin,
                #[cfg(not(target_os = "android"))]
                java,
            },
            window,
            cx,
        );
        true
    }

    #[cfg(not(target_os = "android"))]
    pub(super) fn java_downloads(
        &self,
    ) -> impl Iterator<Item = (ItemId, &minecraft::java::Release, &'static str, StatusTone)> {
        self.downloads
            .iter()
            .filter_map(|download| match &download.kind {
                DownloadKind::Java(release) => {
                    let label = match download.tone() {
                        StatusTone::Active => tr!("安装中"),
                        _ => download.stage(),
                    };
                    Some((download.id, release, label, download.tone()))
                }
                _ => None,
            })
    }

    #[cfg(not(target_os = "android"))]
    pub(super) fn java_download(&self, release: &minecraft::java::Release) -> Option<ItemId> {
        self.java_downloads().find_map(|(id, queued, _, _)| {
            (queued.major == release.major
                && queued.distribution == release.distribution
                && queued.version == release.version)
                .then_some(id)
        })
    }

    #[cfg(not(target_os = "android"))]
    pub(super) fn install_java(
        &mut self,
        release: minecraft::java::Release,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(id) = self.java_download(&release) {
            self.open_download(id, window, cx);
            return;
        }
        let id = self.library.allocate_id();
        self.start_download(id, release.label(), DownloadKind::Java(release), window, cx);
    }

    #[cfg(target_os = "android")]
    pub(super) fn android_java_download(
        &self,
        major: u8,
    ) -> Option<(ItemId, &'static str, StatusTone)> {
        let download = self.downloads.iter().find(
            |download| matches!(download.kind, DownloadKind::Java(queued) if queued == major),
        )?;
        let label = if matches!(download.tone(), StatusTone::Active) {
            tr!("正在解包 Java…")
        } else {
            download.stage()
        };
        Some((download.id, label, download.tone()))
    }

    #[cfg(target_os = "android")]
    pub(super) fn unpack_java(&mut self, major: u8, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((id, _, _)) = self.android_java_download(major) {
            self.open_download(id, window, cx);
        } else {
            let id = self.library.allocate_id();
            self.start_download(
                id,
                tr_format!("内置 Java {major}", major = major),
                DownloadKind::Java(major),
                window,
                cx,
            );
        }
    }

    pub(super) fn install_mod(
        &mut self,
        id: ItemId,
        request: modrinth::InstallRequest,
        origin: Route,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.instance_busy(id) {
            self.start_download(
                id,
                request.title.clone(),
                DownloadKind::Mod { request, origin },
                window,
                cx,
            );
        }
    }

    pub(super) fn pack_download(&self, version_id: &str) -> Option<ItemId> {
        self.downloads.iter().find_map(|job| match &job.kind {
            DownloadKind::Pack(request) if request.version.id == version_id => Some(job.id),
            _ => None,
        })
    }

    pub(super) fn update_mods(
        &mut self,
        id: ItemId,
        request: modrinth::ModUpdateRequest,
        origin: Route,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.instance_busy(id) {
            let count = request.inputs.iter().filter(|item| item.selected).count();
            self.start_download(
                id,
                tr_format!("{count} 个模组", count = count),
                DownloadKind::ModUpdates { request, origin },
                window,
                cx,
            );
        }
    }

    pub(super) fn install_content(
        &mut self,
        id: ItemId,
        request: modrinth::ContentRequest,
        origin: Route,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.instance_busy(id) {
            self.start_download(
                id,
                request.title.clone(),
                DownloadKind::Content { request, origin },
                window,
                cx,
            );
        }
    }

    pub(super) fn import_world(
        &mut self,
        id: ItemId,
        request: world::WorldRequest,
        origin: Route,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.instance_busy(id) {
            let title = request.source.path().file_name().map_or_else(
                || tr!("世界存档").into(),
                |name| name.to_string_lossy().into_owned(),
            );
            self.start_download(
                id,
                title,
                DownloadKind::World { request, origin },
                window,
                cx,
            );
        }
    }

    pub(super) fn install_curseforge_resource(
        &mut self,
        id: ItemId,
        request: curseforge::ResourceRequest,
        origin: Route,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.instance_busy(id) {
            self.start_download(
                id,
                request.title.clone(),
                DownloadKind::CurseForgeResource { request, origin },
                window,
                cx,
            );
        }
    }

    pub(super) fn install_pack(
        &mut self,
        request: modrinth::PackRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(id) = self.pack_download(&request.version.id) {
            self.open_download(id, window, cx);
        } else {
            let id = self.library.allocate_id();
            self.start_download(
                id,
                request.title.clone(),
                DownloadKind::Pack(request),
                window,
                cx,
            );
        }
    }

    pub(super) fn start_pack_update(
        &mut self,
        id: ItemId,
        plan: Arc<modrinth::PackUpdatePlan>,
        choices: BTreeSet<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.instance_busy(id) {
            return;
        }
        let Some(instance) = self
            .library
            .instance(id)
            .filter(|item| item.shared_directory.is_none())
        else {
            return;
        };
        let Some(directory) = instance.directory.clone() else {
            return;
        };
        self.start_download(
            id,
            instance.name.clone(),
            DownloadKind::PackUpdate {
                plan,
                choices,
                directory,
                origin: self.detail.origin,
                #[cfg(not(target_os = "android"))]
                java: instance
                    .options
                    .resolve(&self.game_settings.saved.game)
                    .java,
            },
            window,
            cx,
        );
        if self.route == Route::Download(id) {
            self.download_origin = Route::Detail(id);
        }
    }

    pub(super) fn curseforge_pack_download(&self, id: u32) -> Option<ItemId> {
        self.downloads.iter().find_map(|job| match &job.kind {
            DownloadKind::CurseForgePack(request) if request.release.id == id => Some(job.id),
            _ => None,
        })
    }

    pub(super) fn install_curseforge_pack(
        &mut self,
        request: curseforge::PackRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(id) = self.curseforge_pack_download(request.release.id) {
            self.open_download(id, window, cx);
        } else {
            let id = self.library.allocate_id();
            self.start_download(
                id,
                request.title.clone(),
                DownloadKind::CurseForgePack(request),
                window,
                cx,
            );
        }
    }

    fn start_download(
        &mut self,
        id: ItemId,
        title: String,
        kind: DownloadKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.forget_failed_download(id);
        let source = self.game_settings.saved.download_source;
        let draft = matches!(kind, DownloadKind::Instance { .. });
        let prepared = persistence::Ticket::create().and_then(|ticket| {
            let target = if draft {
                persistence::Target::Draft(store::Record::new(
                    self.library.instance(id).expect("instance draft"),
                ))
            } else if kind.needs_existing_instance() {
                let directory = self
                    .library
                    .instance(id)
                    .and_then(|instance| instance.directory.clone())
                    .ok_or_else(|| anyhow::anyhow!(tr!("目标实例目录不存在")))?;
                persistence::Target::Instance(directory)
            } else {
                persistence::Target::Independent
            };
            let mut download = Download {
                id,
                title,
                progress: kind.initial_progress(),
                kind,
                state: DownloadState::Failed(String::new()),
                source,
                pause_changed_at: None,
                ticket,
                target,
            };
            download.save(persistence::State::Running)?;
            download
                .kind
                .with_imports(world::WorldSource::retain_for_download);
            download.start(false);
            Ok(download)
        });
        match prepared {
            Ok(download) => self.downloads.push(download),
            Err(error) => {
                if draft {
                    self.library.instances.retain(|instance| instance.id != id);
                    self.instance_list
                        .refresh(&self.library.instances, window, cx);
                }
                self.notify_error(format!("{error:#}"), cx);
                return;
            }
        }
        self.open_download(id, window, cx);
        self.watch_download(id, window, cx);
    }

    #[cfg(target_os = "android")]
    fn publish_downloads(&self, cx: &mut Context<Self>) {
        let (mut active, mut paused_count) = (0, 0);
        for task in &self.downloads {
            if let DownloadState::Running {
                paused, cancelling, ..
            } = task.state
            {
                if paused && !cancelling {
                    paused_count += 1;
                } else {
                    active += 1;
                }
            }
        }
        crate::android::downloads(cx, active, paused_count);
    }

    #[cfg(target_os = "android")]
    fn notification_action(&mut self, cx: &mut Context<Self>) {
        let Some(next) = crate::android::take_download_action() else {
            return;
        };
        let ids: Vec<_> = self
            .downloads
            .iter()
            .filter_map(|task| match task.state {
                DownloadState::Running {
                    paused,
                    cancelling: false,
                    ..
                } if paused != next => Some(task.id),
                _ => None,
            })
            .collect();
        for id in ids {
            self.toggle_download_pause(id, cx);
        }
        self.publish_downloads(cx);
    }

    fn watch_download(&self, id: ItemId, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(target_os = "android")]
        self.publish_downloads(cx);
        cx.spawn_in(window, async move |view, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(160))
                    .await;
                let active = view.update_in(cx, |view, window, cx| {
                    #[cfg(target_os = "android")]
                    view.notification_action(cx);
                    let running = view.poll_download(id, window, cx);
                    #[cfg(target_os = "android")]
                    if !running {
                        view.publish_downloads(cx);
                    }
                    running
                });
                if !matches!(active, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    fn poll_download(&mut self, id: ItemId, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(index) = self.downloads.iter().position(|job| job.id == id) else {
            return false;
        };
        let download = &mut self.downloads[index];
        let DownloadState::Running {
            job, cancelling, ..
        } = &download.state
        else {
            return false;
        };
        let progress = job.progress();
        if progress != download.progress {
            download.progress = progress;
            cx.notify();
        }
        let Some(result) = job.result() else {
            return true;
        };
        download.progress = job.progress();
        if *cancelling
            && (!(download.kind.is_java_extract()
                || matches!(
                    download.kind,
                    DownloadKind::PackUpdate { .. } | DownloadKind::ModUpdates { .. }
                ))
                || result.is_err())
        {
            self.discard_download(index, window, cx);
            return false;
        }

        if download.kind.needs_existing_instance() && self.library.instance(id).is_none() {
            self.discard_download(index, window, cx);
            return false;
        }
        if let Err(error) =
            result.and_then(|installed| self.complete_download(id, installed, window, cx))
        {
            let message = match self.downloads[index].kind {
                DownloadKind::ModUpdates { .. } | DownloadKind::PackUpdate { .. } => {
                    tr!("更新失败，可在进度页查看原因或重试")
                }
                DownloadKind::Migration(_)
                | DownloadKind::LocalPack(_)
                | DownloadKind::LocalMods { .. } => {
                    tr!("导入失败，可在进度页查看原因或重试")
                }
                _ => tr!("安装失败，可在进度页重试"),
            };
            self.downloads[index].state = DownloadState::Failed(format!("{error:#}"));
            self.downloads[index].save_failure();
            self.notify_error(message, cx);
            return false;
        }

        let download = self.downloads.remove(index);
        let action = match &download.kind {
            #[cfg(target_os = "android")]
            DownloadKind::Java(_) => tr!("已解包"),
            DownloadKind::ModUpdates { .. } | DownloadKind::PackUpdate { .. } => tr!("已更新"),
            DownloadKind::LoaderChange { .. } => tr!("已更换加载器"),
            DownloadKind::World { .. }
            | DownloadKind::Migration(_)
            | DownloadKind::LocalPack(_)
            | DownloadKind::LocalMods { .. } => tr!("已导入"),
            DownloadKind::Content { request, .. }
                if request.kind == modrinth::ContentKind::DataPack && request.world.is_none() =>
            {
                tr!("已下载")
            }
            DownloadKind::CurseForgeResource { request, .. } => match &request.target {
                curseforge::ResourceTarget::World => tr!("已导入"),
                curseforge::ResourceTarget::Content {
                    kind: modrinth::ContentKind::DataPack,
                    world: None,
                    ..
                } => tr!("已下载"),
                _ => tr!("已安装"),
            },
            _ => tr!("已安装"),
        };
        if let Err(error) = download.ticket.finish() {
            log::warn!("Clear finished download: {error:#}");
        } else {
            download.kind.release_imports();
        }
        if self.route == Route::Download(id) {
            match download.kind {
                DownloadKind::Java(_) => {
                    self.settings_tab = super::settings::SettingsTab::Java;
                    self.navigate_back(Route::Settings, window, cx);
                }
                DownloadKind::Instance { .. }
                | DownloadKind::Migration(_)
                | DownloadKind::LocalPack(_)
                | DownloadKind::Pack(_)
                | DownloadKind::CurseForgePack(_) => {
                    self.reveal_created_instance(id, window, cx);
                    self.show_detail(id, Route::Instances, DetailTab::Overview, window, cx);
                }
                DownloadKind::LoaderChange { origin, .. }
                | DownloadKind::PackUpdate { origin, .. } => {
                    self.show_detail(id, origin, DetailTab::Overview, window, cx);
                }
                DownloadKind::Mod { origin, .. }
                | DownloadKind::ModUpdates { origin, .. }
                | DownloadKind::LocalMods { origin, .. } => {
                    self.show_detail(id, origin, DetailTab::Mods, window, cx);
                }
                DownloadKind::Content { request, origin } => {
                    self.reveal_installed_content(
                        id,
                        origin,
                        request.kind.into(),
                        request.world.as_deref(),
                        window,
                        cx,
                    );
                }
                DownloadKind::World { origin, .. } => {
                    self.reveal_installed_content(
                        id,
                        origin,
                        ResourceKind::World,
                        None,
                        window,
                        cx,
                    );
                }
                DownloadKind::CurseForgeResource { request, origin } => match request.target {
                    curseforge::ResourceTarget::Mod { .. } => {
                        self.show_detail(id, origin, DetailTab::Mods, window, cx)
                    }
                    curseforge::ResourceTarget::Content { kind, world, .. } => self
                        .reveal_installed_content(
                            id,
                            origin,
                            kind.into(),
                            world.as_deref(),
                            window,
                            cx,
                        ),
                    curseforge::ResourceTarget::World => self.reveal_installed_content(
                        id,
                        origin,
                        ResourceKind::World,
                        None,
                        window,
                        cx,
                    ),
                },
            }
        } else if self.route == Route::Resources {
            self.sync_resources(window, cx);
        }
        self.check_visible_mod_updates(id, cx);
        self.notify_success(format!("「{}」{action}", download.title), cx);
        false
    }

    fn reveal_installed_content(
        &mut self,
        id: ItemId,
        origin: Route,
        kind: ResourceKind,
        world: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let world = world.and_then(|folder| {
            self.library
                .instance(id)?
                .worlds
                .iter()
                .find(|world| world.record.folder == folder)
                .map(|world| world.id)
        });
        self.show_detail(id, origin, DetailTab::Content, window, cx);
        self.set_content_kind(kind, world, window, cx);
    }

    fn complete_download(
        &mut self,
        id: ItemId,
        result: InstallResult,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        let destination = self
            .downloads
            .iter()
            .find(|download| download.id == id)
            .ok_or_else(|| anyhow::anyhow!(tr!("下载任务不存在")))?
            .ticket
            .destination()?;
        match result {
            InstallResult::Migration(staged) => {
                let download = self
                    .downloads
                    .iter()
                    .find(|download| download.id == id)
                    .ok_or_else(|| anyhow::anyhow!(tr!("下载任务不存在")))?;
                let DownloadKind::Migration(profile) = &download.kind else {
                    unreachable!("migration result");
                };
                let mut instance = Instance::new(
                    id,
                    download.title.clone(),
                    staged.version.id.clone(),
                    profile
                        .loader
                        .as_ref()
                        .map_or(Loader::Vanilla, |loader| loader.loader),
                    profile.loader.as_ref().map(|loader| loader.build.clone()),
                );
                instance.version_kind = Some(version_kind(&staged.version));
                instance.java_requirement = staged.runtime.required_java;
                instance.launch_version = Some(staged.runtime.launch_version);
                instance.directory = Some(store::finish_migration(
                    &instance,
                    staged.directory,
                    &destination,
                )?);
                self.library
                    .local_game_versions
                    .insert(instance.version.clone());
                self.insert_transferred_instance(instance, window, cx);
            }
            InstallResult::Java => {
                if self.route != Route::Download(id) {
                    self.refresh_java(window, cx);
                }
                return Ok(());
            }
            InstallResult::Instance(version) => {
                if let Some(DownloadKind::LoaderChange { loader, .. }) = self
                    .downloads
                    .iter()
                    .find(|job| job.id == id)
                    .map(|job| &job.kind)
                {
                    let instance = self
                        .library
                        .instance_mut(id)
                        .ok_or_else(|| anyhow::anyhow!(tr!("目标实例不存在")))?;
                    store::save_loader_change(instance, loader.as_ref(), &version)?;
                    instance.loader = loader
                        .as_ref()
                        .map_or(Loader::Vanilla, |selection| selection.loader);
                    instance.build = loader.as_ref().map(|selection| selection.build.clone());
                    instance.java_requirement = version.required_java;
                    instance.launch_version = Some(version.launch_version);
                    instance.mod_updates.invalidate();
                    if let Some(form) = self.detail.settings.get_mut(&id) {
                        form.game.set_java_requirement(
                            version.required_java,
                            &self.game_settings,
                            window,
                            cx,
                        );
                    }
                    self.instance_list
                        .refresh(&self.library.instances, window, cx);
                    return Ok(());
                }
                let instance = self
                    .library
                    .instance_mut(id)
                    .ok_or_else(|| anyhow::anyhow!(tr!("目标实例不存在")))?;
                instance.directory = Some(store::save_new_instance(
                    instance,
                    &version,
                    None,
                    &destination,
                )?);
                instance.java_requirement = version.required_java;
                instance.launch_version = Some(version.launch_version);
                let installed_game = instance.version.clone();
                if let Some(form) = self.detail.settings.get_mut(&id) {
                    form.game.set_java_requirement(
                        version.required_java,
                        &self.game_settings,
                        window,
                        cx,
                    );
                }
                if !self.library.inherit_shared_content(id)
                    && store::reload_instance_contents(&mut self.library, id) != 0
                {
                    self.notify_warning(tr!("实例已创建，部分共享内容读取失败。"), cx);
                }
                if self.library.home.is_none() {
                    self.library.home = Some(id);
                }
                self.library.local_game_versions.insert(installed_game);
            }
            InstallResult::Mods(staged) => {
                let instance = self
                    .library
                    .instance(id)
                    .ok_or_else(|| anyhow::anyhow!(tr!("目标实例不存在")))?;
                let installed: Vec<_> = store::install_mods(instance, staged)?
                    .into_iter()
                    .map(|record| InstalledMod {
                        id: self.library.allocate_id(),
                        record,
                        enabled: true,
                    })
                    .collect();
                let instance = self
                    .library
                    .instance_mut(id)
                    .ok_or_else(|| anyhow::anyhow!(tr!("目标实例不存在")))?;
                instance.mods.splice(0..0, installed);
                instance.mod_updates.invalidate();
            }
            InstallResult::ModUpdates(staged) => {
                let instance = self
                    .library
                    .instance_mut(id)
                    .ok_or_else(|| anyhow::anyhow!(tr!("目标实例不存在")))?;
                for change in staged.updates {
                    if let Some(item) = instance
                        .mods
                        .iter_mut()
                        .find(|item| item.record == change.before.record)
                    {
                        item.record = change.after;
                        item.enabled = change.before.enabled;
                    }
                }
                instance.mod_updates.invalidate();
                self.prune_mod_selection(cx);
            }
            InstallResult::Content(staged) => {
                let directory = self
                    .library
                    .instance(id)
                    .and_then(Instance::content_directory)
                    .ok_or_else(|| anyhow::anyhow!(tr!("目标实例目录不存在")))?;
                let record = store::install_content(directory, staged)?;
                let item = InstalledAsset {
                    id: self.library.allocate_id(),
                    record,
                };
                self.library
                    .instance_mut(id)
                    .ok_or_else(|| anyhow::anyhow!(tr!("目标实例不存在")))?
                    .assets
                    .insert(0, item);
            }
            InstallResult::World(staged) => {
                let directory = self
                    .library
                    .instance(id)
                    .and_then(Instance::content_directory)
                    .ok_or_else(|| anyhow::anyhow!(tr!("目标实例目录不存在")))?;
                let download = self
                    .downloads
                    .iter()
                    .find(|download| download.id == id)
                    .ok_or_else(|| anyhow::anyhow!(tr!("下载任务不存在")))?;
                let (record, contents) = store::install_world(directory, staged, |folder| {
                    download.save(persistence::State::PublishingWorld(folder.to_owned()))
                })?;
                let world_id = self.library.allocate_id();
                let assets: Vec<_> = contents
                    .into_iter()
                    .map(|record| InstalledAsset {
                        id: self.library.allocate_id(),
                        record,
                    })
                    .collect();
                let instance = self
                    .library
                    .instance_mut(id)
                    .ok_or_else(|| anyhow::anyhow!(tr!("目标实例不存在")))?;
                instance.worlds.insert(
                    0,
                    WorldSave {
                        id: world_id,
                        record,
                    },
                );
                instance.assets.extend(assets);
                if self.route == Route::Detail(id) {
                    self.sync_content_worlds(id, window, cx);
                }
            }
            InstallResult::PackUpdated(staged) => {
                let instance = self
                    .library
                    .instance_mut(id)
                    .ok_or_else(|| anyhow::anyhow!(tr!("目标实例不存在")))?;
                instance.version_kind = Some(version_kind(&staged.game));
                instance.version = staged.game.id.clone();
                instance.loader = staged
                    .loader
                    .as_ref()
                    .map_or(Loader::Vanilla, |loader| loader.loader);
                instance.build = staged.loader.map(|loader| loader.build);
                instance.java_requirement = staged.runtime.required_java;
                instance.launch_version = Some(staged.runtime.launch_version);
                if let Some(pack) = &mut instance.pack {
                    pack.record = staged.pack;
                }
                self.library.local_game_versions.insert(staged.game.id);
                let failed = store::reload_instance_contents(&mut self.library, id);
                if failed != 0 {
                    self.notify_warning(tr!("部分实例内容读取失败。"), cx);
                }
                if let Some(form) = self.detail.settings.get_mut(&id) {
                    form.game.set_java_requirement(
                        staged.runtime.required_java,
                        &self.game_settings,
                        window,
                        cx,
                    );
                }
                self.instance_list
                    .refresh(&self.library.instances, window, cx);
            }
            InstallResult::Pack(staged) => {
                let mut instance = Instance::new(
                    id,
                    staged.pack.title.clone(),
                    staged.game.id.clone(),
                    staged
                        .loader
                        .as_ref()
                        .map_or(Loader::Vanilla, |loader| loader.loader),
                    staged.loader.map(|loader| loader.build),
                );
                instance.version_kind = Some(version_kind(&staged.game));
                instance.java_requirement = staged.runtime.required_java;
                instance.launch_version = Some(staged.runtime.launch_version.clone());
                instance.pack = Some(InstalledPack {
                    record: staged.pack,
                    icon: staged
                        .icon
                        .map(|bytes| Image::from_bytes(ImageFormat::Png, bytes).into()),
                });
                self.apply_storage_policy(&mut instance, staged.location)?;
                let worlds = store::installed_worlds(staged.directory.path())?;
                instance.assets = store::installed_content(staged.directory.path(), &worlds)?
                    .into_iter()
                    .map(|record| InstalledAsset {
                        id: self.library.allocate_id(),
                        record,
                    })
                    .collect();
                instance.worlds = worlds
                    .into_iter()
                    .map(|record| WorldSave {
                        id: self.library.allocate_id(),
                        record,
                    })
                    .collect();
                let game = staged.directory.path().join("game");
                instance.directory = Some(store::save_new_instance(
                    &instance,
                    &staged.runtime,
                    Some((&game, &staged.mods)),
                    &destination,
                )?);
                instance.mods = staged
                    .mods
                    .into_iter()
                    .map(|record| InstalledMod {
                        id: self.library.allocate_id(),
                        record,
                        enabled: true,
                    })
                    .collect();
                if instance.shared_directory.is_some()
                    || self.downloads.iter().any(|download| {
                        download.id == id && matches!(download.kind, DownloadKind::LocalPack(_))
                    })
                {
                    let failed = store::load_instance_contents(&mut instance, &mut self.library);
                    if failed != 0 {
                        self.notify_warning(tr!("部分实例内容读取失败。"), cx);
                    }
                }
                self.library
                    .local_game_versions
                    .insert(instance.version.clone());
                self.library.instances.insert(0, instance);
                if self.library.home.is_none() {
                    self.library.home = Some(id);
                }
                self.instance_list
                    .refresh(&self.library.instances, window, cx);
            }
        }
        self.sync_shared_content(id, window, cx);
        Ok(())
    }

    fn retry_download(&mut self, id: ItemId, window: &mut Window, cx: &mut Context<Self>) {
        if self.instance_busy(id) {
            self.notify_warning(tr!("实例正在使用，请稍后重试下载。"), cx);
            return;
        }
        let Some(download) = self.downloads.iter_mut().find(|job| job.id == id) else {
            return;
        };
        if matches!(download.state, DownloadState::Failed(_)) {
            download.progress = download.kind.initial_progress();
            download.pause_changed_at = None;
            let previous = download.source;
            download.source = self.game_settings.saved.download_source;
            if let Err(error) = download.save(persistence::State::Running) {
                download.source = previous;
                self.notify_error(format!("{error:#}"), cx);
                return;
            }
            download.start(false);
            self.watch_download(id, window, cx);
            cx.notify();
        }
    }

    fn toggle_download_pause(&mut self, id: ItemId, cx: &mut Context<Self>) {
        if let Some(download) = self.downloads.iter_mut().find(|job| job.id == id) {
            let next = match &download.state {
                DownloadState::Running {
                    paused,
                    cancelling: false,
                    ..
                } => !paused,
                _ => return,
            };
            if let Err(error) = download.save(if next {
                persistence::State::Paused
            } else {
                persistence::State::Running
            }) {
                self.notify_error(format!("{error:#}"), cx);
                return;
            }
            if let DownloadState::Running {
                job,
                paused,
                cancelling: false,
            } = &mut download.state
            {
                *paused = next;
                job.set_paused(next);
                download.pause_changed_at = Some(Instant::now());
                #[cfg(target_os = "android")]
                self.publish_downloads(cx);
                cx.notify();
            }
        }
    }

    fn cancel_download(&mut self, id: ItemId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.downloads.iter().position(|job| job.id == id) else {
            return;
        };
        if let Err(error) = self.downloads[index].save(persistence::State::Cancelled) {
            self.notify_error(format!("{error:#}"), cx);
            return;
        }
        match &mut self.downloads[index].state {
            DownloadState::Running {
                job, cancelling, ..
            } => {
                *cancelling = true;
                job.cancel();
                cx.notify();
            }
            DownloadState::Failed(_) => self.discard_download(index, window, cx),
        }
    }

    fn discard_download(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let download = self.downloads.remove(index);
        let id = download.id;
        let creates_instance = matches!(download.kind, DownloadKind::Instance { .. });
        if creates_instance {
            self.library.instances.retain(|instance| instance.id != id);
            self.detail.settings.remove(&id);
            self.instance_list
                .refresh(&self.library.instances, window, cx);
        }
        if self.route == Route::Download(id)
            || (creates_instance && self.route == Route::Detail(id))
        {
            self.leave_download(window, cx);
        } else if self.route == Route::Resources {
            self.sync_resources(window, cx);
        }
        let message = if download.kind.is_java_extract() {
            tr!("已取消解包")
        } else {
            tr!("已取消下载")
        };
        download.finish();
        self.notify_message(message, cx);
    }

    pub(super) fn open_download(
        &mut self,
        id: ItemId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.route == Route::Create {
            self.download_origin = self.create_origin;
        } else if !matches!(self.route, Route::Download(_)) {
            self.download_origin = self.route;
        }
        self.navigate(Route::Download(id), window, cx);
    }

    fn leave_download(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let origin = match self.download_origin {
            Route::Detail(id) if self.library.instance(id).is_none() => Route::Instances,
            origin => origin,
        };
        self.navigate_back(origin, window, cx);
        if origin == Route::Resources {
            self.sync_resources(window, cx);
        }
    }

    pub(super) fn download_tile(&self, scale: f32, cx: &Context<Self>) -> Option<impl IntoElement> {
        let job = self
            .downloads
            .iter()
            .rev()
            .find(|job| matches!(job.state, DownloadState::Running { .. }))
            .or_else(|| self.downloads.last())?;
        Some(self.download_card(job, scale, false, cx))
    }

    pub(super) fn download_card(
        &self,
        job: &Download,
        scale: f32,
        compact: bool,
        cx: &Context<Self>,
    ) -> Div {
        let colors = palette(cx);
        let id = job.id;
        let extra = self.downloads.len() - 1;
        let feedback = job.feedback();
        let failed = matches!(job.state, DownloadState::Failed(_));
        let fraction = job.fraction().filter(|_| !failed);
        let accent = match job.tone() {
            StatusTone::Danger => colors.danger,
            StatusTone::Warning => colors.warning,
            _ => colors.accent,
        };
        let subtitle = if !compact && extra > 0 {
            tr_format!(
                "{feedback} - 另有 {extra} 项",
                feedback = feedback,
                extra = extra
            )
        } else if !failed && let Some(file) = &job.progress.file {
            format!("{feedback} - {file}")
        } else {
            feedback
        };
        let title = TEXT_LABEL
            .apply_scaled(
                div()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .child(job.title.clone()),
                scale,
            )
            .font_weight(FontWeight::SEMIBOLD);
        let detail = TEXT_CAPTION.apply_scaled(
            status(subtitle.clone(), job.tone(), cx)
                .text_ellipsis()
                .whitespace_nowrap(),
            scale,
        );
        let percent = fraction.map(|_| {
            TEXT_LABEL.apply_scaled(
                div()
                    .flex_shrink_0()
                    .text_color(colors.accent)
                    .child(job.percent()),
                scale,
            )
        });
        let glyph = div()
            .size(if compact {
                SPACE_S6 * scale
            } else {
                BUTTON_SMALL * scale
            })
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(colors.surface_selected)
            .text_color(accent)
            .child(scaled_icon(IconName::Download, scale));
        let meter = fraction.map(|fraction| {
            progress(("tile-progress", id), tr!("活动下载文件进度"), fraction, cx)
                .h(INSTALL_TILE_METER_HEIGHT * scale)
                .border(gpui_kit::Pixels::ZERO)
        });
        let content = if compact {
            column()
                .w_full()
                .gap(SPACE_S1 * scale)
                .child(title.pr(SIDEBAR_SWITCH_WIDTH))
                .child(
                    row()
                        .gap(SPACE_S2 * scale)
                        .child(glyph)
                        .child(detail.flex_1().min_w_0())
                        .children(percent),
                )
                .children(meter)
        } else {
            row()
                .items_start()
                .w_full()
                .py(SPACE_S1 * scale)
                .gap(SPACE_S2 * scale)
                .child(glyph)
                .child(
                    column()
                        .flex_1()
                        .gap(SPACE_S2 * scale)
                        .child(
                            row()
                                .gap(SPACE_S2 * scale)
                                .child(
                                    column()
                                        .flex_1()
                                        .gap(SPACE_S1 * scale)
                                        .child(title)
                                        .child(detail),
                                )
                                .children(percent),
                        )
                        .children(meter),
                )
        };
        div()
            .relative()
            .when(compact, |tile| tile.flex().flex_col())
            .bg(colors
                .canvas
                .opacity(self.appearance.workspace_surface_opacity()))
            .border(STROKE_DIVIDER)
            .border_color(colors.border)
            .child({
                let button = Button::with_content(
                    "active-downloads",
                    tr_format!(
                        "下载任务，{}，{subtitle}{}",
                        job.title,
                        fraction.map_or_else(String::new, |_| format!("，{}", job.percent())),
                        subtitle = subtitle
                    ),
                    content,
                )
                .layout_scale(scale)
                .tile()
                .full_width()
                .variant(ButtonVariant::Ghost)
                .on_click(
                    cx.listener(move |view, _, window, cx| view.open_download(id, window, cx)),
                );
                if compact {
                    button.fill_height((SIDEBAR_CARD_HEIGHT - STROKE_DIVIDER * 2.) / scale)
                } else {
                    button
                }
            })
            .child(state_feedback(
                job.pause_changed_at,
                div()
                    .absolute()
                    .left(-STROKE_DIVIDER)
                    .top(-STROKE_DIVIDER)
                    .bottom(-STROKE_DIVIDER)
                    .w(INSTALL_TILE_ACCENT_WIDTH * scale)
                    .bg(accent),
            ))
    }

    pub(super) fn download_page(
        &self,
        id: ItemId,
        compact_header: bool,
        cx: &Context<Self>,
    ) -> PageScaffold {
        let Some(job) = self.downloads.iter().find(|job| job.id == id) else {
            return PageScaffold::new("no-downloads", tr!("下载"), DESKTOP_MAIN_PADDING)
                .body(empty(tr!("暂无活动下载。"), cx));
        };
        let colors = palette(cx);
        let (paused, cancelling, error) = match &job.state {
            DownloadState::Running {
                paused, cancelling, ..
            } => (*paused, *cancelling, None),
            DownloadState::Failed(error) => (false, false, Some(error.as_str())),
        };
        let back = Button::labeled_icon("back-from-download", tr!("返回"), IconName::ArrowLeft)
            .tile()
            .variant(ButtonVariant::AccentGhost)
            .size(ControlSize::Small)
            .on_click(cx.listener(|view, _, window, cx| view.leave_download(window, cx)));
        let actions = |back| {
            row()
                .gap(SPACE_S2)
                .children(back)
                .child(
                    Button::new("cancel-download", tr!("取消任务"))
                        .tile()
                        .variant(ButtonVariant::Danger)
                        .size(ControlSize::Small)
                        .state(ButtonState::disabled_if(
                            cancelling
                                || (error.is_none()
                                    && job.progress.stage == Stage::Save
                                    && matches!(job.kind, DownloadKind::PackUpdate { .. })),
                        ))
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.cancel_download(id, window, cx)
                        })),
                )
                .children(error.is_none().then(|| {
                    Button::new(
                        "pause-download",
                        if paused { tr!("继续") } else { tr!("暂停") },
                    )
                    .tile()
                    .variant(ButtonVariant::Outline)
                    .size(ControlSize::Small)
                    .state(ButtonState::disabled_if(
                        cancelling || job.progress.stage == Stage::Save,
                    ))
                    .on_click(cx.listener(move |view, _, _, cx| view.toggle_download_pause(id, cx)))
                }))
                .children(error.is_some().then(|| {
                    Button::new("retry-download", tr!("重试"))
                        .tile()
                        .variant(ButtonVariant::Primary)
                        .size(ControlSize::Small)
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.retry_download(id, window, cx)
                        }))
                }))
        };

        let (page_title, configuration) = match &job.kind {
            DownloadKind::LocalPack(request) => (
                tr!("导入本地整合包").into(),
                runtime_label(&request.preview.game, request.preview.loader.as_ref()),
            ),
            DownloadKind::Migration(profile) => (
                tr!("导入已有实例").into(),
                runtime_label(&profile.game, profile.loader.as_ref()),
            ),
            DownloadKind::LocalMods { request, .. } => (
                tr!("导入本地模组").into(),
                tr_format!("{count} 个模组文件", count = request.files.len()),
            ),
            #[cfg(not(target_os = "android"))]
            DownloadKind::Java(release) => (
                tr!("安装 Java").into(),
                format!("Java {} - JRE", release.major),
            ),
            #[cfg(target_os = "android")]
            DownloadKind::Java(major) => (
                tr!("解包 Java 运行时").into(),
                format!("Java {major} - JRE"),
            ),
            DownloadKind::Instance {
                version, loader, ..
            } => (
                tr!("安装实例").into(),
                runtime_label(&version.id, loader.as_ref()),
            ),
            DownloadKind::LoaderChange {
                version, loader, ..
            } => (
                tr!("更换 Mod 加载器").into(),
                runtime_label(&version.id, loader.as_ref()),
            ),
            DownloadKind::Mod { request, .. } => {
                let name = self
                    .library
                    .instance(id)
                    .map_or("", |target| target.name.as_str());
                (
                    tr!("安装模组").into(),
                    format!(
                        "{name} - Minecraft {} - {}",
                        request.game,
                        request.loader.label()
                    ),
                )
            }
            DownloadKind::ModUpdates { request, .. } => {
                let name = self
                    .library
                    .instance(id)
                    .map_or("", |target| target.name.as_str());
                (
                    if request
                        .inputs
                        .iter()
                        .filter(|input| input.selected)
                        .nth(1)
                        .is_some()
                    {
                        tr!("批量更新模组")
                    } else {
                        tr!("更新模组")
                    }
                    .into(),
                    format!(
                        "{name} - Minecraft {} - {}",
                        request.game,
                        request.loader.label()
                    ),
                )
            }
            DownloadKind::Pack(request) => (
                tr!("安装整合包").into(),
                job.progress.pack_runtime.as_ref().map_or_else(
                    || format!("Modrinth - {}", request.version.version_number),
                    |runtime| runtime_label(&runtime.game, runtime.loader.as_ref()),
                ),
            ),
            DownloadKind::CurseForgePack(request) => (
                tr!("安装整合包").into(),
                job.progress.pack_runtime.as_ref().map_or_else(
                    || {
                        format!(
                            "{} - {}",
                            if request.client.preview() {
                                tr!("CurseForge 预览")
                            } else {
                                "CurseForge"
                            },
                            request.release.name
                        )
                    },
                    |runtime| runtime_label(&runtime.game, runtime.loader.as_ref()),
                ),
            ),
            DownloadKind::PackUpdate { plan, .. } => (
                tr!("更新整合包").into(),
                format!("{} → {}", plan.current.version, plan.target.version_number),
            ),
            DownloadKind::CurseForgeResource { request, .. } => {
                use curseforge::ResourceTarget;
                let target = self.library.instance(id);
                let name = target.map_or("", |target| target.name.as_str());
                let source = if request.client.preview() {
                    tr!("CurseForge 预览")
                } else {
                    "CurseForge"
                };
                let (title, detail) = match &request.target {
                    ResourceTarget::Mod { loader, .. } => {
                        (tr!("安装模组").into(), format!(" - {}", loader.label()))
                    }
                    ResourceTarget::Content { kind, world, .. } => {
                        let title = if *kind == modrinth::ContentKind::DataPack && world.is_none() {
                            tr!("下载数据包").into()
                        } else {
                            tr_format!("安装{}", ResourceKind::from(*kind).label())
                        };
                        let detail = world
                            .as_deref()
                            .and_then(|folder| {
                                target?
                                    .worlds
                                    .iter()
                                    .find(|world| world.record.folder == folder)
                            })
                            .map_or_else(String::new, |world| format!(" - {}", world.record.name));
                        (title, detail)
                    }
                    ResourceTarget::World => (tr!("导入世界存档").into(), String::new()),
                };
                (
                    title,
                    format!("{name}{detail} - Minecraft {} - {source}", request.game),
                )
            }
            DownloadKind::Content { request, .. } => {
                let target = self.library.instance(id);
                let name = target.map_or("", |target| target.name.as_str());
                let world = request
                    .world
                    .as_deref()
                    .and_then(|folder| {
                        target?
                            .worlds
                            .iter()
                            .find(|world| world.record.folder == folder)
                    })
                    .map_or_else(String::new, |world| format!(" - {}", world.record.name));
                (
                    if request.kind == modrinth::ContentKind::DataPack && request.world.is_none() {
                        tr!("下载数据包").into()
                    } else {
                        tr_format!("安装{}", ResourceKind::from(request.kind).label())
                    },
                    format!(
                        "{name}{world} - Minecraft {} - {}",
                        request.game, request.version.version_number
                    ),
                )
            }
            DownloadKind::World { .. } => (
                tr!("导入世界存档").into(),
                self.library
                    .instance(id)
                    .map_or_else(String::new, |target| {
                        format!("{} - Minecraft {}", target.name, target.version)
                    }),
            ),
        };
        let fraction = job.fraction().filter(|_| error.is_none());
        let progress_label = if job.progress.stage == Stage::PackArchive {
            tr!("整合包下载进度")
        } else if job.kind.is_java_extract() {
            tr!("解包进度")
        } else {
            tr!("文件进度")
        };
        let waiting =
            (fraction.is_none() && error.is_none() && !paused && !cancelling).then(|| {
                match job.progress.stage {
                    Stage::PackArchive => tr!("正在获取整合包文件…"),
                    Stage::Metadata if job.kind.is_pack() => tr!("正在读取整合包清单与依赖…"),
                    Stage::Processors => tr!("正在运行加载器安装处理器…"),
                    Stage::PackOverrides => tr!("正在应用整合包配置…"),
                    Stage::Save => tr!("正在保存安装结果…"),
                    #[cfg(not(target_os = "android"))]
                    Stage::JavaCheck => tr!("正在验证可用的 Java 运行时…"),
                    #[cfg(target_os = "android")]
                    Stage::JavaCheck => tr!("正在检查内置 Java…"),
                    #[cfg(target_os = "android")]
                    Stage::JavaFiles => tr!("正在解包 Java…"),
                    Stage::JavaSetup => tr!("正在解压并检查 Java…"),
                    _ if matches!(job.kind, DownloadKind::World { .. }) => tr!("正在检查存档文件…"),
                    _ => tr!("正在准备下载文件…"),
                }
            });
        let failure = error.map(|message| {
            let phase = job.kind.stage_label(job.progress.stage);
            let item = job.progress.file.as_deref().unwrap_or(&job.title);
            let details = tr_format!(
                "{}\n失败阶段 - {phase}\n{item}\n\n{message}",
                job.title,
                phase = phase,
                item = item,
                message = message
            );
            self.workspace_panel(cx)
                .id("install-error")
                .role(Role::Alert)
                .border_color(colors.danger)
                .child(
                    row()
                        .justify_between()
                        .child(TEXT_H3.apply(status(
                            tr_format!("失败 - {phase}", phase = phase),
                            StatusTone::Danger,
                            cx,
                        )))
                        .child(
                            Button::new("copy-install-error", tr!("复制错误详情"))
                                .tile()
                                .variant(ButtonVariant::Outline)
                                .size(ControlSize::Small)
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        details.clone(),
                                    ));
                                    view.notify_success(tr!("已复制错误详情"), cx);
                                })),
                        ),
                )
                .child(TEXT_CAPTION.apply(muted(item.to_owned(), cx)))
                .child(
                    column()
                        .id("install-error-detail")
                        .gap(SPACE_S1)
                        .max_h(BUTTON_LARGE * 3.)
                        .overflow_y_scroll()
                        .children(
                            message
                                .lines()
                                .map(|line| TEXT_BODY.apply(div().child(line.to_owned()))),
                        ),
                )
        });
        let summary = self
            .workspace_panel(cx)
            .flex_1()
            .flex_grow(1.3)
            .min_w_0()
            .p(SPACE_S6)
            .gap(SPACE_S6)
            .child(
                column()
                    .gap(SPACE_S1)
                    .child(TEXT_H2.apply(div().child(job.title.clone())))
                    .child(TEXT_CAPTION.apply(muted(configuration, cx)))
                    .children(
                        (matches!(
                            job.kind,
                            DownloadKind::Instance { .. } | DownloadKind::LoaderChange { .. }
                        ) || job.kind.is_pack())
                        .then(|| match job.source {
                            GameDownloadSource::Official => None,
                            GameDownloadSource::Bmclapi => {
                                Some(tr!("游戏文件优先使用 BMCLAPI 镜像"))
                            }
                            GameDownloadSource::Auto => {
                                Some(tr!("自动选择游戏文件下载源（官方源 / BMCLAPI 镜像）"))
                            }
                        })
                        .flatten()
                        .map(|label| TEXT_CAPTION.apply(muted(label, cx))),
                    ),
            )
            .children(error.is_none().then(|| {
                column()
                    .gap(SPACE_S1)
                    .id("install-current")
                    .role(Role::Status)
                    .child(status(job.stage(), job.tone(), cx))
                    .children(job.progress.file.as_ref().map(|file| {
                        TEXT_BODY.apply(
                            div()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(file.clone()),
                        )
                    }))
            }))
            .child(
                column()
                    .gap(SPACE_S2)
                    .children(fraction.map(|fraction| {
                        column()
                            .gap(SPACE_S2)
                            .child(
                                row()
                                    .items_baseline()
                                    .justify_between()
                                    .child(TEXT_CAPTION.apply(muted(progress_label, cx)))
                                    .child(TEXT_DISPLAY.apply(div().child(job.percent()))),
                            )
                            .child(progress("download-progress", progress_label, fraction, cx))
                    }))
                    .children(
                        waiting.map(|message| loading_indicator("install-preparing", message, cx)),
                    )
                    .children((job.progress.total_files > 0).then(|| {
                        TEXT_CAPTION.apply(muted(
                            tr_format!(
                                "{} {}/{} 个文件",
                                if matches!(job.kind, DownloadKind::World { .. }) {
                                    tr!("已复制")
                                } else {
                                    tr!("已校验")
                                },
                                job.progress.files,
                                job.progress.total_files
                            ),
                            cx,
                        ))
                    }))
                    .children(
                        (job.progress.total_bytes > 0 || job.progress.bytes > 0).then(|| {
                            let transferred = job.progress.bytes as f64 / (1024. * 1024.);
                            let total = job.progress.total_bytes as f64 / (1024. * 1024.);
                            let label = if total > 0. {
                                format!("{transferred:.1} / {total:.1} MiB")
                            } else {
                                tr_format!("已接收 {transferred:.1} MiB", transferred = transferred)
                            };
                            TEXT_CAPTION.apply(muted(label, cx))
                        }),
                    ),
            );
        let queue_stage = job.kind.queue_stage(job.progress.stage);
        let selection_fill = crate::design_system::panel_selection_fill(
            self.appearance.workspace_surface(cx),
            colors,
        );
        let queue = self
            .workspace_panel(cx)
            .flex_1()
            .p(SPACE_S6)
            .child(TEXT_H3.apply(div().child(tr!("安装任务"))))
            .child(
                div()
                    .id("install-task-list")
                    .role(Role::List)
                    .aria_label(tr!("安装任务"))
                    .children(job.kind.stages(&job.progress).into_iter().enumerate().map(
                        |(index, stage)| {
                            let current = stage == queue_stage;
                            let (state, tone) = match stage.cmp(&queue_stage) {
                                std::cmp::Ordering::Less => (tr!("已完成"), StatusTone::Success),
                                std::cmp::Ordering::Equal
                                    if matches!(job.tone(), StatusTone::Active) =>
                                {
                                    (tr!("进行中"), StatusTone::Active)
                                }
                                std::cmp::Ordering::Equal => (job.stage(), job.tone()),
                                std::cmp::Ordering::Greater => (tr!("等待中"), StatusTone::Neutral),
                            };
                            row()
                                .id(("install-task", index))
                                .role(Role::ListItem)
                                .relative()
                                .justify_between()
                                .min_h(INSTALL_TASK_ROW_HEIGHT)
                                .px(SPACE_S2)
                                .py(SPACE_S1)
                                .border_t(STROKE_DIVIDER)
                                .border_color(colors.border)
                                .when(current, |row| {
                                    row.bg(selection_fill).child(state_feedback(
                                        job.pause_changed_at,
                                        div()
                                            .absolute()
                                            .left_0()
                                            .top_0()
                                            .bottom_0()
                                            .w(STROKE_SELECTION)
                                            .bg(if paused && !cancelling {
                                                colors.warning
                                            } else {
                                                colors.accent
                                            }),
                                    ))
                                })
                                .child(TEXT_BODY.apply(
                                    div().min_w_0().flex_1().child(job.kind.queue_label(stage)),
                                ))
                                .child(
                                    status(state, tone, cx)
                                        .when(!matches!(tone, StatusTone::Active), |text| {
                                            TEXT_CAPTION.apply(text)
                                        })
                                        .flex_shrink_0(),
                                )
                        },
                    )),
            );

        let mut page = PageScaffold::new(("download-page", id), page_title, DESKTOP_MAIN_PADDING);
        let back = page.place_back(back, compact_header);
        page.frame_width(INSTALL_DESKTOP_MAX_WIDTH)
            .actions(actions(back))
            .body(
                column()
                    .gap(SPACE_S4)
                    .children((self.downloads.len() > 1).then(|| {
                        row()
                            .flex_wrap()
                            .children(self.downloads.iter().map(|other| {
                                let other_id = other.id;
                                Button::new(("download-task", other_id), other.title.clone())
                                    .tile()
                                    .variant(ButtonVariant::Outline)
                                    .size(ControlSize::Small)
                                    .surface_opacity(self.appearance.workspace_surface_opacity())
                                    .selected(other_id == id)
                                    .on_click(cx.listener(move |view, _, window, cx| {
                                        view.open_download(other_id, window, cx)
                                    }))
                            }))
                    }))
                    .children(failure)
                    .child(
                        row()
                            .gap(SPACE_S6)
                            .items_start()
                            .child(summary)
                            .child(queue),
                    ),
            )
    }
}
