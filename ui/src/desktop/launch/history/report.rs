//! Archive checks share the same list, focus and disclosure behavior as settings.
use super::*;
use crate::design_system::{IconName, sized_icon};
use bamboo_ui_widgets::settings::{Panel, Section, SettingRow};
use gpui_kit::{AnyElement, App, IntoElement};

#[derive(Default)]
pub(super) struct Folds {
    pending: bool,
    environment: bool,
}

#[derive(Clone, Copy)]
enum Group {
    Pending,
    Environment,
}

impl Group {
    fn trigger(
        self,
        view: &AppShell,
        record: Uuid,
        value: &str,
        cx: &Context<AppShell>,
    ) -> (String, bool, Div) {
        let history = &view.detail.logs;
        let (key, icon, label, open) = match self {
            Self::Pending => (
                "pending",
                IconName::Clock,
                tr!("未执行的检查"),
                history.folds.pending,
            ),
            Self::Environment => (
                "environment",
                IconName::Settings,
                tr!("运行环境"),
                history.folds.environment,
            ),
        };
        let id = format!("history-{key}-{record}");
        let face = line(icon, cx)
            .child(TEXT_BODY.apply(div().flex_1().min_w_0().child(label)))
            .child(TEXT_LABEL.apply(muted(value.to_owned(), cx).truncate()))
            .child(SettingRow::arrow(id.clone(), open));
        let trigger = Button::with_content(id.clone(), label, face).on_click(cx.listener(
            move |view, _, _, cx| {
                let folds = &mut view.detail.logs.folds;
                let flag = match self {
                    Self::Pending => &mut folds.pending,
                    Self::Environment => &mut folds.environment,
                };
                *flag = !*flag;
                cx.notify();
            },
        ));
        let panel = Panel::new(view.appearance.compact);
        (id, open, panel.action_row(trigger, SPACE_S0))
    }
}

fn line(icon: IconName, cx: &App) -> Div {
    row().min_w_0().w_full().gap(ui_length(SPACE_S4)).child(
        row()
            .w(ui_length(METRIC_SETTINGS_LEADING))
            .flex_none()
            .justify_center()
            .text_color(palette(cx).text_muted)
            .child(sized_icon(icon, ICON_INLINE)),
    )
}

fn check_row(check: &Check, cx: &App) -> Div {
    let name = crate::i18n::text(&check.name);
    let icon = match name {
        name if name == tr!("JVM 检查") => IconName::Coffee,
        name if name == tr!("游戏文件完整性") => IconName::FolderOpen,
        name if name == tr!("游戏资源完整性") => IconName::Package,
        name if name == tr!("图形兼容性") => IconName::Monitor,
        name if name == tr!("同步游戏语言") => IconName::Globe,
        name if name == tr!("启动游戏进程") => IconName::Play,
        _ => IconName::Settings,
    };
    let (label, tone) = check.state.display();
    let text = row()
        .min_w_0()
        .flex_1()
        .flex_wrap()
        .gap_y(ui_length(SPACE_S0))
        .py(ui_length(SPACE_S1))
        .child(TEXT_BODY.apply(div().child(name.to_owned())))
        .when(!check.detail.is_empty(), |line| {
            line.child(TEXT_CAPTION.apply(muted(check.detail.clone(), cx)))
        });
    line(icon, cx)
        .child(text)
        .child(TEXT_CAPTION.apply(status(label, tone, cx)).flex_shrink_0())
}

impl AppShell {
    pub(super) fn history_checks(&self, report: &Report, cx: &Context<Self>) -> Div {
        let method = if report.integrity {
            tr!("大小与校验值")
        } else {
            tr!("仅检查文件存在和大小")
        };
        let mut section = Section::on(gpui_kit::transparent_black())
            .panel_rows()
            .with_symbols();
        let mut pending = Vec::<AnyElement>::new();
        for check in &report.checks {
            let row = check_row(check, cx);
            if matches!(check.state, CheckState::NotRun) {
                pending.push(row.into_any_element());
            } else {
                section = section.child(row);
            }
        }
        if !pending.is_empty() {
            let count = tr_format!("{} 项", pending.len());
            let (id, open, trigger) = Group::Pending.trigger(self, report.id, &count, cx);
            section = section.child_disclosure(id, open, trigger, pending);
        }

        let java = report
            .checks
            .iter()
            .find(|check| crate::i18n::text(&check.name) == tr!("JVM 检查"))
            .and_then(|check| check.detail.split(" - ").next())
            .unwrap_or_default();
        let (id, open, trigger) = Group::Environment.trigger(self, report.id, java, cx);
        let indent = ui_length(METRIC_SETTINGS_LEADING + SPACE_S4);
        let environment = vec![
            SettingRow::entry(tr!("JVM 选择"), &report.java, cx)
                .pl(indent)
                .into_any_element(),
            SettingRow::line()
                .pl(indent)
                .flex_wrap()
                .child(TEXT_BODY.apply(div().child(tr!("检查方式"))))
                .child(TEXT_LABEL.apply(muted(method, cx)))
                .into_any_element(),
        ];
        let rows = section
            .child_disclosure(id, open, trigger, environment)
            .build();
        let inset = |item: Div| div().px(ui_length(SPACE_S4)).child(item);
        column()
            .gap(ui_length(SPACE_S3))
            .children(report.error.as_ref().map(|error| {
                inset(status(error.clone(), StatusTone::Danger, cx)).pt(ui_length(SPACE_S3))
            }))
            .child(rows)
            .when(!report.graphics_runtime.is_empty(), |area| {
                area.child(inset(graphics_detail(
                    tr!("游戏实际渲染"),
                    &report.graphics_runtime,
                    cx,
                )))
            })
            .when(!report.graphics.is_empty(), |area| {
                area.child(inset(graphics_detail(
                    tr!("Vulkan 驱动探测"),
                    &report.graphics,
                    cx,
                )))
            })
            .children(
                report
                    .warnings
                    .iter()
                    .filter(|warning| !report.graphics.contains(warning))
                    .map(|warning| inset(status(warning.clone(), StatusTone::Warning, cx))),
            )
    }
}
