//! Context operations always resolve the pressed record, never the batch selection.
use super::*;
use crate::desktop::widgets::menu;
use gpui_kit::{AnyElement, ClipboardItem, MouseButton};
use mods::ModAction;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy)]
pub(super) enum Target {
    Mod(ItemId),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Command {
    Project,
    Enable,
    Disable,
    Update,
    CopyName,
    File,
    Remove,
}

pub(super) fn file_label() -> &'static str {
    if cfg!(target_os = "android") {
        tr!("复制路径")
    } else {
        tr!("定位文件")
    }
}

pub(super) fn show_file(path: &Path, view: &mut AppShell, cx: &mut Context<AppShell>) {
    if cfg!(target_os = "android") {
        cx.write_to_clipboard(ClipboardItem::new_string(
            path.to_string_lossy().into_owned(),
        ));
        view.notify_success(tr!("已复制"), cx);
    } else {
        cx.reveal_path(path);
    }
}

impl Command {
    fn label(self) -> (&'static str, IconName) {
        match self {
            Self::Project => (tr!("打开项目页"), IconName::Info),
            Self::Enable => (tr!("启用"), IconName::Check),
            Self::Disable => (tr!("停用"), IconName::CircleX),
            Self::Update => (tr!("更新"), IconName::RefreshCw),
            Self::CopyName => (tr!("复制名称"), IconName::Copy),
            Self::File => (
                file_label(),
                if cfg!(target_os = "android") {
                    IconName::Copy
                } else {
                    IconName::FolderOpen
                },
            ),
            Self::Remove => (tr!("移除"), IconName::Trash),
        }
    }
}

impl Target {
    pub(super) fn wrap(
        self,
        instance: ItemId,
        name: &str,
        row: impl IntoElement + 'static,
        cx: &Context<AppShell>,
    ) -> AnyElement {
        let key = match self {
            Self::Mod(id) => ("mod-menu", id),
        };
        let owner = cx.weak_entity();
        menu::attach(
            key,
            row,
            MouseButton::Right,
            name.to_owned(),
            move |popup, cx| {
                let Some(shell) = owner.upgrade() else {
                    return vec![];
                };
                let view = shell.read(cx);
                let Some(item) = view.library.instance(instance) else {
                    return vec![];
                };
                self.commands(item, view.instance_busy(instance))
                    .into_iter()
                    .enumerate()
                    .map(|(i, action)| {
                        let (label, icon) = action.label();
                        let owner = owner.clone();
                        menu::entry(
                            i,
                            label,
                            icon,
                            action == Command::Remove,
                            popup.clone(),
                            cx,
                            move |window, cx| {
                                let _ = owner.update(cx, |view, cx| {
                                    self.run(instance, action, view, window, cx)
                                });
                            },
                        )
                    })
                    .collect()
            },
        )
    }

    fn commands(self, instance: &Instance, busy: bool) -> Vec<Command> {
        use Command::*;
        let mut actions = vec![];
        let writable = !busy && instance.content_directory().is_some();
        match self {
            Self::Mod(id) => {
                let Some(item) = instance.mods.iter().find(|m| m.id == id) else {
                    return actions;
                };
                if !matches!(
                    instance.mod_updates.results.get(&item.record.filename),
                    Some(crate::desktop::model::ModCheckResult::Unidentified)
                ) || item.record.project_url(None).is_some()
                {
                    actions.push(Project);
                }
                if writable {
                    actions.push(if item.enabled { Disable } else { Enable });
                    if instance.mod_updates.available(item).is_some() {
                        actions.push(Update);
                    }
                }
            }
        }
        actions.push(CopyName);
        if instance.content_directory().is_some() {
            actions.push(File);
        }
        if writable {
            actions.push(Remove);
        }
        actions
    }

    fn run(
        self,
        id: ItemId,
        command: Command,
        view: &mut AppShell,
        window: &mut Window,
        cx: &mut Context<AppShell>,
    ) {
        use Command::*;
        let Some(instance) = view.library.instance(id) else {
            return;
        };
        if !self
            .commands(instance, view.instance_busy(id))
            .contains(&command)
        {
            return;
        }
        let (name, relative) = match self {
            Self::Mod(mid) => {
                let Some(item) = instance.mods.iter().find(|m| m.id == mid) else {
                    return;
                };
                let filename = &item.record.filename;
                let file = if item.enabled {
                    filename.clone()
                } else {
                    format!("{filename}.disabled")
                };
                (&item.record.name, PathBuf::from("mods").join(file))
            }
        };
        match (self, command) {
            (_, CopyName) => {
                cx.write_to_clipboard(ClipboardItem::new_string(name.clone()));
                view.notify_success(tr!("已复制"), cx);
            }
            (_, File) => {
                if let Some(dir) = instance.content_directory() {
                    show_file(&dir.join("game").join(relative), view, cx);
                }
            }
            (Self::Mod(mid), Project) => view.open_mod_project(id, mid, cx),
            (Self::Mod(mid), action) => {
                let kind = match action {
                    Enable => ModAction::Enable,
                    Disable => ModAction::Disable,
                    Update => ModAction::Update,
                    Remove => ModAction::Remove,
                    _ => return,
                };
                view.apply_mod_action(id, kind, Some(mid), window, cx);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Command::*, *};
    use crate::desktop::model::InstalledMod;
    use crate::minecraft::modrinth::ModRecord;

    #[test]
    fn mod_actions_follow_the_target_state_and_instance_lock() {
        let mut instance = Instance::new(1, "Test".into(), "1.21".into(), Loader::Fabric, None);
        instance.directory = Some("test".into());
        instance.mods.push(InstalledMod {
            id: 42,
            record: ModRecord::local("test.jar"),
            enabled: true,
        });
        let target = Target::Mod(42);
        assert_eq!(
            target.commands(&instance, false),
            [Project, Disable, CopyName, File, Remove]
        );
        instance.mods[0].enabled = false;
        assert_eq!(
            target.commands(&instance, false),
            [Project, Enable, CopyName, File, Remove]
        );
        assert_eq!(target.commands(&instance, true), [Project, CopyName, File]);
        instance.mods.clear();
        assert!(target.commands(&instance, false).is_empty());
    }
}
