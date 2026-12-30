use std::{path::Path, sync::Arc};

use bamboo_ui_java::{Installed, Job, Record, Removal};
use gpui_kit::{ClipboardItem, Context, Div, FocusHandle, ParentElement as _, Styled as _, Window};

use crate::{
    design_system::{Button, ButtonVariant, IconName, tokens::SPACE_S2},
    minecraft::java::{self, RuntimeOrigin},
};

pub(super) use crate::minecraft::java::RuntimeEntry;

use super::{
    super::{app_shell::AppShell, model::ItemId, widgets::row},
    JavaSettings, dialogs,
};

#[derive(Clone)]
pub(super) enum Action {
    Progress(ItemId),
    Toggle(RuntimeEntry),
    Remove(RuntimeEntry),
    Copy(String),
}

pub(super) enum Activity {
    Check,
    Update,
}

impl Activity {
    pub(super) fn label(&self) -> &'static str {
        match self {
            Self::Check => tr!("正在检查本机 Java…"),
            Self::Update => tr!("正在更新 Java 运行时…"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::desktop) enum JavaButton {
    AddPath,
    Download,
}

pub(super) struct State {
    scanned: bool,
    add_focus: FocusHandle,
    download_focus: FocusHandle,
    pub(super) path_dialog: Option<dialogs::PathDialog>,
    pub(super) download_dialog: Option<dialogs::DownloadDialog>,
}

impl State {
    pub(super) fn new(cx: &Context<AppShell>) -> Self {
        Self {
            scanned: false,
            add_focus: cx.focus_handle(),
            download_focus: cx.focus_handle(),
            path_dialog: None,
            download_dialog: None,
        }
    }
}

pub(super) fn discover() -> anyhow::Result<Vec<RuntimeEntry>> {
    java::discover()
}

impl JavaSettings {
    pub(in crate::desktop) fn button_focus(&self, button: JavaButton) -> &FocusHandle {
        match button {
            JavaButton::AddPath => &self.platform.add_focus,
            JavaButton::Download => &self.platform.download_focus,
        }
    }

    pub(in crate::desktop) fn has_dialog(&self) -> bool {
        self.platform.path_dialog.is_some() || self.platform.download_dialog.is_some()
    }

    pub(in crate::desktop) fn needs_scan(&self) -> bool {
        !self.platform.scanned && self.work.is_none()
    }

    pub(in crate::desktop) fn runtimes(&self) -> &[RuntimeEntry] {
        &self.runtimes
    }
}

impl AppShell {
    pub(super) fn on_java_scan_complete(
        &mut self,
        scanned: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if scanned {
            self.java_settings.platform.scanned = true;
        }

        self.sync_game_java(window, cx);
    }

    pub(super) fn java_panel_actions(&self, cx: &Context<Self>) -> Option<Div> {
        Some(
            row()
                .flex_wrap()
                .gap(SPACE_S2)
                .child(
                    Button::labeled_icon("add-java-path", tr!("添加自定义路径"), IconName::Plus)
                        .tile()
                        .variant(ButtonVariant::Outline)
                        .track_focus(self.java_settings.button_focus(JavaButton::AddPath))
                        .on_click(cx.listener(|view, _, window, cx| {
                            view.open_java_path(window, cx);
                        })),
                )
                .child(
                    Button::labeled_icon("download-jre", tr!("下载 JRE"), IconName::Download)
                        .tile()
                        .variant(ButtonVariant::Primary)
                        .track_focus(self.java_settings.button_focus(JavaButton::Download))
                        .on_click(cx.listener(|view, _, window, cx| {
                            view.open_jre_picker(window, cx);
                        })),
                ),
        )
    }

    pub(super) fn java_action(
        &mut self,
        action: Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            Action::Progress(id) => self.open_java_progress(id, window, cx),
            Action::Copy(path) => {
                cx.write_to_clipboard(ClipboardItem::new_string(path));
                self.notify_success(tr!("已复制"), cx);
            }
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
                view.java_settings.platform.add_focus.focus(window, cx);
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

    pub(super) fn java_records(&self) -> Vec<Record<Action>> {
        // Replace a managed runtime with its job until the new install is complete.
        let mut installing = Vec::new();
        let mut rows = Vec::new();

        for (id, release, state, tone) in self.java_downloads() {
            installing.push(release.installation());
            rows.push(Record::installing(
                ("java-job", id),
                release.major,
                release.label(),
                Job {
                    state,
                    tone,
                    progress: Action::Progress(id),
                },
            ));
        }

        for (identity, entry) in runtime_rows(&self.java_settings.runtimes, &installing) {
            let label = entry.label();
            let path = entry.executable.display().to_string();
            let source = entry.origin.label();
            let description = match &entry.runtime {
                Some(runtime) => format!("{label} - {} - {source}", runtime.arch),
                None => format!("{label} - {source}"),
            };
            let remove = match entry.origin {
                RuntimeOrigin::Managed(_) => Some(Removal::Delete),
                RuntimeOrigin::Custom => Some(Removal::Forget),
                RuntimeOrigin::System => None,
            };

            rows.push(Record::installed(Installed {
                id: identity.into(),
                major: entry.major(),
                label,
                description,
                copy: Action::Copy(path.clone()),
                path,
                enabled: entry.enabled,
                available: entry.available(),
                toggle: Action::Toggle(entry.clone()),
                remove: remove.map(|kind| (kind, Action::Remove(entry.clone()))),
            }));
        }

        rows
    }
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
