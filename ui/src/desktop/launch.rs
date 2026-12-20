#[cfg(not(target_os = "android"))]
pub(super) mod behavior;
pub(super) mod history;

use std::{
    collections::HashMap,
    path::Path,
    sync::Arc,
    sync::mpsc::TryRecvError,
    time::{Duration, Instant},
};

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{ClipboardItem, Context, ParentElement as _, Styled as _, Window, div};

use crate::{
    design_system::{
        Button, ButtonState, ButtonVariant, IconName, StatusTone, palette, play_icon, scaled_icon,
        status, tokens::*,
    },
    minecraft::{
        self,
        launch::{self, Event, LaunchControl, Phase, Request},
    },
};

use super::{
    app_shell::{AppShell, Route, SIDEBAR_SWITCH_WIDTH},
    model::{AccountKind, Instance, ItemId},
    page_scaffold::PageScaffold,
    store,
    widgets::{column, row},
};

pub(super) use bamboo_ui_launch::Overrides;
use bamboo_ui_launch::*;
use bamboo_ui_widgets::Dispatch;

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
        let capture = Arc::new(bamboo_ui_launch::history::Capture::new(
            &instance_dir,
            source,
        ));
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

    pub(super) fn launch_page(&self, id: ItemId, cx: &Context<Self>) -> PageScaffold {
        LaunchPage {
            sessions: &self.game_launch.sessions,
            library: &self.library,
            detail_origin: self.detail.origin,
            surface: self.appearance.workspace_surface(cx),
            blocked: self.launch_blocked(id),
            status: self.game_launch.status(id),
            actions: Dispatch::new(cx, Self::launch_action),
        }
        .render(id, cx)
    }

    fn launch_action(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            Action::Back(id) => self.leave_launch(id, window, cx),
            Action::Cancel(id) => {
                if let Some(session) = self.game_launch.sessions.get_mut(&id)
                    && session.control.as_ref().is_some_and(LaunchControl::cancel)
                {
                    session.state = LaunchState::Cancelling;
                    cx.notify();
                }
            }
            Action::Retry(id, origin, overrides) => {
                self.launch_configured(id, origin, overrides, window, cx);
            }
            Action::Logs(id, origin, record) => {
                self.show_detail(id, origin, super::instances::DetailTab::Logs, window, cx);
                self.detail.logs.select_record(record);
            }
            Action::Accounts => self.navigate(Route::Accounts, window, cx),
            Action::CopyLog(path) => {
                cx.write_to_clipboard(ClipboardItem::new_string(path.display().to_string()));
                self.notify_success(tr!("已复制启动日志路径"), cx);
            }
            Action::Toggle(id, phase) => {
                if let Some(session) = self.game_launch.sessions.get_mut(&id) {
                    session.expanded[phase as usize] = !session.expanded[phase as usize];
                    cx.notify();
                }
            }
        }
    }
}
