//! Runtime records carry the actions offered by the host, independent of the Java backend.
#[macro_use]
extern crate bamboo_i18n;

use bamboo_design::design_system::{
    Button, ButtonState, ButtonVariant, IconName, StatusTone, status, toggle, tokens::*,
};
use bamboo_ui_widgets::{Dispatch, column, muted, row};
use gpui_kit::{
    App, Div, ElementId, InteractiveElement as _, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, component::tooltip::Tooltip, div,
};

pub struct Job<A> {
    pub state: &'static str,
    pub tone: StatusTone,
    pub progress: A,
}

pub enum Removal {
    Delete,
    Forget,
}

pub struct Installed<A> {
    pub id: ElementId,
    pub major: Option<u8>,
    pub label: String,
    pub description: String,
    pub path: String,
    pub available: bool,
    pub enabled: bool,
    pub copy: A,
    pub toggle: A,
    pub remove: Option<(Removal, A)>,
}

enum Controls<A> {
    Progress(A),
    Edit {
        installed: bool,
        blocked: bool,
        action: A,
    },
    Manage {
        label: String,
        enabled: bool,
        copy: A,
        toggle: A,
        remove: Option<(Removal, A)>,
    },
}

impl<A> Controls<A> {
    fn disabled(&self, busy: bool) -> bool {
        match self {
            Self::Progress(_) => false,
            Self::Edit { blocked, .. } => *blocked || busy,
            Self::Manage { .. } => busy,
        }
    }
}

impl<A: Clone + 'static> Controls<A> {
    fn render(self, panel: &Panel<A>) -> Div {
        let disabled = self.disabled(panel.busy);
        let actions = &panel.actions;
        let operation = |label: &'static str, action| {
            row().flex_shrink_0().child(
                Button::new("java-runtime-operation", label)
                    .tile()
                    .variant(ButtonVariant::Outline)
                    .state(ButtonState::disabled_if(disabled))
                    .on_click(actions.click(action)),
            )
        };
        match self {
            Self::Progress(action) => operation(tr!("查看进度"), action),
            Self::Edit {
                installed, action, ..
            } => {
                let label = if installed {
                    tr!("清理解包文件")
                } else {
                    tr!("解包")
                };
                operation(label, action)
            }
            Self::Manage {
                label,
                enabled,
                copy,
                toggle: change,
                remove,
            } => {
                let verb = if enabled {
                    tr!("禁用")
                } else {
                    tr!("启用")
                };
                row()
                    .flex_shrink_0()
                    .gap(SPACE_S1)
                    .child(
                        Button::icon_only("copy-java-path", tr!("复制路径"), IconName::Copy)
                            .tile()
                            .variant(ButtonVariant::Ghost)
                            .on_click(actions.click(copy)),
                    )
                    .children(remove.map(|(kind, action)| {
                        let (verb, icon) = match kind {
                            Removal::Delete => (tr!("删除运行时"), IconName::Trash),
                            Removal::Forget => (tr!("移除路径"), IconName::X),
                        };
                        Button::icon_only("remove-java-runtime", format!("{verb} - {label}"), icon)
                            .tile()
                            .variant(ButtonVariant::Ghost)
                            .state(ButtonState::disabled_if(disabled))
                            .on_click(actions.click(action))
                    }))
                    .child(toggle(
                        "toggle-java-runtime",
                        format!("{verb} {label}"),
                        enabled,
                        disabled,
                        actions.change(move |_| change.clone()),
                    ))
            }
        }
    }
}

pub struct Record<A> {
    id: ElementId,
    title: String,
    description: Option<String>,
    path: Option<String>,
    state: &'static str,
    tone: StatusTone,
    available: bool,
    controls: Controls<A>,
}

impl<A> Record<A> {
    pub fn bundled(
        major: u8,
        version: Option<String>,
        job: Option<Job<A>>,
        edit: A,
        blocked: bool,
    ) -> Self {
        let installed = version.is_some();
        let (state, tone, controls) = match job {
            Some(job) => (job.state, job.tone, Controls::Progress(job.progress)),
            None => {
                let (state, tone) = if installed {
                    (tr!("已解包"), StatusTone::Success)
                } else {
                    (tr!("待解包"), StatusTone::Neutral)
                };
                (
                    state,
                    tone,
                    Controls::Edit {
                        installed,
                        blocked,
                        action: edit,
                    },
                )
            }
        };
        Self {
            id: ("bundled-java", major as usize).into(),
            title: tr_format!("内置 Java {major}", major = major),
            description: version,
            path: None,
            state,
            tone,
            available: installed,
            controls,
        }
    }

    pub fn installing(
        id: impl Into<ElementId>,
        major: u8,
        description: String,
        job: Job<A>,
    ) -> Self {
        Self {
            id: id.into(),
            title: format!("Java {major}"),
            description: Some(description),
            path: None,
            state: job.state,
            tone: job.tone,
            available: false,
            controls: Controls::Progress(job.progress),
        }
    }

    pub fn installed(entry: Installed<A>) -> Self {
        let (state, tone) = if !entry.enabled {
            (tr!("已禁用"), StatusTone::Neutral)
        } else if entry.available {
            (tr!("可用"), StatusTone::Success)
        } else {
            (tr!("不可用"), StatusTone::Warning)
        };
        Self {
            id: entry.id,
            title: entry
                .major
                .map_or_else(|| tr!("未识别").into(), |major| format!("Java {major}")),
            description: Some(entry.description),
            path: Some(entry.path),
            state,
            tone,
            available: entry.enabled && entry.available,
            controls: Controls::Manage {
                label: entry.label,
                enabled: entry.enabled,
                copy: entry.copy,
                toggle: entry.toggle,
                remove: entry.remove,
            },
        }
    }
}

impl<A: Clone + 'static> Record<A> {
    fn render(self, panel: &Panel<A>, cx: &App) -> gpui_kit::Stateful<Div> {
        column()
            .id(self.id)
            .role(Role::Row)
            .w_full()
            .min_h(ui_length(SETTINGS_RECORD_MIN_HEIGHT))
            .gap(ui_length(SPACE_S1))
            .child(
                row()
                    .w_full()
                    .flex_wrap()
                    .justify_between()
                    .child(
                        row()
                            .min_w_0()
                            .flex_wrap()
                            .gap(ui_length(SPACE_S2))
                            .child(TEXT_H3.apply(div().child(self.title)))
                            .child(status(self.state, self.tone, cx)),
                    )
                    .child(self.controls.render(panel)),
            )
            .children(
                self.description
                    .map(|text| detail("java-runtime-label", text, cx)),
            )
            .children(
                self.path
                    .map(|path| detail("java-runtime-path", path, cx).text_ellipsis_start()),
            )
    }
}

struct Layout {
    inline_summary: bool,
    available: usize,
}

impl Layout {
    fn measure<A>(width: f32, rows: &[Record<A>]) -> Self {
        Self {
            inline_summary: width < 590.,
            available: rows.iter().filter(|record| record.available).count(),
        }
    }
}

pub struct Panel<'a, A> {
    pub busy: bool,
    pub error: Option<&'a String>,
    pub actions: Dispatch<A>,
}

impl<A: Clone + 'static> Panel<'_, A> {
    pub fn render(
        &self,
        panel: Div,
        heading: Div,
        width: f32,
        actions: Option<Div>,
        rows: Vec<Record<A>>,
        cx: &App,
    ) -> Div {
        let layout = Layout::measure(width, &rows);
        let count = rows.len();
        let available = layout.available;
        let can_add = actions.is_some();
        let heading = if layout.inline_summary {
            row().flex_wrap().gap(SPACE_S2)
        } else {
            column().gap(SPACE_S1)
        }
        .child(heading);
        let heading = heading.children((count > 0).then(|| {
            let summary = tr_format!(
                "{available} 个可用 / {count} 条记录",
                available = available,
                count = count
            );
            TEXT_DETAIL
                .apply(muted(summary, cx))
                .id("java-status")
                .role(Role::Status)
        }));

        panel
            .gap(ui_length(SPACE_S4))
            .child(
                row()
                    .w_full()
                    .flex_wrap()
                    .justify_between()
                    .child(heading)
                    .children(actions),
            )
            .children(self.error.map(|error| {
                status(error.clone(), StatusTone::Danger, cx)
                    .id("java-operation-error")
                    .role(Role::Alert)
            }))
            .children((count > 0).then(|| {
                column()
                    .w_full()
                    .gap(ui_length(SPACE_S4))
                    .children(rows.into_iter().map(|record| record.render(self, cx)))
                    .id("java-runtimes")
                    .role(Role::Table)
                    .aria_label(tr!("Java 运行时列表"))
            }))
            .children(
                (can_add && count == 0 && !self.busy && self.error.is_none()).then(|| {
                    TEXT_BODY.apply(muted(
                        tr!("暂无 Java 运行时。可添加自定义路径或下载 JRE。"),
                        cx,
                    ))
                }),
            )
    }
}

fn detail(id: &'static str, text: String, cx: &App) -> gpui_kit::Stateful<Div> {
    TEXT_DETAIL
        .apply(muted(text.clone(), cx))
        .id(id)
        .min_w_0()
        .truncate()
        .tooltip(move |window, cx| {
            Tooltip::new(text.clone())
                .max_w(ui_length(METRIC_NAME_HINT))
                .build(window, cx)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job() -> Job<u8> {
        Job {
            state: "progress",
            tone: StatusTone::Active,
            progress: 19,
        }
    }

    fn installed(enabled: bool, remove: Option<(Removal, u8)>) -> Record<u8> {
        Record::installed(Installed {
            id: "jdk".into(),
            major: Some(21),
            label: "JDK".into(),
            description: "Java 21".into(),
            path: "/jdk/bin/java".into(),
            enabled,
            available: true,
            copy: 1,
            toggle: 2,
            remove,
        })
    }

    #[test]
    fn mixed_records_reflow_without_changing_availability() {
        let rows = [
            Record::bundled(17, None, None, 3, false),
            Record::bundled(21, Some("21.0.1".into()), None, 4, true),
            installed(true, None),
            installed(false, Some((Removal::Forget, 5))),
            Record::installing("download", 25, "JRE".into(), job()),
        ];
        for (width, inline) in [(589., true), (590., false), (320., true)] {
            let layout = Layout::measure(width, &rows);
            assert_eq!(layout.inline_summary, inline);
            assert_eq!(layout.available, 2);
        }
        assert!(matches!(
            rows[2].controls,
            Controls::Manage { remove: None, .. }
        ));
        assert!(matches!(
            rows[3].controls,
            Controls::Manage {
                remove: Some((Removal::Forget, 5)),
                ..
            }
        ));
        assert_eq!(rows[2].path.as_deref(), Some("/jdk/bin/java"));
    }

    #[test]
    fn active_jobs_remain_reachable_while_runtime_changes_are_blocked() {
        for installed in [false, true] {
            let version = installed.then(|| "21.0.1".to_owned());
            for blocked in [false, true] {
                let queued = Record::bundled(21, version.clone(), Some(job()), 2, blocked);
                let idle = Record::bundled(21, version.clone(), None, 2, blocked);
                assert!(matches!(queued.controls, Controls::Progress(19)));
                assert!(
                    matches!(idle.controls, Controls::Edit { installed: present, action: 2, .. }
                    if present == installed)
                );
                for busy in [false, true] {
                    assert!(!queued.controls.disabled(busy));
                    assert_eq!(idle.controls.disabled(busy), blocked || busy);
                }
            }
        }
    }
}
