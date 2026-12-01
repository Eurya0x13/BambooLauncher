use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, InteractiveElement as _, IntoElement, ParentElement as _, Role, ScrollHandle,
    StatefulInteractiveElement as _, Styled as _, Task, Window, div,
};

use crate::{
    design_system::{
        Button, ButtonState, ButtonVariant, ControlSize, IconName, StatusTone, loading_indicator,
        palette, status, tokens::*,
    },
    minecraft::java::{self, BundledRuntime},
};

use super::{
    app_shell::AppShell,
    widgets::{column, muted, row},
};

pub(super) struct JavaSettings {
    pub(super) scroll: ScrollHandle,
    runtimes: Vec<BundledRuntime>,
    work: Option<(&'static str, Task<()>)>,
    refresh_pending: bool,
    error: Option<String>,
}

impl JavaSettings {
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

    pub(super) fn java_panel(&self, cx: &Context<Self>) -> impl IntoElement {
        let settings = &self.java_settings;
        let colors = palette(cx);
        let busy = settings.work.is_some() || self.game_launch.is_active();
        column()
            .w_full()
            .gap(SPACE_S2)
            .children(
                settings
                    .work
                    .as_ref()
                    .map(|(activity, _)| loading_indicator("android-java-work", activity, cx)),
            )
            .children(settings.error.as_ref().map(|error| {
                status(error.clone(), StatusTone::Danger, cx)
                    .id("java-operation-error")
                    .role(Role::Alert)
            }))
            .child(
                column()
                    .id("java-runtimes")
                    .role(Role::Table)
                    .aria_label(tr!("Java 运行时列表"))
                    .gap_0()
                    .border(STROKE_DIVIDER)
                    .border_color(colors.border)
                    .when(settings.runtimes.is_empty(), |list| list.border_0())
                    .children(
                        settings
                            .runtimes
                            .iter()
                            .enumerate()
                            .map(|(index, runtime)| {
                                let major = runtime.major;
                                let installed = runtime.version.is_some();
                                let queued = self.android_java_download(major);
                                let (label, tone, action) = if let Some((_, label, tone)) = queued {
                                    (label, tone, tr!("查看进度"))
                                } else if installed {
                                    (tr!("已解包"), StatusTone::Success, tr!("清理解包文件"))
                                } else {
                                    (tr!("待解包"), StatusTone::Neutral, tr!("解包"))
                                };
                                row()
                                    .id(("bundled-java", major as usize))
                                    .role(Role::Row)
                                    .min_h(BUTTON_LARGE + SPACE_S3)
                                    .px(SPACE_S3)
                                    .bg(self.appearance.workspace_surface(cx))
                                    .border_color(colors.border)
                                    .when(index > 0, |row| row.border_t(STROKE_DIVIDER))
                                    .child(
                                        column()
                                            .flex_1()
                                            .gap_0()
                                            .child(TEXT_BODY.apply(div().child(tr_format!(
                                                "内置 Java {major}",
                                                major = major
                                            ))))
                                            .children(runtime.version.as_ref().map(|version| {
                                                TEXT_CAPTION.apply(muted(version.clone(), cx))
                                            })),
                                    )
                                    .child(status(label, tone, cx))
                                    .child(
                                        Button::new(("edit-bundled-java", major as usize), action)
                                            .tile()
                                            .size(ControlSize::Small)
                                            .variant(ButtonVariant::Outline)
                                            .state(ButtonState::disabled_if(
                                                queued.is_none() && busy,
                                            ))
                                            .on_click(cx.listener(move |view, _, window, cx| {
                                                view.edit_android_java(major, installed, window, cx)
                                            })),
                                    )
                            }),
                    ),
            )
    }
}
