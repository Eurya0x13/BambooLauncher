#[cfg(not(target_os = "android"))]
pub(super) mod behavior;
pub(super) mod history;

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
    sync::mpsc::TryRecvError,
    time::{Duration, Instant},
};

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    ClipboardItem, Context, Div, ElementId, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, StatefulInteractiveElement as _, Styled as _, Window, div,
};

use crate::{
    design_system::{
        Button, ButtonState, ButtonVariant, IconName, StatusTone, icon, loading_indicator,
        loading_spinner, palette, play_icon, progress, scaled_icon, state_feedback, status,
        tokens::*,
    },
    minecraft::{
        self, Progress, Stage,
        launch::{self, Event, LaunchControl, Phase, Request},
    },
};

use super::{
    app_shell::{AppShell, Route, SIDEBAR_SWITCH_WIDTH},
    model::{AccountKind, Instance, ItemId},
    page_scaffold::PageScaffold,
    store,
    widgets::{column, configuration_row, empty, instance_mark, instance_meta, muted, row},
};

const PHASES: [Phase; 6] = [
    Phase::Java,
    Phase::Files,
    Phase::Assets,
    Phase::Graphics,
    Phase::Language,
    Phase::Start,
];

fn phase_name(phase: Phase) -> &'static str {
    match phase {
        Phase::Java => tr!("JVM 检查"),
        Phase::Files => tr!("游戏文件完整性"),
        Phase::Assets => tr!("游戏资源完整性"),
        Phase::Graphics => tr!("图形兼容性"),
        Phase::Language => tr!("同步游戏语言"),
        Phase::Start => tr!("启动游戏进程"),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LaunchState {
    Preparing,
    Cancelling,
    Running,
    Exited,
    Stopped,
    Cancelled,
    Failed,
}

impl LaunchState {
    fn is_active(self) -> bool {
        matches!(self, Self::Preparing | Self::Cancelling | Self::Running)
    }

    fn label(self) -> &'static str {
        match self {
            Self::Preparing => tr!("正在准备游戏"),
            Self::Cancelling => tr!("正在取消启动"),
            Self::Running => tr!("游戏运行中"),
            Self::Exited => tr!("Minecraft 已正常退出"),
            Self::Stopped => tr!("已结束游戏"),
            Self::Cancelled => tr!("已取消启动"),
            Self::Failed => tr!("启动失败"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RepairStage {
    Download,
    Verify,
    Done,
}

struct Repair {
    file: String,
    bytes: u64,
    total: Option<u64>,
    stage: RepairStage,
    completed: usize,
}

struct LoaderRepair {
    version: String,
    processor: Option<String>,
    finished: bool,
}

struct FileCheck {
    count: usize,
    total: Option<usize>,
    file: Option<String>,
}

impl FileCheck {
    fn label(&self) -> String {
        match self.total {
            Some(total) => tr_format!("已检查 {} / {} 个文件", self.count, total),
            None => tr_format!("已检查 {} 个文件", self.count),
        }
    }
}

enum CheckResult {
    Passed(String),
    Skipped(String),
}

impl CheckResult {
    fn detail(&self) -> &str {
        match self {
            Self::Passed(detail) | Self::Skipped(detail) => detail,
        }
    }
}

#[derive(Clone, Default)]
pub(super) struct Overrides {
    pub server: Option<minecraft::multiplayer::ServerAddress>,
    pub exclusions: Option<launch::safe::Exclusions>,
    pub account: Option<uuid::Uuid>,
}

struct LaunchSession {
    record_id: uuid::Uuid,
    origin: Route,
    overrides: Overrides,
    directory: PathBuf,
    game_dir: PathBuf,
    java: String,
    java_progress: Option<Progress>,
    integrity: bool,
    state: LaunchState,
    process_spawned: bool,
    command: Option<&'static str>,
    #[cfg(not(target_os = "android"))]
    process: Option<LaunchControl>,
    control: Option<LaunchControl>,
    phase: Option<Phase>,
    completed: [Option<CheckResult>; PHASES.len()],
    completed_at: [Option<Instant>; PHASES.len()],
    checked: Option<FileCheck>,
    repair: [Option<Repair>; PHASES.len()],
    loader_repair: Option<LoaderRepair>,
    expanded: [bool; PHASES.len()],
    warnings: Vec<String>,
    graphics: Vec<String>,
    graphics_runtime: Vec<String>,
    error: Option<String>,
}

impl LaunchSession {
    fn progress_counts(&self) -> (usize, usize) {
        let mut completed = self.completed.iter().flatten().count();
        let mut total = PHASES.len();

        if let Some(repair) = &self.loader_repair {
            total += 1;
            completed += usize::from(repair.finished);
        }

        for repair in self.repair.iter().flatten() {
            total += 2;
            completed += match repair.stage {
                RepairStage::Download => 0,
                RepairStage::Verify => 1,
                RepairStage::Done => 2,
            };
        }

        (completed, total)
    }

    fn fail(&mut self, error: String) {
        self.state = LaunchState::Failed;
        self.control = None;
        self.error = Some(error);
    }

    fn label(&self) -> &'static str {
        if self.state.is_active()
            && let Some(label) = self.command
        {
            return label;
        }

        if self.state != LaunchState::Preparing {
            return self.state.label();
        }

        match self
            .phase
            .and_then(|phase| self.repair[phase as usize].as_ref())
            .map(|repair| repair.stage)
        {
            Some(RepairStage::Download) => tr!("正在下载异常文件"),
            Some(RepairStage::Verify) => tr!("正在复检新文件"),
            _ => match self.phase {
                Some(Phase::Java) => self
                    .java_progress
                    .as_ref()
                    .map_or(tr!("正在检查 JVM"), |progress| progress.stage.label()),
                Some(Phase::Files)
                    if self
                        .loader_repair
                        .as_ref()
                        .is_some_and(|repair| !repair.finished) =>
                {
                    tr!("正在修复加载器")
                }
                Some(Phase::Files) => tr!("正在检查游戏文件"),
                Some(Phase::Assets) => tr!("正在检查游戏资源"),
                Some(Phase::Graphics) => tr!("正在检查图形配置"),
                Some(Phase::Language) => tr!("正在同步游戏语言"),
                Some(Phase::Start) if self.process_spawned => tr!("正在等待游戏就绪"),
                Some(Phase::Start) => tr!("正在启动"),
                None => self.state.label(),
            },
        }
    }
}

#[derive(Default)]
pub(super) struct GameLaunch {
    sessions: HashMap<ItemId, LaunchSession>,
    #[cfg(not(target_os = "android"))]
    restore: Option<behavior::Action>,
}

impl GameLaunch {
    pub(super) fn preparing_ids(&self) -> impl Iterator<Item = ItemId> + '_ {
        self.sessions.iter().filter_map(|(&id, session)| {
            matches!(
                session.state,
                LaunchState::Preparing | LaunchState::Cancelling
            )
            .then_some(id)
        })
    }

    #[cfg(any(windows, target_os = "linux", target_os = "android"))]
    pub(super) fn is_active(&self) -> bool {
        self.sessions
            .values()
            .any(|session| session.state.is_active())
    }

    pub(super) fn uses(&self, id: ItemId, directory: Option<&Path>) -> bool {
        self.sessions.iter().any(|(key, session)| {
            session.state.is_active()
                && (*key == id || directory == Some(session.directory.as_path()))
        })
    }

    pub(super) fn status(&self, id: ItemId) -> Option<(&'static str, StatusTone)> {
        let session = self.sessions.get(&id)?;
        match session.state {
            LaunchState::Failed => Some((session.label(), StatusTone::Danger)),
            state if state.is_active() => Some((session.label(), StatusTone::Active)),
            _ => None,
        }
    }
}

impl AppShell {
    pub(super) fn launch_tile(&self, scale: f32, cx: &Context<Self>) -> Option<Button> {
        self.launch_card(self.game_launch.preparing_ids().min()?, scale, false, cx)
    }

    pub(super) fn launch_card(
        &self,
        id: ItemId,
        scale: f32,
        compact: bool,
        cx: &Context<Self>,
    ) -> Option<Button> {
        let session = self.game_launch.sessions.get(&id)?;
        let instance = self.library.instance(id)?;
        let colors = palette(cx);
        let content = row()
            .gap(SPACE_S2 * scale)
            .w_full()
            .py(SPACE_S1 * scale)
            .children((!compact).then(|| {
                div()
                    .size(BUTTON_SMALL * scale)
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(colors.surface_selected)
                    .text_color(colors.accent)
                    .child(scaled_icon(IconName::Play, scale))
            }))
            .child(
                column()
                    .min_w_0()
                    .gap_0()
                    .when(compact, |labels| labels.pr(SIDEBAR_SWITCH_WIDTH))
                    .child(
                        TEXT_LABEL.apply_scaled(
                            div()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .child(instance.name.clone()),
                            scale,
                        ),
                    )
                    .child(
                        TEXT_CAPTION.apply_scaled(
                            status(session.label(), StatusTone::Active, cx)
                                .text_ellipsis()
                                .whitespace_nowrap(),
                            scale,
                        ),
                    ),
            );

        Some(
            Button::with_content(
                ("launch-task", id),
                tr_format!("查看启动进度 - {}", instance.name),
                content,
            )
            .layout_scale(scale)
            .tile()
            .full_width()
            .variant(ButtonVariant::Outline)
            .surface_opacity(self.appearance.workspace_surface_opacity())
            .selected(self.route == Route::Launch(id))
            .on_click(
                cx.listener(move |view, _, window, cx| {
                    view.navigate(Route::Launch(id), window, cx)
                }),
            ),
        )
    }

    pub(super) fn launch_error_button(&self, id: ItemId, cx: &Context<Self>) -> Option<Button> {
        self.game_launch.sessions.get(&id)?.error.as_ref()?;

        Some(
            Button::new("view-launch-error", tr!("显示详情"))
                .footer_action()
                .variant(ButtonVariant::Outline)
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.navigate(Route::Launch(id), window, cx)
                })),
        )
    }

    pub(super) fn launch_button(
        &self,
        button: &'static str,
        id: ItemId,
        cx: &Context<Self>,
    ) -> Button {
        let session = self.game_launch.sessions.get(&id);
        let blocked = self.launch_blocked(id)
            || self
                .library
                .instance(id)
                .and_then(Instance::content_directory)
                .is_none();

        Button::labeled_glyph(
            button,
            match session.map(|session| session.state) {
                Some(LaunchState::Running) => tr!("游戏运行中"),
                Some(LaunchState::Preparing | LaunchState::Cancelling) => tr!("正在启动"),
                _ => tr!("启动游戏"),
            },
            play_icon(),
            ICON_LAUNCH,
        )
        .footer_action()
        .variant(ButtonVariant::Primary)
        .state(ButtonState::disabled_if(blocked))
        .on_click(cx.listener(move |view, _, window, cx| view.launch_game(id, window, cx)))
    }

    pub(super) fn launch_blocked(&self, id: ItemId) -> bool {
        #[cfg(target_os = "android")]
        if self.game_launch.is_active() {
            return true;
        }

        self.instance_busy(id)
    }

    fn launch_game(&mut self, id: ItemId, window: &mut Window, cx: &mut Context<Self>) {
        let origin = match self.route {
            Route::Home | Route::Detail(_) | Route::Multiplayer => self.route,
            _ => Route::Detail(id),
        };
        self.launch_from(id, origin, None, window, cx);
    }

    pub(super) fn launch_from(
        &mut self,
        id: ItemId,
        origin: Route,
        server: Option<minecraft::multiplayer::ServerAddress>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.launch_configured(
            id,
            origin,
            Overrides {
                server,
                ..Default::default()
            },
            window,
            cx,
        );
    }

    pub(super) fn launch_configured(
        &mut self,
        id: ItemId,
        origin: Route,
        overrides: Overrides,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.launch_blocked(id) {
            return;
        }

        let Some(instance) = self.library.instance(id) else {
            return;
        };

        if instance
            .directory
            .as_deref()
            .is_some_and(store::pack_update_pending)
        {
            self.notify_warning(tr!("请重启启动器以恢复尚未完成的整合包更新。"), cx);
            return;
        }

        let Some(content) = instance.content_directory().map(Path::to_owned) else {
            return;
        };

        let requested = match overrides.account {
            Some(uuid) => self
                .library
                .accounts
                .iter()
                .find(|account| account.uuid == uuid),
            None => self.library.selected_account(),
        };

        let Some(account) = requested else {
            self.navigate(Route::Accounts, window, cx);
            self.notify_warning(tr!("请先选用账户，再启动游戏。"), cx);
            return;
        };

        let global = &self.game_settings.saved;
        let game = instance.options.resolve(&global.game);
        let instance_dir = instance.directory.clone().expect("installed instance");
        let isolated = match overrides
            .exclusions
            .map(|skip| launch::safe::Session::new(&instance_dir, skip))
            .transpose()
        {
            Ok(session) => session.map(Arc::new),
            Err(error) => {
                self.notify_error(error.to_string(), cx);
                return;
            }
        };
        let source = isolated.as_ref().map_or(content.as_path(), |s| s.root());
        let capture = Arc::new(history::Capture::new(&instance_dir, source));
        let mut session = LaunchSession {
            record_id: capture.id,
            origin,
            overrides: overrides.clone(),
            directory: content.clone(),
            game_dir: source.join("game"),
            java: self
                .game_settings
                .java_label(&game.java, instance.required_java()),
            java_progress: None,
            integrity: global.check_integrity,
            state: LaunchState::Preparing,
            process_spawned: false,
            command: None,
            #[cfg(not(target_os = "android"))]
            process: None,
            control: None,
            phase: None,
            completed: Default::default(),
            completed_at: Default::default(),
            checked: None,
            repair: Default::default(),
            loader_repair: None,
            expanded: Default::default(),
            warnings: Vec::new(),
            graphics: Vec::new(),
            graphics_runtime: Vec::new(),
            error: None,
        };
        let task = (|| -> anyhow::Result<_> {
            launch::start_with_commands(
                Request {
                    root: minecraft::data_dir()?,
                    instance: instance_dir,
                    content,
                    version: instance.version.clone(),
                    launch_version: instance
                        .launch_version
                        .clone()
                        .unwrap_or_else(|| instance.version.clone()),
                    loader: instance.loader,
                    loader_build: instance.build.clone(),
                    game,
                    #[cfg(not(target_os = "android"))]
                    window_mode: global.window_mode,
                    check_integrity: global.check_integrity,
                    download_source: global.download_source,
                    language: global.sync_game_language.then(crate::i18n::Locale::current),
                    player: account.name.clone(),
                    uuid: account.uuid,
                    login: match account.kind {
                        AccountKind::Microsoft => launch::Login::Microsoft,
                        AccountKind::Offline => launch::Login::Offline,
                        AccountKind::External => launch::Login::External,
                    },
                    server: overrides.server,
                },
                isolated.clone(),
                #[cfg(not(target_os = "android"))]
                global.commands.clone(),
            )
        })();
        let events = match task {
            Ok((control, events)) => {
                #[cfg(not(target_os = "android"))]
                {
                    session.process = Some(control.clone());
                }
                session.control = Some(control);
                Some(events)
            }
            Err(error) => {
                session.fail(format!("{error:#}"));
                None
            }
        };
        let report = capture.report(&session);

        self.game_launch.sessions.insert(id, session);
        self.navigate(Route::Launch(id), window, cx);
        cx.notify();
        cx.spawn_in(window, async move |view, cx| {
            if let Some(error) = capture.persist(report, cx.background_executor()).await {
                let _ = view.update_in(cx, |view, _, cx| {
                    view.notify_error(error, cx);
                });
            }

            let Some(events) = events else {
                let _ = view.update_in(cx, |view, _, cx| view.refresh_logs_if_visible(id, cx));
                return;
            };

            let mut game_spawned = false;

            loop {
                let event = match events.try_recv() {
                    Ok(event) => event,
                    Err(TryRecvError::Empty) => {
                        if view
                            .update_in(cx, |view, _, cx| {
                                #[cfg(not(target_os = "android"))]
                                view.refresh_live_log(id, cx);

                                if let Some(session) = view.game_launch.sessions.get_mut(&id)
                                    && let Some(control) = session.control.as_ref()
                                {
                                    if session.phase == Some(Phase::Java)
                                        && let Some(progress) = control.java_progress()
                                        && session.java_progress.as_ref() != Some(&progress)
                                    {
                                        session.java_progress = Some(progress);
                                        cx.notify();
                                    }

                                    if let Some(repair) = session.loader_repair.as_mut()
                                        && !repair.finished
                                        && let Some(processor) = control.loader_processor()
                                        && repair.processor.as_ref() != Some(&processor)
                                    {
                                        repair.processor = Some(processor);
                                        cx.notify();
                                    }
                                }
                            })
                            .is_err()
                        {
                            break;
                        }

                        cx.background_executor()
                            .timer(Duration::from_millis(100))
                            .await;
                        continue;
                    }
                    Err(TryRecvError::Disconnected) => {
                        Event::Finished(Err(anyhow::anyhow!(tr!("游戏启动任务异常结束"))))
                    }
                };
                let finished = matches!(event, Event::Finished(_) | Event::Cancelled);
                let started = matches!(event, Event::Started);

                if started {
                    capture.clock.started();
                }

                if finished || matches!(event, Event::AfterCommand) {
                    capture.clock.stopped();
                }

                game_spawned |= started || matches!(event, Event::ProcessSpawned);
                let checkpoint = finished
                    || started
                    || matches!(
                        event,
                        Event::PhaseFinished(_, _)
                            | Event::PhaseSkipped(_, _)
                            | Event::GraphicsRuntime(_)
                    );

                let log_error = if finished || started {
                    capture
                        .copy_logs(
                            game_spawned,
                            matches!(event, Event::Finished(Err(_))),
                            cx.background_executor(),
                        )
                        .await
                } else {
                    None
                };

                let kept = if finished && let Some(session) = isolated.as_ref() {
                    let session = session.clone();

                    cx.background_executor()
                        .spawn(async move {
                            session
                                .has_player_data()
                                .then(|| session.root().join("game"))
                        })
                        .await
                } else {
                    None
                };

                let Ok(report) = view.update_in(cx, |view, window, cx| {
                    if let Some(dir) = kept {
                        let message =
                            tr_format!("安全启动创建了存档或截图，已保留在 {}", dir.display());

                        if let Some(session) = view.game_launch.sessions.get_mut(&id) {
                            session.warnings.push(message.clone());
                        }

                        view.notify_message(message, cx);
                    }

                    view.apply_launch_event(id, event, window, cx);

                    #[cfg(not(target_os = "android"))]
                    if finished {
                        view.restore_after_game(window, cx);
                    }

                    if let Some(error) = log_error {
                        view.notify_error(error, cx);
                    }

                    cx.notify();

                    checkpoint
                        .then(|| view.game_launch.sessions.get(&id))
                        .flatten()
                        .map(|session| capture.report(session))
                }) else {
                    break;
                };

                if let Some(report) = report {
                    let error = capture.persist(report, cx.background_executor()).await;
                    let _ = view.update_in(cx, |view, _window, cx| {
                        if let Some(error) = error {
                            view.notify_error(error, cx);
                        } else if started {
                            #[cfg(not(target_os = "android"))]
                            view.game_ready_window(id, capture.id, _window, cx);
                        }

                        view.refresh_logs_if_visible(id, cx);
                    });
                }

                if finished {
                    break;
                }
            }

            if let Some(session) = isolated {
                cx.background_executor()
                    .spawn(async move { drop(session) })
                    .detach();
            }
        })
        .detach();
    }

    fn apply_launch_event(
        &mut self,
        id: ItemId,
        event: Event,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.game_launch.sessions.get_mut(&id) else {
            return;
        };

        match event {
            Event::PhaseStarted(phase) => {
                session.phase = Some(phase);
                session.checked = None;

                if phase == Phase::Start {
                    session.control = None;
                }
            }
            Event::PhaseFinished(phase, detail) => {
                if phase == Phase::Files
                    && let Some(version) =
                        self.library.instance(id).map(|item| item.version.clone())
                    && !self.library.local_game_versions.contains(&version)
                    && minecraft::data_dir()
                        .is_ok_and(|root| launch::has_local_game_version(&root, &version))
                {
                    self.library.local_game_versions.insert(version);
                }

                let detail = if matches!(phase, Phase::Files | Phase::Assets) {
                    session.checked.as_ref().map_or(detail, FileCheck::label)
                } else {
                    detail
                };

                session.completed_at[phase as usize].get_or_insert_with(Instant::now);
                session.completed[phase as usize] = Some(CheckResult::Passed(detail));
            }
            Event::PhaseSkipped(phase, detail) => {
                session.completed[phase as usize] = Some(CheckResult::Skipped(detail));
            }
            Event::GraphicsDiagnostics(details) => session.graphics = details,
            Event::GraphicsRuntime(details) => session.graphics_runtime = details,
            Event::FilesChecked { count, total, file } => {
                session.checked = Some(FileCheck { count, total, file })
            }
            Event::RepairStarted { file, total } => {
                if let Some(phase) = session.phase {
                    let entry = &mut session.repair[phase as usize];
                    *entry = Some(Repair {
                        file,
                        total,
                        bytes: 0,
                        stage: RepairStage::Download,
                        completed: entry.as_ref().map_or(0, |repair| repair.completed),
                    });
                }
            }
            Event::RepairBytes(bytes) => {
                if let Some(repair) = session
                    .phase
                    .and_then(|phase| session.repair[phase as usize].as_mut())
                {
                    repair.bytes = bytes;
                    repair.stage = RepairStage::Download;
                }
            }
            Event::RepairVerifying => {
                if let Some(repair) = session
                    .phase
                    .and_then(|phase| session.repair[phase as usize].as_mut())
                {
                    repair.bytes = repair.total.unwrap_or(repair.bytes);
                    repair.stage = RepairStage::Verify;
                }
            }
            Event::RepairFinished => {
                if let Some(repair) = session
                    .phase
                    .and_then(|phase| session.repair[phase as usize].as_mut())
                {
                    repair.stage = RepairStage::Done;
                    repair.completed += 1;
                }
            }
            Event::LoaderRepairStarted(version) => {
                session.loader_repair = Some(LoaderRepair {
                    version,
                    processor: None,
                    finished: false,
                });
            }
            Event::LoaderRepairFinished => {
                if let Some(repair) = session.loader_repair.as_mut() {
                    repair.finished = true;
                }
            }
            Event::BeforeCommand => session.command = Some(tr!("正在执行启动前命令")),
            Event::AfterCommand => session.command = Some(tr!("正在执行退出后命令")),
            Event::ProcessSpawned => {
                session.command = None;
                session.process_spawned = true;
            }
            Event::Started => {
                session.state = LaunchState::Running;
                session.completed[Phase::Start as usize] =
                    Some(CheckResult::Passed(tr!("Minecraft 已启动").into()));
                let origin = session.origin;
                self.mark_played(id);

                if self.route == Route::Launch(id) {
                    self.navigate_back(origin, window, cx);
                }

                self.notify_success(tr!("Minecraft 已启动"), cx);
            }
            Event::Warning(message) => {
                session.warnings.push(message.clone());

                if self.route != Route::Launch(id) {
                    self.notify_warning(message, cx);
                }
            }
            Event::Cancelled => {
                session.state = LaunchState::Cancelled;
                session.control = None;
            }
            Event::Finished(result) => {
                let started = session.state == LaunchState::Running;
                let successful = result.is_ok();
                let isolated = session.overrides.exclusions.is_some();

                session.control = None;
                #[cfg(not(target_os = "android"))]
                let stopped = session
                    .process
                    .take()
                    .and_then(|p| p.stop_sent())
                    .map(|stop| match stop {
                        launch::process::Stop::Request => tr!("游戏进程已按请求退出"),
                        launch::process::Stop::Force => tr!("游戏进程已强制结束"),
                    });
                #[cfg(target_os = "android")]
                let stopped: Option<&'static str> = None;

                if let Some(message) = stopped {
                    session.state = LaunchState::Stopped;
                    session.warnings.push(message.into());
                    self.notify_message(message, cx);
                } else if let Err(error) = result {
                    session.fail(format!("{error:#}"));

                    if self.route != Route::Launch(id) {
                        self.notify_error(tr_format!("启动游戏失败 - {}", error.root_cause()), cx);
                    }
                } else {
                    session.state = LaunchState::Exited;

                    if cfg!(target_os = "android") && started && self.route != Route::Launch(id) {
                        self.notify_success(tr!("Minecraft 已正常退出"), cx);
                    }
                }

                if started && successful && stopped.is_none() && !isolated {
                    self.backup_after_exit(id, cx);
                } else {
                    self.refresh_launch_health(id, cx);
                }

                if started {
                    store::reload_instance_contents(&mut self.library, id);
                    self.sync_shared_content(id, window, cx);

                    if self.route == Route::Detail(id) {
                        self.sync_content_worlds(id, window, cx);
                        self.prune_mod_selection(cx);
                    }
                }

                #[cfg(target_os = "android")]
                if self.route == Route::Settings
                    && self.settings_tab == super::settings::SettingsTab::Java
                {
                    self.refresh_java(window, cx);
                }
            }
        }
    }

    pub(super) fn leave_launch(&mut self, id: ItemId, window: &mut Window, cx: &mut Context<Self>) {
        let origin = self
            .game_launch
            .sessions
            .get(&id)
            .map_or(Route::Instances, |session| session.origin);
        self.navigate_back(origin, window, cx);
    }

    pub(super) fn launch_page(
        &self,
        id: ItemId,
        compact_header: bool,
        cx: &Context<Self>,
    ) -> PageScaffold {
        let mut page =
            PageScaffold::new(("game-launch", id), tr!("游戏启动"), DESKTOP_MAIN_PADDING);

        let Some((session, instance)) = self
            .game_launch
            .sessions
            .get(&id)
            .zip(self.library.instance(id))
        else {
            let back = Button::back("launch-back-to-instances", tr!("返回实例")).on_click(
                cx.listener(|view, _, window, cx| view.navigate_back(Route::Instances, window, cx)),
            );
            let back = page.place_back(back, compact_header);
            return page
                .body(empty(tr!("暂无启动任务。"), cx))
                .actions(div().children(back));
        };

        let back = Button::back(
            "launch-back",
            match session.origin {
                Route::Home => tr!("返回首页"),
                Route::Multiplayer => tr!("返回联机"),
                _ => tr!("返回实例"),
            },
        )
        .on_click(cx.listener(move |view, _, window, cx| {
            let origin = view
                .game_launch
                .sessions
                .get(&id)
                .map_or(Route::Instances, |session| session.origin);
            view.navigate_back(origin, window, cx);
        }));
        let can_retry = matches!(session.state, LaunchState::Cancelled | LaunchState::Failed);
        let actions = row()
            .justify_end()
            .gap(SPACE_S2)
            .children(session.control.is_some().then(|| {
                Button::new("cancel-launch", tr!("取消任务"))
                    .tile()
                    .variant(ButtonVariant::Danger)
                    .state(ButtonState::disabled_if(
                        session.state == LaunchState::Cancelling,
                    ))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        if let Some(session) = view.game_launch.sessions.get_mut(&id)
                            && session.control.as_ref().is_some_and(LaunchControl::cancel)
                        {
                            session.state = LaunchState::Cancelling;
                            cx.notify();
                        }
                    }))
            }))
            .children(can_retry.then(|| {
                let overrides = session.overrides.clone();
                let origin = session.origin;

                Button::new("retry-launch", tr!("重试"))
                    .tile()
                    .variant(ButtonVariant::Primary)
                    .state(ButtonState::disabled_if(self.launch_blocked(id)))
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.launch_configured(id, origin, overrides.clone(), window, cx)
                    }))
            }));
        let config = self
            .workspace_panel(cx)
            .flex_1()
            .min_w_0()
            .child(TEXT_H3.apply(div().child(tr!("本次配置"))))
            .child(configuration_row(
                tr!("所需 Java"),
                super::widgets::required_java_label(instance.required_java()),
                cx,
            ))
            .child(configuration_row(
                tr!("JVM 选择"),
                div()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .child(session.java.clone()),
                cx,
            ))
            .child(configuration_row(
                tr!("游戏文件完整性"),
                if session.integrity {
                    tr!("已开启")
                } else {
                    tr!("仅检查文件存在和大小")
                },
                cx,
            ))
            .child(configuration_row(
                tr!("渲染器"),
                session.completed[Phase::Graphics as usize]
                    .as_ref()
                    .map_or(tr!("等待检查"), CheckResult::detail)
                    .to_owned(),
                cx,
            ));
        let checks = self.launch_steps(id, session, cx);
        let (completed, total) = session.progress_counts();
        let overall = self
            .workspace_panel(cx)
            .child(
                row()
                    .justify_between()
                    .child(TEXT_H3.apply(div().child(tr!("启动总进度"))))
                    .child(TEXT_LABEL.apply(muted(
                        tr_format!(
                            "已完成 {completed} / {total} 项",
                            completed = completed,
                            total = total
                        ),
                        cx,
                    ))),
            )
            .child(progress(
                "launch-total-progress",
                tr!("启动总进度"),
                completed as f32 / total as f32,
                cx,
            ));
        let task_status = self
            .game_launch
            .status(id)
            .unwrap_or((session.label(), StatusTone::Neutral));
        let feedback = column()
            .gap(SPACE_S2)
            .children(
                session
                    .error
                    .as_ref()
                    .map(|error| self.launch_failure(id, instance, error, cx)),
            )
            .children(
                session
                    .warnings
                    .iter()
                    .map(|message| status(message.clone(), StatusTone::Warning, cx)),
            );
        let mut metadata = instance_meta(instance, cx);

        if let Some(back) = page.place_back(back, compact_header) {
            page = page.leading(
                row()
                    .justify_between()
                    .child(back)
                    .child(TEXT_LABEL.apply(status(task_status.0, task_status.1, cx))),
            );
        } else {
            metadata = metadata
                .flex_wrap()
                .child(status(task_status.0, task_status.1, cx));
        }

        let page = page
            .identity(
                instance_mark(instance, true, SPACE_S12, cx),
                column()
                    .gap_0()
                    .child(TEXT_LABEL.apply(div().child(instance.name.clone())))
                    .child(metadata),
            )
            .body(
                column()
                    .gap(SPACE_S4)
                    .child(overall)
                    .child(
                        row()
                            .items_start()
                            .gap(SPACE_S4)
                            .child(checks)
                            .child(config),
                    )
                    .child(feedback),
            );

        if session.control.is_some() || can_retry {
            page.footer(actions)
        } else {
            page
        }
    }

    fn launch_failure(
        &self,
        id: ItemId,
        instance: &Instance,
        error: &str,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let manage_account = self
            .library
            .selected_account()
            .is_none_or(|account| account.kind != AccountKind::Offline);
        let log = instance.directory.as_deref().map(launch::log_path);

        self.workspace_panel(cx)
            .id(("launch-error", id))
            .role(Role::Alert)
            .child(TEXT_H3.apply(status(tr!("游戏启动失败"), StatusTone::Danger, cx)))
            .child(div().child(error.to_owned()))
            .child(
                row()
                    .flex_wrap()
                    .children(self.game_launch.sessions.get(&id).map(|session| {
                        let record = session.record_id;
                        let origin = match session.origin {
                            Route::Detail(_) => self.detail.origin,
                            origin => origin,
                        };

                        Button::new("launch-diagnosis", tr!("查看故障分析"))
                            .tile()
                            .variant(ButtonVariant::Outline)
                            .on_click(cx.listener(move |view, _, window, cx| {
                                view.show_detail(
                                    id,
                                    origin,
                                    super::instances::DetailTab::Logs,
                                    window,
                                    cx,
                                );
                                view.detail.logs.select_record(record);
                            }))
                    }))
                    .children(manage_account.then(|| {
                        Button::new("launch-manage-account", tr!("账户管理"))
                            .tile()
                            .variant(ButtonVariant::Outline)
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.navigate(Route::Accounts, window, cx)
                            }))
                    }))
                    .children(log.map(|path| {
                        Button::new("launch-copy-log", tr!("复制日志路径"))
                            .tile()
                            .variant(ButtonVariant::Outline)
                            .on_click(cx.listener(move |view, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(
                                    path.display().to_string(),
                                ));
                                view.notify_success(tr!("已复制启动日志路径"), cx);
                            }))
                    })),
            )
    }

    fn launch_steps(
        &self,
        id: ItemId,
        session: &LaunchSession,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let mut list = column().gap_0();
        let selection_fill = crate::design_system::panel_selection_fill(
            self.appearance.workspace_surface(cx),
            palette(cx),
        );

        for phase in PHASES {
            let name = phase_name(phase);
            let current = session.phase == Some(phase);
            let repair = session.repair[phase as usize].as_ref();
            let outcome = session.completed[phase as usize].as_ref();
            let checking =
                (current && outcome.is_none() && matches!(phase, Phase::Files | Phase::Assets))
                    .then_some(session.checked.as_ref())
                    .flatten();
            let java_progress =
                (phase == Phase::Java && current && session.state == LaunchState::Preparing)
                    .then(|| session.java_progress.as_ref())
                    .flatten();

            let detail = if let Some(checking) = checking {
                checking.file.as_ref().map_or_else(
                    || checking.label(),
                    |file| format!("{} - {file}", checking.label()),
                )
            } else if let Some(progress) =
                java_progress.filter(|progress| progress.stage == Stage::JavaFiles)
            {
                let size = (progress.total_bytes > 0).then_some(progress.total_bytes);
                format!(
                    "{} - {}",
                    progress.file.as_deref().unwrap_or(progress.stage.label()),
                    byte_progress(progress.bytes, size)
                )
            } else {
                outcome.map_or("", CheckResult::detail).to_owned()
            };

            let (label, tone) = if matches!(outcome, Some(CheckResult::Skipped(_))) {
                (tr!("已跳过"), StatusTone::Neutral)
            } else if current
                && session.state == LaunchState::Preparing
                && repair.is_some_and(|repair| repair.stage != RepairStage::Done)
            {
                (tr!("发现异常"), StatusTone::Warning)
            } else {
                step_status(session, current, outcome.is_some())
            };

            if let Some(outcome) = outcome {
                let expanded = session.expanded[phase as usize];
                let summary = match (phase, outcome) {
                    (Phase::Files, CheckResult::Passed(detail)) => {
                        tr_format!("客户端与依赖已核对 - {}", detail)
                    }
                    (Phase::Assets, CheckResult::Passed(detail)) => {
                        tr_format!("资源索引与对象已核对 - {}", detail)
                    }
                    _ => detail,
                };
                list = list.child(
                    div()
                        .border_t(STROKE_DIVIDER)
                        .border_color(palette(cx).border)
                        .child(
                            Button::with_content(
                                ("launch-step-detail", phase as usize),
                                if expanded {
                                    tr_format!("收起{}详情", name)
                                } else {
                                    tr_format!("展开{}详情", name)
                                },
                                launch_step_body(
                                    name,
                                    label,
                                    tone,
                                    summary,
                                    Some(expanded),
                                    session.completed_at[phase as usize],
                                    cx,
                                ),
                            )
                            .tile()
                            .full_width()
                            .variant(ButtonVariant::Ghost)
                            .on_click(cx.listener(
                                move |view, _, _, cx| {
                                    if let Some(session) = view.game_launch.sessions.get_mut(&id) {
                                        session.expanded[phase as usize] =
                                            !session.expanded[phase as usize];
                                        cx.notify();
                                    }
                                },
                            )),
                        )
                        .children(
                            expanded
                                .then(|| self.launch_step_details(id, phase, session, outcome, cx)),
                        ),
                );
            } else {
                list = list.child(launch_step(
                    ("launch-step", phase as usize),
                    name,
                    label,
                    tone,
                    detail,
                    selection_fill,
                    cx,
                ));
            }

            if phase == Phase::Files
                && let Some(repair) = session.loader_repair.as_ref()
            {
                let (label, tone) = step_status(session, !repair.finished, repair.finished);
                let detail = repair
                    .processor
                    .as_ref()
                    .filter(|_| !repair.finished)
                    .map_or_else(
                        || repair.version.clone(),
                        |processor| format!("{} - {processor}", repair.version),
                    );
                list = list.child(launch_step(
                    "launch-loader-repair",
                    tr!("修复模组加载器"),
                    label,
                    tone,
                    detail,
                    selection_fill,
                    cx,
                ));
            }

            if let Some(runtime) = java_progress
                .filter(|progress| progress.stage == Stage::JavaFiles && progress.total_bytes > 0)
            {
                list = list.child(div().pb(SPACE_S2).child(progress(
                    "launch-java-progress",
                    runtime.stage.label(),
                    (runtime.bytes as f32 / runtime.total_bytes as f32).clamp(0., 1.),
                    cx,
                )));
            }

            if let Some(checking) = checking
                && let Some(total) = checking.total.filter(|total| *total > 0)
            {
                list = list.child(div().pb(SPACE_S2).child(progress(
                    "launch-check-progress",
                    name,
                    (checking.count as f32 / total as f32).clamp(0., 1.),
                    cx,
                )));
            }

            if let Some(repair) = repair {
                let downloading = repair.stage == RepairStage::Download;
                let verifying = repair.stage == RepairStage::Verify;
                let done = repair.stage == RepairStage::Done;
                let (label, tone) = step_status(session, downloading, !downloading);

                let detail = if downloading {
                    format!(
                        "{} - {}",
                        repair.file,
                        byte_progress(repair.bytes, repair.total)
                    )
                } else {
                    repair.file.clone()
                };

                list = list.child(launch_step(
                    ("launch-file-repair", phase as usize),
                    tr!("重新下载异常文件"),
                    label,
                    tone,
                    detail,
                    selection_fill,
                    cx,
                ));

                if downloading
                    && session.state == LaunchState::Preparing
                    && let Some(total) = repair.total.filter(|total| *total > 0)
                {
                    list = list.child(div().pb(SPACE_S2).child(progress(
                        "launch-file-progress",
                        tr!("文件下载进度"),
                        (repair.bytes as f32 / total as f32).clamp(0., 1.),
                        cx,
                    )));
                }

                let (label, tone) = step_status(session, verifying, done);
                let detail = if repair.completed == 0 {
                    String::new()
                } else {
                    tr_format!("已修复 {} 个文件", repair.completed)
                };

                list = list.child(launch_step(
                    ("launch-repair-verify", phase as usize),
                    tr!("复检已下载文件"),
                    label,
                    tone,
                    detail,
                    selection_fill,
                    cx,
                ));
            }
        }

        self.workspace_panel(cx)
            .flex_grow(1.6)
            .flex_basis(gpui_kit::px(0.))
            .min_w_0()
            .child(TEXT_H3.apply(div().child(tr!("启动步骤"))))
            .children(
                (session.phase.is_none() && session.state == LaunchState::Preparing).then(|| {
                    loading_indicator("launch-reading-config", tr!("正在读取启动配置"), cx)
                }),
            )
            .child(list)
    }

    fn launch_step_details(
        &self,
        id: ItemId,
        phase: Phase,
        session: &LaunchSession,
        outcome: &CheckResult,
        cx: &Context<Self>,
    ) -> Div {
        let mut fields = vec![(tr!("检查结果"), outcome.detail().to_owned())];
        match phase {
            Phase::Java => fields.push((tr!("JVM 选择"), session.java.clone())),
            Phase::Files | Phase::Assets => fields.push((
                tr!("检查方式"),
                if session.integrity {
                    tr!("大小与校验值")
                } else {
                    tr!("仅检查文件存在和大小")
                }
                .to_owned(),
            )),
            Phase::Graphics | Phase::Language => {}
            Phase::Start => {
                fields.push((tr!("游戏目录"), session.game_dir.display().to_string()));

                if let Some(directory) = self
                    .library
                    .instance(id)
                    .and_then(|instance| instance.directory.as_deref())
                {
                    fields.push((
                        tr!("启动日志"),
                        launch::log_path(directory).display().to_string(),
                    ));
                }
            }
        }

        column()
            .gap_0()
            .px(SPACE_S3)
            .pb(SPACE_S2)
            .children(fields.into_iter().map(|(label, value)| {
                configuration_row(
                    label,
                    div().text_ellipsis().whitespace_nowrap().child(value),
                    cx,
                )
            }))
            .children(
                (phase == Phase::Graphics && !session.graphics_runtime.is_empty())
                    .then(|| graphics_detail(tr!("游戏实际渲染"), &session.graphics_runtime, cx)),
            )
            .children(
                (phase == Phase::Graphics && !session.graphics.is_empty())
                    .then(|| graphics_detail(tr!("Vulkan 驱动探测"), &session.graphics, cx)),
            )
    }
}

fn graphics_detail(title: &str, details: &[String], cx: &Context<AppShell>) -> Div {
    column()
        .gap(SPACE_S1)
        .pt(SPACE_S2)
        .child(TEXT_LABEL.apply(div().child(title.to_owned())))
        .children(
            details
                .iter()
                .map(|detail| TEXT_CAPTION.apply(muted(detail.clone(), cx))),
        )
}

fn step_status(session: &LaunchSession, current: bool, done: bool) -> (&'static str, StatusTone) {
    match (current, done, session.state) {
        (_, true, _) => (tr!("已完成"), StatusTone::Success),
        (true, false, LaunchState::Failed) => (tr!("未通过"), StatusTone::Danger),
        (true, false, LaunchState::Cancelled) => (tr!("已取消启动"), StatusTone::Neutral),
        (true, false, LaunchState::Preparing | LaunchState::Cancelling) => {
            (session.label(), StatusTone::Active)
        }
        (_, false, LaunchState::Failed | LaunchState::Cancelled) => {
            (tr!("未执行"), StatusTone::Neutral)
        }
        _ => (tr!("等待中"), StatusTone::Neutral),
    }
}

fn launch_step(
    id: impl Into<ElementId>,
    name: &'static str,
    label: &'static str,
    tone: StatusTone,
    detail: String,
    selection_fill: gpui_kit::Hsla,
    cx: &gpui_kit::App,
) -> impl IntoElement {
    let colors = palette(cx);

    row()
        .id(id)
        .justify_between()
        .gap(SPACE_S2)
        .px(SPACE_S2)
        .py(SPACE_S2)
        .border_t(STROKE_DIVIDER)
        .border_color(colors.border)
        .when(
            matches!(tone, StatusTone::Active | StatusTone::Danger),
            |step| {
                step.bg(selection_fill)
                    .border_l(STROKE_SELECTION)
                    .border_color(if matches!(tone, StatusTone::Danger) {
                        colors.danger
                    } else {
                        colors.accent
                    })
            },
        )
        .child(launch_step_body(name, label, tone, detail, None, None, cx))
}

fn launch_step_body(
    name: &'static str,
    label: &'static str,
    tone: StatusTone,
    detail: String,
    expanded: Option<bool>,
    completed_at: Option<Instant>,
    cx: &gpui_kit::App,
) -> Div {
    let colors = palette(cx);

    row()
        .w_full()
        .gap(SPACE_S2)
        .child(
            div()
                .size(ICON_MEDIUM)
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .children(
                    matches!(tone, StatusTone::Active).then(|| loading_spinner(ICON_SMALL, cx)),
                )
                .children(tone.marker().map(|name| {
                    state_feedback(
                        completed_at,
                        div().text_color(tone.color(colors)).child(icon(name)),
                    )
                })),
        )
        .child(
            column()
                .gap_0()
                .flex_1()
                .min_w_0()
                .child(TEXT_LABEL.apply(div().child(name)))
                .children((!detail.is_empty()).then(|| TEXT_CAPTION.apply(muted(detail, cx)))),
        )
        .child(
            row()
                .gap(SPACE_S1)
                .flex_shrink_0()
                .child(TEXT_CAPTION.apply(crate::design_system::status_text(label, tone, cx)))
                .children(expanded.map(|expanded| {
                    div().text_color(colors.text_muted).child(scaled_icon(
                        if expanded {
                            IconName::ChevronDown
                        } else {
                            IconName::ChevronRight
                        },
                        0.7,
                    ))
                })),
        )
}

fn byte_progress(bytes: u64, total: Option<u64>) -> String {
    let mib = |size| size as f64 / (1024. * 1024.);

    total.map_or_else(
        || tr_format!("已接收 {:.2} MiB", mib(bytes)),
        |total| format!("{:.2} / {:.2} MiB", mib(bytes), mib(total)),
    )
}
