#[macro_use]
extern crate bamboo_i18n;

pub mod persistence;

use bamboo_design::{
    design_system::{
        Button, ButtonState, ButtonVariant, ControlSize, IconName, StatusTone, loading_indicator,
        palette, progress, scaled_icon, state_feedback, status, tokens::*,
    },
    page_scaffold::PageScaffold,
};
use bamboo_minecraft::minecraft::{
    self, DownloadOptions, Job, LoaderSelection, Progress, Stage, Version, curseforge, migration,
    modrinth, settings::GameDownloadSource, world,
};
use bamboo_ui_model::{
    Route,
    catalog::{Loader, ResourceKind},
    model::{ItemId, Library},
};
use bamboo_ui_store::store;
use bamboo_ui_widgets::{
    Dispatch, SIDEBAR_CARD_HEIGHT, SIDEBAR_SWITCH_WIDTH, column, empty, muted, panel_on, row,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Div, Hsla, InteractiveElement as _, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, div,
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, path::PathBuf, sync::Arc, time::Instant};

pub enum DownloadState {
    Running {
        job: Job,
        paused: bool,
        cancelling: bool,
    },
    Failed(String),
}

pub struct Download {
    pub id: ItemId,
    pub title: String,
    pub kind: DownloadKind,
    pub progress: Progress,
    pub state: DownloadState,
    pub source: GameDownloadSource,
    pub pause_changed_at: Option<Instant>,
    pub ticket: persistence::Ticket,
    pub target: persistence::Target,
}

impl Download {
    pub fn in_progress(&self) -> bool {
        matches!(self.state, DownloadState::Running { .. })
    }

    pub fn start(&mut self, paused: bool) {
        self.state = self
            .kind
            .start(self.source, self.ticket.options(paused))
            .unwrap_or_else(|error| DownloadState::Failed(format!("{error:#}")));
        self.save_failure();
    }

    pub fn save_failure(&self) {
        if let DownloadState::Failed(error) = &self.state
            && let Err(error) = self.save(persistence::State::Failed(error.clone()))
        {
            log::warn!("Save failed download: {error:#}");
        }
    }

    pub fn finish(self) {
        if let Err(error) = self.ticket.finish() {
            log::warn!("Clear download record: {error:#}");
        } else {
            self.kind.release_imports();
        }
    }

    pub fn sidebar_summary(&self) -> (&str, String) {
        (&self.title, self.feedback())
    }

    pub fn sidebar_priority(&self) -> u8 {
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
pub enum DownloadKind {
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
    pub fn creates_instance(&self) -> bool {
        matches!(
            self,
            Self::Instance { .. }
                | Self::Migration(_)
                | Self::LocalPack(_)
                | Self::Pack(_)
                | Self::CurseForgePack(_)
        )
    }

    pub fn with_imports(&self, action: impl Fn(&world::WorldSource)) {
        match self {
            Self::LocalPack(request) => action(request.source()),
            Self::Migration(profile) => action(profile.source()),
            Self::LocalMods { request, .. } => request.files.iter().for_each(action),
            Self::World { request, .. } => action(&request.source),
            _ => {}
        }
    }

    pub fn release_imports(&self) {
        self.with_imports(world::WorldSource::release_after_download);
    }

    pub fn start(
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

    pub fn initial_progress(&self) -> Progress {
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

    pub fn is_pack(&self) -> bool {
        matches!(
            self,
            Self::Pack(_) | Self::CurseForgePack(_) | Self::LocalPack(_) | Self::PackUpdate { .. }
        )
    }

    pub fn is_java_extract(&self) -> bool {
        cfg!(target_os = "android") && matches!(self, Self::Java(_))
    }

    pub fn needs_existing_instance(&self) -> bool {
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
    pub fn fraction(&self) -> Option<f32> {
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

    pub fn stage(&self) -> &'static str {
        match &self.state {
            DownloadState::Running {
                cancelling: true, ..
            } => tr!("正在取消"),
            DownloadState::Running { paused: true, .. } => tr!("暂停队列"),
            DownloadState::Running { .. } => self.kind.stage_label(self.progress.stage),
            DownloadState::Failed(_) => tr!("安装失败"),
        }
    }

    pub fn tone(&self) -> StatusTone {
        match self.state {
            DownloadState::Failed(_) => StatusTone::Danger,
            DownloadState::Running { paused: true, .. }
            | DownloadState::Running {
                cancelling: true, ..
            } => StatusTone::Warning,
            DownloadState::Running { .. } => StatusTone::Active,
        }
    }

    pub fn percent(&self) -> String {
        self.fraction().map_or_else(
            || "—".to_owned(),
            |fraction| format!("{:.0}%", fraction * 100.),
        )
    }

    pub fn feedback(&self) -> String {
        if matches!(self.state, DownloadState::Failed(_)) {
            tr_format!("失败 - {}", self.kind.stage_label(self.progress.stage))
        } else {
            self.stage().into()
        }
    }
}

#[derive(Clone)]
pub enum Action {
    Open(ItemId),
    Back,
    Cancel(ItemId),
    Toggle(ItemId),
    Retry(ItemId),
    CopyError(String),
}

pub struct DownloadPage<'a> {
    pub downloads: &'a [Download],
    pub library: &'a Library,
    pub parent: Route,
    pub surface: Hsla,
    pub surface_opacity: f32,
    pub actions: Dispatch<Action>,
}

impl DownloadPage<'_> {
    pub fn download_card(&self, job: &Download, scale: f32, compact: bool, cx: &App) -> Div {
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

        let title = match &job.kind {
            DownloadKind::Instance { version, .. } | DownloadKind::LoaderChange { version, .. } => {
                &version.id
            }
            _ => &job.title,
        };
        let detail = match (&job.state, fraction) {
            (
                DownloadState::Running {
                    paused: false,
                    cancelling: false,
                    ..
                },
                Some(_),
            ) => job.percent(),
            _ => job.stage().to_owned(),
        };
        let content = row()
            .w_full()
            .gap(SPACE_S2 * scale)
            .child(state_feedback(
                job.pause_changed_at,
                div()
                    .flex_shrink_0()
                    .text_color(accent)
                    .child(scaled_icon(IconName::Download, scale)),
            ))
            .child(
                column()
                    .flex_1()
                    .gap(SPACE_S1 * scale / 2.)
                    .child(div().truncate().child(title.clone()))
                    .child(
                        TEXT_CAPTION
                            .apply_scaled(div().truncate().text_color(accent).child(detail), scale),
                    )
                    .when(compact, |labels| {
                        labels.pr(SIDEBAR_SWITCH_WIDTH - SPACE_S3 * scale)
                    }),
            )
            .when(!compact && extra > 0, |content| {
                content.child(TEXT_CAPTION.apply_scaled(muted(format!("+{extra}"), cx), scale))
            });

        div()
            .relative()
            .flex()
            .flex_col()
            .child(
                Button::with_content(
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
                .fill_height(SIDEBAR_CARD_HEIGHT / scale)
                .tile()
                .full_width()
                .variant(ButtonVariant::Outline)
                .on_click(self.actions.click(Action::Open(id))),
            )
            .when_some(fraction, |tile, fraction| {
                tile.child(
                    div()
                        .absolute()
                        .bottom(STROKE_DIVIDER)
                        .left(STROKE_DIVIDER)
                        .right(STROKE_DIVIDER)
                        .child(
                            progress(("tile-progress", id), tr!("活动下载文件进度"), fraction, cx)
                                .h(INSTALL_TILE_METER_HEIGHT * scale)
                                .border(gpui_kit::Pixels::ZERO),
                        ),
                )
            })
    }

    pub fn download_page(&self, id: ItemId, cx: &App) -> PageScaffold {
        let back = Button::back("back-from-download", self.parent.title())
            .on_click(self.actions.click(Action::Back));
        let Some(job) = self.downloads.iter().find(|job| job.id == id) else {
            let mut page = PageScaffold::new("no-downloads", tr!("下载"), DESKTOP_MAIN_PADDING);
            page.place_back(back);
            return page.body(empty(tr!("暂无活动下载。"), cx));
        };

        let colors = palette(cx);
        let (paused, cancelling, error) = match &job.state {
            DownloadState::Running {
                paused, cancelling, ..
            } => (*paused, *cancelling, None),
            DownloadState::Failed(error) => (false, false, Some(error.as_str())),
        };
        let actions = row()
            .gap(SPACE_S2)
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
                    .on_click(self.actions.click(Action::Cancel(id))),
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
                .on_click(self.actions.click(Action::Toggle(id)))
            }))
            .children(error.is_some().then(|| {
                Button::new("retry-download", tr!("重试"))
                    .tile()
                    .variant(ButtonVariant::Primary)
                    .size(ControlSize::Small)
                    .on_click(self.actions.click(Action::Retry(id)))
            }));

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

            panel_on(self.surface, cx)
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
                                .on_click(self.actions.click(Action::CopyError(details))),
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
        let summary = panel_on(self.surface, cx)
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
        let selection_fill =
            bamboo_design::design_system::panel_selection_fill(self.surface, colors);
        let queue = panel_on(self.surface, cx)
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
        page.place_back(back);

        page.frame_width(INSTALL_DESKTOP_MAX_WIDTH)
            .actions(actions)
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
                                    .surface_opacity(self.surface_opacity)
                                    .selected(other_id == id)
                                    .on_click(self.actions.click(Action::Open(other_id)))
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
