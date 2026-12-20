use bamboo_design::design_system::{
    Button, ButtonState, ButtonVariant, ControlSize, StatusTone, palette, status, tokens::*,
};
use bamboo_java::java::{Release, RuntimeEntry, RuntimeOrigin};
use bamboo_ui_model::model::ItemId;
use bamboo_ui_widgets::{Dispatch, column, muted, row};
use gpui_kit::{
    App, Div, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, div,
};
use gpui_kit::{component::tooltip::Tooltip, px};
use std::{path::Path, sync::Arc};

#[derive(Clone)]
pub enum Action {
    Install(Release),
    Toggle(RuntimeEntry),
    Remove(RuntimeEntry),
}
pub struct Panel<'a> {
    pub runtimes: &'a [RuntimeEntry],
    pub scanned: bool,
    pub downloads: Vec<(ItemId, &'a Release, &'static str, StatusTone)>,
    pub busy: bool,
    pub error: Option<&'a String>,
    pub actions: Dispatch<Action>,
}

impl Panel<'_> {
    pub fn render(&self, panel: Div, heading_section: Div, cx: &App) -> Div {
        let settings = self;
        let colors = palette(cx);
        let available = settings
            .runtimes
            .iter()
            .filter(|entry| entry.available())
            .count();
        let queued = self.downloads.iter().copied().count();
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
        let jobs = self
            .downloads
            .iter()
            .copied()
            .map(|(id, release, label, tone)| {
                let package = release.clone();

                java_columns(
                    div().child(format!("Java {}", release.major)),
                    TEXT_BODY.apply(div().min_w_0().child(release.label())),
                    status(label, tone, cx),
                    Button::new("java-job-progress", tr!("查看进度"))
                        .tile()
                        .size(ControlSize::Small)
                        .variant(ButtonVariant::Outline)
                        .on_click(self.actions.click(Action::Install(package))),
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

        panel
            .gap_0()
            .py(SPACE_S2)
            .child(heading_section.child(counter))
            .children(settings.error.map(|error| {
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
                                    RuntimeOrigin::Managed(key) if self.downloads.iter().copied()
                                        .any(|(_, release, _, _)| release.installation() == *key)
                                )
                            })
                            .map(|entry| self.java_runtime_row(entry, cx)),
                    )
                    .children(jobs)
                    .children(
                        (count == 0 && !settings.busy && settings.error.is_none()).then(|| {
                            TEXT_BODY
                                .apply(muted(
                                    tr!("暂无 Java 运行时。可添加自定义路径或下载 JRE。"),
                                    cx,
                                ))
                                .px(SPACE_S4)
                                .py(SPACE_S4)
                                .border_t(STROKE_DIVIDER)
                                .border_color(colors.border)
                        }),
                    ),
            )
    }

    fn java_runtime_row(&self, entry: &RuntimeEntry, cx: &App) -> impl IntoElement {
        let path = entry.executable.display().to_string();
        let tooltip = path.clone();
        let toggle_entry = entry.clone();
        let enabled = entry.enabled;
        let label = entry.label();
        let busy = self.busy;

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
        .on_click(self.actions.click(Action::Toggle(toggle_entry)));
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
            .on_click(self.actions.click(Action::Remove(entry)))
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
