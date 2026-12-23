use bamboo_ui_java::{Action, Panel};
use bamboo_ui_widgets::Dispatch;
use gpui_kit::{Context, Div, IntoElement, ScrollHandle, Styled as _, Task, Window, div};

use crate::{
    design_system::{Button, ButtonState, ButtonVariant, ControlSize, IconName},
    minecraft::java::{self, BundledRuntime},
};

use super::app_shell::AppShell;

pub(super) struct JavaSettings {
    pub(super) scroll: ScrollHandle,
    runtimes: Vec<BundledRuntime>,
    work: Option<(&'static str, Task<()>)>,
    refresh_pending: bool,
    error: Option<String>,
}

impl JavaSettings {
    pub(super) fn available_count(&self) -> usize {
        self.runtimes
            .iter()
            .filter(|entry| entry.version.is_some())
            .count()
    }

    pub(super) fn activity(&self) -> Option<&'static str> {
        self.work.as_ref().map(|(activity, _)| *activity)
    }

    pub(super) fn new(_: &Context<AppShell>) -> Self {
        Self {
            scroll: ScrollHandle::new(),
            runtimes: Vec::new(),
            work: None,
            refresh_pending: false,
            error: None,
        }
    }
}

impl AppShell {
    pub(super) fn refresh_java(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.java_settings.work.is_some() {
            self.java_settings.refresh_pending = true;
            return;
        }

        self.android_java_operation(tr!("正在检查内置 Java…"), || Ok(()), window, cx);
    }

    fn android_java_operation(
        &mut self,
        activity: &'static str,
        action: impl FnOnce() -> anyhow::Result<()> + Send + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.java_settings.work.is_some() {
            return;
        }

        self.java_settings.error = None;
        let check = cx.background_executor().spawn(async move {
            let error = action().err();
            (error, java::android_runtimes())
        });
        let task = cx.spawn_in(window, async move |view, cx| {
            let (error, runtimes) = check.await;
            let _ = view.update_in(cx, |view, window, cx| {
                let settings = &mut view.java_settings;
                settings.work = None;
                let error = match runtimes {
                    Ok(runtimes) => {
                        settings.runtimes = runtimes;
                        error
                    }
                    Err(scan_error) => error.or(Some(scan_error)),
                };
                settings.error = error.map(|error| format!("{error:#}"));

                if std::mem::take(&mut settings.refresh_pending) && settings.error.is_none() {
                    view.refresh_java(window, cx);
                }

                cx.notify();
            });
        });
        self.java_settings.work = Some((activity, task));
        cx.notify();
    }

    fn edit_android_java(
        &mut self,
        major: u8,
        installed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((id, _, _)) = self.android_java_download(major) {
            self.open_download(id, window, cx);
            return;
        }

        if self.game_launch.is_active() || self.java_settings.work.is_some() {
            return;
        }

        if installed {
            self.confirm(
                tr!("清理解包文件"),
                tr!("下次需要这个运行时时，将从应用包重新解包。").into(),
                vec![tr_format!("内置 Java {major}", major = major)],
                tr!("清理解包文件"),
                ButtonVariant::Danger,
                window,
                cx,
                move |view, window, cx| {
                    if !view.game_launch.is_active() {
                        view.android_java_operation(
                            tr!("正在清理 Java 解包文件…"),
                            move || java::clear_android_runtime(major),
                            window,
                            cx,
                        );
                    }
                },
            );
        } else {
            self.unpack_java(major, window, cx);
        }
    }

    pub(super) fn java_actions(&self, cx: &Context<Self>) -> impl IntoElement {
        Button::labeled_icon("check-bundled-java", tr!("重新检查"), IconName::RefreshCcw)
            .tile()
            .size(ControlSize::Small)
            .variant(ButtonVariant::Outline)
            .state(ButtonState::disabled_if(self.java_settings.work.is_some()))
            .on_click(cx.listener(|view, _, window, cx| view.refresh_java(window, cx)))
    }

    pub(super) fn java_stage_panel(&self, cx: &Context<Self>) -> impl IntoElement {
        self.runtime_panel(super::widgets::column().w_full(), div(), cx)
    }

    pub(super) fn java_panel(&self, cx: &Context<Self>) -> impl IntoElement {
        self.runtime_panel(
            self.settings_panel(cx),
            self.detail_section(IconName::Cpu, tr!("Java 运行时"), cx),
            cx,
        )
    }

    fn runtime_panel(&self, panel: Div, heading: Div, cx: &Context<Self>) -> Div {
        let settings = &self.java_settings;

        Panel {
            runtimes: &settings.runtimes,
            busy: settings.work.is_some(),
            error: settings.error.as_ref(),
            actions: Dispatch::new(cx, Self::java_action),
            game_active: self.game_launch.is_active(),
            download: &|major| self.android_java_download(major),
        }
        .render(panel, heading, cx)
    }

    fn java_action(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        let Action::Edit(major, installed) = action;
        self.edit_android_java(major, installed, window, cx);
    }
}
