use bamboo_design::design_system::{
    Button, ButtonState, ButtonVariant, IconName, StatusTone, status, toggle, tokens::*,
};
use bamboo_java::java::{Release, RuntimeEntry, RuntimeOrigin};
use bamboo_ui_types::ItemId;
use bamboo_ui_widgets::{Dispatch, column, muted, row};
use gpui_kit::{
    App, Div, InteractiveElement as _, ParentElement as _, Role, StatefulInteractiveElement as _,
    Styled as _, component::tooltip::Tooltip, div,
};
use std::{path::Path, sync::Arc};

#[derive(Clone)]
pub enum Action {
    Install(Release),
    Toggle(RuntimeEntry),
    Remove(RuntimeEntry),
    Copy(String),
}

pub struct Panel<'a> {
    pub runtimes: &'a [RuntimeEntry],
    pub downloads: Vec<(ItemId, &'a Release, &'static str, StatusTone)>,
    pub busy: bool,
    pub error: Option<&'a String>,
    pub actions: Dispatch<Action>,
}

impl Panel<'_> {
    pub fn render(&self, panel: Div, heading: Div, actions: Div, cx: &App) -> Div {
        // A download replaces its managed entry. Count the same rows that we display.
        let installing: Vec<_> = self
            .downloads
            .iter()
            .map(|(_, release, _, _)| release.installation())
            .collect();
        let mut available = 0;
        let mut count = installing.len();
        let mut rows =
            column()
                .w_full()
                .gap(ui_length(SPACE_S4))
                .children(self.downloads.iter().map(|&(id, release, label, tone)| {
                    row()
                        .id(("java-job", id))
                        .role(Role::Row)
                        .w_full()
                        .child(
                            column()
                                .flex_1()
                                .gap(SPACE_S1)
                                .child(
                                    TEXT_H3.apply(div().child(format!("Java {}", release.major))),
                                )
                                .child(detail("java-download-label", release.label(), cx))
                                .child(status(label, tone, cx)),
                        )
                        .child(
                            Button::new("java-job-progress", tr!("查看进度"))
                                .tile()
                                .variant(ButtonVariant::Outline)
                                .on_click(self.actions.click(Action::Install(release.clone()))),
                        )
                }));

        for (identity, entry) in runtime_rows(self.runtimes, &installing) {
            available += usize::from(entry.available());
            count += 1;
            rows = rows.child(self.runtime_row(identity, entry, cx));
        }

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
                    .child(actions),
            )
            .children(self.error.map(|error| {
                status(error.clone(), StatusTone::Danger, cx)
                    .id("java-operation-error")
                    .role(Role::Alert)
            }))
            .children((count > 0).then(|| {
                rows.id("java-runtimes")
                    .role(Role::Table)
                    .aria_label(tr!("Java 运行时列表"))
            }))
            .children((count == 0 && !self.busy && self.error.is_none()).then(|| {
                TEXT_BODY.apply(muted(
                    tr!("暂无 Java 运行时。可添加自定义路径或下载 JRE。"),
                    cx,
                ))
            }))
    }

    fn runtime_row(
        &self,
        identity: Arc<Path>,
        entry: &RuntimeEntry,
        cx: &App,
    ) -> impl gpui_kit::IntoElement {
        let label = entry.label();
        let path = entry.executable.display().to_string();
        let (state, tone) = if !entry.enabled {
            (tr!("已禁用"), StatusTone::Neutral)
        } else if entry.available() {
            (tr!("可用"), StatusTone::Success)
        } else {
            (tr!("不可用"), StatusTone::Warning)
        };
        let remove = match entry.origin {
            RuntimeOrigin::Managed(_) => Some((tr!("删除运行时"), IconName::Trash)),
            RuntimeOrigin::Custom => Some((tr!("移除路径"), IconName::X)),
            RuntimeOrigin::System => None,
        };
        let verb = if entry.enabled {
            tr!("禁用")
        } else {
            tr!("启用")
        };
        let target = entry.clone();
        let controls = row()
            .flex_shrink_0()
            .gap(SPACE_S1)
            .child(
                Button::icon_only("copy-java-path", tr!("复制路径"), IconName::Copy)
                    .tile()
                    .variant(ButtonVariant::Ghost)
                    .on_click(self.actions.click(Action::Copy(path.clone()))),
            )
            .children(remove.map(|(verb, icon)| {
                Button::icon_only("remove-java-runtime", format!("{verb} - {label}"), icon)
                    .tile()
                    .variant(ButtonVariant::Ghost)
                    .state(ButtonState::disabled_if(self.busy))
                    .on_click(self.actions.click(Action::Remove(entry.clone())))
            }))
            .child(toggle(
                "toggle-java-runtime",
                format!("{verb} {label}"),
                entry.enabled,
                self.busy,
                self.actions.change(move |_| Action::Toggle(target.clone())),
            ));

        let major = entry
            .major()
            .map_or_else(|| tr!("未识别").into(), |major| format!("Java {major}"));
        let source = entry.origin.label();
        let description = match &entry.runtime {
            Some(runtime) => format!("{label} - {} - {source}", runtime.arch),
            None => format!("{label} - {source}"),
        };
        column()
            .id(identity)
            .role(Role::Row)
            .w_full()
            .gap(SPACE_S1)
            .child(
                row()
                    .w_full()
                    .justify_between()
                    .child(
                        row()
                            .min_w_0()
                            .flex_wrap()
                            .gap(SPACE_S2)
                            .child(TEXT_H3.apply(div().child(major)))
                            .child(status(state, tone, cx)),
                    )
                    .child(controls),
            )
            .child(detail("java-runtime-label", description, cx))
            .child(detail("java-runtime-path", path, cx).text_ellipsis_start())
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

// Display names can coincide across vendors, system paths and managed installations.
// Match jobs by installation key and keep each remaining control keyed by its exact path.
fn runtime_rows<'a>(
    entries: &'a [RuntimeEntry],
    installing: &'a [String],
) -> impl Iterator<Item = (Arc<Path>, &'a RuntimeEntry)> {
    entries.iter().filter_map(|entry| match &entry.origin {
        RuntimeOrigin::Managed(key) if installing.contains(key) => None,
        _ => Some((entry.executable.as_path().into(), entry)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equal_runtime_labels_keep_distinct_full_paths_during_reinstallation() {
        let tail = "a-long-installation-directory/".repeat(10);
        let key = "java-21-zulu-21.0.6";
        let entries = [
            RuntimeOrigin::Custom,
            RuntimeOrigin::System,
            RuntimeOrigin::Managed(key.into()),
            RuntimeOrigin::Managed("java-17-zulu-17.0.8".into()),
        ]
        .into_iter()
        .enumerate()
        .map(|(index, origin)| RuntimeEntry {
            executable: format!("jdk-{index}/{tail}bin/java").into(),
            origin,
            enabled: true,
            runtime: None,
        })
        .collect::<Vec<_>>();

        assert_eq!(entries[0].label(), entries[1].label());
        let jobs = [String::from(key)];
        let rows: Vec<_> = runtime_rows(&entries, &jobs).collect();
        assert_eq!(rows.len(), 3);
        for ((identity, target), index) in rows.into_iter().zip([0, 1, 3]) {
            assert_eq!(identity.as_ref(), entries[index].executable.as_path());
            assert!(std::ptr::eq(target, &entries[index]));
        }
        assert_eq!(runtime_rows(&entries, &[]).count(), 4);
    }
}
