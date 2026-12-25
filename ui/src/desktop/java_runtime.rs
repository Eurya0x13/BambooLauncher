use bamboo_ui_java::{Action, Panel};
use bamboo_ui_widgets::Dispatch;
use gpui_kit::{
    ClipboardItem, Context, Div, FocusHandle, ParentElement as _, ScrollHandle, Styled as _, Task,
    Window,
};

use crate::{
    design_system::{
        Button, ButtonState, ButtonVariant, IconName, loading_spinner,
        tokens::{ICON_INLINE, SPACE_S1, SPACE_S2},
    },
    minecraft::java::{self, RuntimeEntry, RuntimeOrigin},
};

use super::{
    app_shell::AppShell,
    settings::cards,
    widgets::{column, muted, row},
};

mod dialogs;

enum Activity {
    Check,
    Update,
}

pub(super) struct JavaSettings {
    pub(super) scroll: ScrollHandle,
    runtimes: Vec<RuntimeEntry>,
    scanned: bool,
    work: Option<(Activity, Task<()>)>,
    refresh_after_work: bool,
    error: Option<String>,
    add_focus: FocusHandle,
    path_dialog: Option<dialogs::PathDialog>,
    download_dialog: Option<dialogs::DownloadDialog>,
}

impl JavaSettings {
    pub(super) fn has_dialog(&self) -> bool {
        self.path_dialog.is_some() || self.download_dialog.is_some()
    }

    pub(super) fn available_count(&self) -> usize {
        self.runtimes
            .iter()
            .filter(|entry| entry.available())
            .count()
    }

    pub(super) fn activity(&self) -> Option<&'static str> {
        self.work.as_ref().map(|(activity, _)| match activity {
            Activity::Check => tr!("正在检查本机 Java…"),
            Activity::Update => tr!("正在更新 Java 运行时…"),
        })
    }

    pub(super) fn new(cx: &Context<AppShell>) -> Self {
        Self {
            scroll: ScrollHandle::new(),
            runtimes: Vec::new(),
            scanned: false,
            work: None,
            refresh_after_work: false,
            error: None,
            add_focus: cx.focus_handle(),
            path_dialog: None,
            download_dialog: None,
        }
    }

    pub(super) fn needs_scan(&self) -> bool {
        !self.scanned && self.work.is_none()
    }

    pub(super) fn runtimes(&self) -> &[RuntimeEntry] {
        &self.runtimes
    }
}

impl AppShell {
    pub(super) fn refresh_java(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.java_settings.work.is_some() {
            self.java_settings.refresh_after_work = true;
            return;
        }

        self.java_operation(Activity::Check, None, || Ok(()), window, cx);
    }

    fn java_operation(
        &mut self,
        activity: Activity,
        completion: Option<&'static str>,
        operation: impl FnOnce() -> anyhow::Result<()> + Send + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.java_settings.work.is_some() {
            return;
        }

        self.java_settings.error = None;
        let request = cx.background_executor().spawn(async move {
            let outcome = operation();
            (outcome, java::discover())
        });
        let task = cx.spawn_in(window, async move |view, cx| {
            let (outcome, scanned) = request.await;
            let _ = view.update_in(cx, |view, window, cx| {
                let settings = &mut view.java_settings;
                settings.work = None;
                let scan_error = match scanned {
                    Ok(runtimes) => {
                        settings.runtimes = runtimes;
                        settings.scanned = true;
                        None
                    }
                    Err(error) => Some(format!("{error:#}")),
                };
                settings.error = outcome
                    .err()
                    .map(|error| format!("{error:#}"))
                    .or(scan_error);
                let succeeded = settings.error.is_none();
                if !succeeded {
                    // The error is above the runtime list, including when retried from its end.
                    super::widgets::reset_scroll(&settings.scroll);
                }

                let refresh = std::mem::take(&mut settings.refresh_after_work);
                view.sync_game_java(window, cx);

                if refresh && succeeded {
                    view.refresh_java(window, cx);
                }

                if succeeded && let Some(completion) = completion {
                    view.notify_success(completion, cx);
                }

                cx.notify();
            });
        });
        self.java_settings.work = Some((activity, task));
        cx.notify();
    }

    pub(super) fn java_scan_action(&self, compact: bool, cx: &Context<Self>) -> Button {
        const ID: &str = "check-local-java";
        if compact && let Some((activity, _)) = &self.java_settings.work {
            let label = match activity {
                Activity::Check => tr!("正在检查…"),
                Activity::Update => tr!("正在更新…"),
            };
            return Button::labeled_glyph(ID, label, loading_spinner(ICON_INLINE, cx), ICON_INLINE)
                .tile()
                .variant(ButtonVariant::Outline)
                .state(ButtonState::Loading);
        }

        Button::labeled_icon(ID, tr!("重新检查"), IconName::RefreshCcw)
            .tile()
            .variant(ButtonVariant::Outline)
            .state(ButtonState::disabled_if(self.java_settings.work.is_some()))
            .on_click(cx.listener(|view, _, window, cx| view.refresh_java(window, cx)))
    }

    fn java_add_actions(&self, cx: &Context<Self>) -> Div {
        row()
            .flex_wrap()
            .gap(SPACE_S2)
            .child(
                Button::labeled_icon("add-java-path", tr!("添加自定义路径"), IconName::Plus)
                    .tile()
                    .variant(ButtonVariant::Outline)
                    .track_focus(&self.java_settings.add_focus)
                    .on_click(cx.listener(|view, _, window, cx| view.open_java_path(window, cx))),
            )
            .child(
                Button::labeled_icon("download-jre", tr!("下载 JRE"), IconName::Download)
                    .tile()
                    .variant(ButtonVariant::Primary)
                    .on_click(cx.listener(|view, _, window, cx| view.open_jre_picker(window, cx))),
            )
    }

    pub(super) fn java_stage_panel(&self, width: f32, cx: &Context<Self>) -> Div {
        let heading = if width < 590. {
            row().flex_wrap().gap(SPACE_S2)
        } else {
            column().gap(SPACE_S1)
        };
        let heading = heading.child(cards::heading(tr!("Java 运行时"), cx));
        let settings = &self.java_settings;
        let panel = Panel {
            runtimes: &settings.runtimes,
            busy: settings.work.is_some(),
            error: settings.error.as_ref(),
            actions: Dispatch::new(cx, Self::java_action),
            downloads: self.java_downloads().collect(),
        }
        .render(cards::panel(cx), heading, self.java_add_actions(cx), cx);
        cards::stack().child(panel)
    }

    fn java_action(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            Action::Copy(path) => {
                cx.write_to_clipboard(ClipboardItem::new_string(path));
                self.notify_success(tr!("已复制"), cx);
            }
            Action::Install(package) => self.install_java(package, window, cx),
            Action::Remove(entry) => self.confirm_java_removal(entry, window, cx),
            Action::Toggle(entry) => {
                let enabled = entry.enabled;
                let message = if enabled {
                    tr!("运行时已禁用")
                } else {
                    tr!("运行时已启用")
                };

                self.java_operation(
                    Activity::Update,
                    Some(message),
                    move || java::set_runtime_enabled(&entry, !enabled),
                    window,
                    cx,
                );
            }
        }
    }
    fn confirm_java_removal(
        &mut self,
        entry: RuntimeEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (title, description, completed) = match entry.origin {
            RuntimeOrigin::Managed(_) => (
                tr!("删除运行时"),
                tr_format!("将删除启动器管理的 {} 安装文件。", entry.label()),
                tr!("运行时已删除"),
            ),
            RuntimeOrigin::Custom => (
                tr!("移除路径"),
                tr!("将解除此路径在启动器中的登记。").into(),
                tr!("路径已移除"),
            ),
            RuntimeOrigin::System => return,
        };
        self.confirm(
            title,
            description,
            vec![entry.executable.display().to_string()],
            title,
            ButtonVariant::Danger,
            window,
            cx,
            move |view, window, cx| {
                view.java_settings.add_focus.focus(window, cx);
                view.java_operation(
                    Activity::Update,
                    Some(completed),
                    move || java::remove_runtime(&entry),
                    window,
                    cx,
                );
            },
        );
    }
}
