use std::{path::Path, sync::Arc};

use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::{
    Context, Div, FocusHandle, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    ScrollHandle, StatefulInteractiveElement as _, Styled as _, Task, Window, div, px,
};

use crate::{
    design_system::{
        Button, ButtonState, ButtonVariant, ControlSize, IconName, StatusTone, palette, status,
        tokens::*,
    },
    minecraft::java::{self, RuntimeEntry, RuntimeOrigin},
};

use super::{
    app_shell::AppShell,
    widgets::{column, muted, row},
};

mod dialogs;

pub(super) struct JavaSettings {
    pub(super) scroll: ScrollHandle,
    runtimes: Vec<RuntimeEntry>,
    scanned: bool,
    work: Option<(&'static str, Task<()>)>,
    refresh_after_work: bool,
    error: Option<String>,
    add_focus: FocusHandle,
    path_dialog: Option<dialogs::PathDialog>,
    download_dialog: Option<dialogs::DownloadDialog>,
}

impl JavaSettings {
    pub(super) fn activity(&self) -> Option<&'static str> {
        self.work.as_ref().map(|(activity, _)| *activity)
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

        self.java_operation(tr!("正在检查本机 Java…"), None, || Ok(()), window, cx);
    }

    fn java_operation(
        &mut self,
        activity: &'static str,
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

    pub(super) fn java_actions(&self, cx: &Context<Self>) -> impl IntoElement {
        row()
            .flex_shrink_0()
            .child(
                Button::labeled_icon("check-local-java", tr!("重新检查"), IconName::RefreshCcw)
                    .tile()
                    .size(ControlSize::Small)
                    .variant(ButtonVariant::Outline)
                    .state(ButtonState::disabled_if(self.java_settings.work.is_some()))
                    .on_click(cx.listener(|view, _, window, cx| view.refresh_java(window, cx))),
            )
            .child(
                Button::labeled_icon("add-java-path", tr!("添加自定义路径"), IconName::Plus)
                    .tile()
                    .size(ControlSize::Small)
                    .variant(ButtonVariant::Outline)
                    .track_focus(&self.java_settings.add_focus)
                    .on_click(cx.listener(|view, _, window, cx| view.open_java_path(window, cx))),
            )
            .child(
                Button::labeled_icon("download-jre", tr!("下载 JRE"), IconName::Download)
                    .tile()
                    .size(ControlSize::Small)
                    .variant(ButtonVariant::Primary)
                    .on_click(cx.listener(|view, _, window, cx| view.open_jre_picker(window, cx))),
            )
    }

    pub(super) fn java_panel(&self, cx: &Context<Self>) -> impl IntoElement {
        let settings = &self.java_settings;
        let colors = palette(cx);
        let available = settings
            .runtimes
            .iter()
            .filter(|entry| entry.available())
            .count();
        let queued = self.java_downloads().count();
        let count = settings.runtimes.len() + queued;
        let heading = java_columns(
            TEXT_LABEL.apply(muted(tr!("运行时"), cx)),
            TEXT_LABEL.apply(muted(tr!("发行版与路径"), cx)),
            TEXT_LABEL.apply(muted(tr!("状态"), cx)),
            TEXT_LABEL.apply(muted(tr!("操作"), cx)),
        )
        .id("java-columns")
        .role(Role::Row)
        .min_h(BUTTON_SMALL);
        let jobs = self.java_downloads().map(|(id, release, label, tone)| {
            let package = release.clone();

            java_columns(
                div().child(format!("Java {}", release.major)),
                TEXT_BODY.apply(div().min_w_0().child(release.label())),
                status(label, tone, cx),
                Button::new("java-job-progress", tr!("查看进度"))
                    .tile()
                    .size(ControlSize::Small)
                    .variant(ButtonVariant::Outline)
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.install_java(package.clone(), window, cx)
                    })),
            )
            .id(("java-job", id))
            .role(Role::Row)
            .min_h(ui_length(SETTINGS_RECORD_MIN_HEIGHT))
            .border_t(STROKE_DIVIDER)
            .border_color(colors.border)
        });

        let summary = if settings.scanned || count > 0 {
            tr_format!(
                "{available} 个可用 / {count} 条记录",
                available = available,
                count = count
            )
        } else {
            String::new()
        };

        let counter = TEXT_CAPTION
            .apply(muted(summary, cx))
            .id("java-status")
            .role(Role::Status)
            .min_h(ui_length(TEXT_CAPTION.line_height));

        self.workspace_panel(cx)
            .gap_0()
            .py(SPACE_S2)
            .child(
                self.detail_section("01", tr!("Java 运行时"), cx)
                    .child(counter),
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
                    .child(heading)
                    .children(
                        settings
                            .runtimes
                            .iter()
                            .filter(|entry| {
                                !matches!(
                                    &entry.origin,
                                    RuntimeOrigin::Managed(key) if self.java_downloads()
                                        .any(|(_, release, _, _)| release.installation() == *key)
                                )
                            })
                            .map(|entry| self.java_runtime_row(entry, cx)),
                    )
                    .children(jobs)
                    .children(
                        (count == 0 && settings.work.is_none() && settings.error.is_none()).then(
                            || {
                                TEXT_BODY
                                    .apply(muted(
                                        tr!("暂无 Java 运行时。可添加自定义路径或下载 JRE。"),
                                        cx,
                                    ))
                                    .px(SPACE_S4)
                                    .py(SPACE_S4)
                                    .border_t(STROKE_DIVIDER)
                                    .border_color(colors.border)
                            },
                        ),
                    ),
            )
    }

    fn java_runtime_row(&self, entry: &RuntimeEntry, cx: &Context<Self>) -> impl IntoElement {
        let path = entry.executable.display().to_string();
        let tooltip = path.clone();
        let toggle_entry = entry.clone();
        let enabled = entry.enabled;
        let label = entry.label();
        let busy = self.java_settings.work.is_some();

        let (state, tone) = if !enabled {
            (tr!("已禁用"), StatusTone::Neutral)
        } else if entry.available() {
            (tr!("可用"), StatusTone::Success)
        } else {
            (tr!("不可用"), StatusTone::Warning)
        };

        let toggle = if enabled {
            tr!("禁用")
        } else {
            tr!("启用")
        };

        let toggle_button = Button::with_content(
            "toggle-java-runtime",
            format!("{toggle} {label}"),
            div().child(toggle),
        )
        .tile()
        .size(ControlSize::Small)
        .variant(ButtonVariant::Outline)
        .state(ButtonState::disabled_if(busy))
        .on_click(cx.listener(move |view, _, window, cx| {
            let entry = toggle_entry.clone();
            let message = if enabled {
                tr!("运行时已禁用")
            } else {
                tr!("运行时已启用")
            };

            view.java_operation(
                tr!("正在更新 Java 运行时…"),
                Some(message),
                move || java::set_runtime_enabled(&entry, !enabled),
                window,
                cx,
            );
        }));
        let remove = match entry.origin {
            RuntimeOrigin::Managed(_) => Some(tr!("删除")),
            RuntimeOrigin::Custom => Some(tr!("移除")),
            RuntimeOrigin::System => None,
        };
        let remove_button = remove.map(|verb| {
            let entry = entry.clone();

            Button::with_content(
                "remove-java-runtime",
                format!("{verb} {label}"),
                div().child(verb),
            )
            .tile()
            .size(ControlSize::Small)
            .variant(ButtonVariant::DangerOutline)
            .state(ButtonState::disabled_if(busy))
            .on_click(cx.listener(move |view, _, window, cx| {
                view.confirm_java_removal(entry.clone(), window, cx)
            }))
        });
        let identity: Arc<Path> = entry.executable.as_path().into();

        java_columns(
            div().font_weight(gpui_kit::FontWeight::SEMIBOLD).child(
                entry
                    .major()
                    .map_or_else(|| tr!("未识别").into(), |major| format!("Java {major}")),
            ),
            column()
                .gap_0()
                .child(
                    row()
                        .gap(SPACE_S2)
                        .child(div().min_w_0().text_ellipsis().child(label))
                        .child(
                            TEXT_CAPTION
                                .apply(muted(entry.origin.label(), cx))
                                .flex_shrink_0(),
                        )
                        .children(entry.runtime.as_ref().map(|runtime| {
                            TEXT_CAPTION
                                .apply(muted(runtime.arch.clone(), cx))
                                .flex_shrink_0()
                        })),
                )
                .child(
                    TEXT_MONO
                        .apply(muted(path, cx))
                        .text_ellipsis()
                        .id("java-runtime-path")
                        .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx)),
                ),
            status(state, tone, cx),
            row()
                .gap(SPACE_S2)
                .child(toggle_button)
                .children(remove_button),
        )
        .id(identity)
        .role(Role::Row)
        .min_h(ui_length(SETTINGS_RECORD_MIN_HEIGHT))
        .py(SPACE_S1)
        .border_t(STROKE_DIVIDER)
        .border_color(palette(cx).border)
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
                    tr!("正在更新 Java 运行时…"),
                    Some(completed),
                    move || java::remove_runtime(&entry),
                    window,
                    cx,
                );
            },
        );
    }
}

fn java_columns(
    major: impl IntoElement,
    details: impl IntoElement,
    state: impl IntoElement,
    actions: impl IntoElement,
) -> Div {
    row()
        .gap(SPACE_S4)
        .child(div().w(px(84.)).flex_shrink_0().child(major))
        .child(div().flex_1().min_w_0().child(details))
        .child(div().w(px(84.)).flex_shrink_0().child(state))
        .child(
            row()
                .w(px(136.))
                .flex_shrink_0()
                .justify_end()
                .child(actions),
        )
}
