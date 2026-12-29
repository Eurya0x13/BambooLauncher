//! Context operations always resolve the pressed record, never the batch selection.
use super::*;
use crate::desktop::widgets::menu;
use gpui_kit::{AnyElement, ClipboardItem, MouseButton};
use mods::{ModAction, ModRequest};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy)]
pub(super) enum Target {
    Mod(ItemId),
    Asset(ItemId),
    World(ItemId),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Command {
    Project,
    Enable,
    Disable,
    Update,
    CopyName,
    File,
    Packs,
    Backup,
    Rename,
    Remove,
}

// A sandboxed file manager cannot reveal the launcher's private paths.
pub(super) const COPY_PATH_ONLY: bool = cfg!(target_os = "android");
pub(super) fn path_icon() -> IconName {
    if COPY_PATH_ONLY {
        IconName::Copy
    } else {
        IconName::FolderOpen
    }
}
pub(super) fn file_label() -> &'static str {
    if COPY_PATH_ONLY {
        tr!("复制路径")
    } else {
        tr!("定位文件")
    }
}

pub(super) fn show_file(path: &Path, view: &mut AppShell, cx: &mut Context<AppShell>) {
    if COPY_PATH_ONLY {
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
            Self::File => (file_label(), path_icon()),
            Self::Packs => (tr!("查看数据包"), IconName::Package),
            Self::Backup => (tr!("备份"), IconName::ArchiveRestore),
            Self::Rename => (tr!("重命名"), IconName::Pencil),
            Self::Remove => (tr!("移除"), IconName::Trash),
        }
    }
}

impl Target {
    pub(super) fn reveal(
        self,
        instance: ItemId,
        view: &mut AppShell,
        window: &mut Window,
        cx: &mut Context<AppShell>,
    ) {
        self.run(instance, Command::File, view, window, cx);
    }

    pub(super) fn wrap(
        self,
        instance: ItemId,
        name: &str,
        row: impl IntoElement + 'static,
        cx: &Context<AppShell>,
    ) -> AnyElement {
        let key = match self {
            Self::Mod(id) => ("mod-menu", id),
            Self::Asset(id) => ("asset-menu", id),
            Self::World(id) => ("world-menu", id),
        };
        menu::attach_context(key, row, name.to_owned(), self.entries(instance, cx))
    }

    /// The same commands behind a visible button.
    pub(super) fn overflow(
        self,
        instance: ItemId,
        name: &str,
        trigger: Button,
        cx: &Context<AppShell>,
    ) -> AnyElement {
        let key = match self {
            Self::Mod(id) => ("mod-overflow", id),
            Self::Asset(id) => ("asset-overflow", id),
            Self::World(id) => ("world-overflow", id),
        };
        menu::attach(
            key,
            trigger,
            MouseButton::Left,
            name.to_owned(),
            self.entries(instance, cx),
        )
    }

    fn entries(
        self,
        instance: ItemId,
        cx: &Context<AppShell>,
    ) -> impl FnOnce(menu::Handle, &gpui_kit::App) -> Vec<menu::Item> + use<> {
        let owner = cx.weak_entity();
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

                    let danger = action == Command::Remove;
                    let files = i != 0 && action == Command::CopyName;
                    menu::item(
                        i,
                        label.into(),
                        menu::Kind::Action {
                            glyph: icon,
                            detail: None,
                            danger,
                            divider: danger || (!view.appearance.compact && files),
                        },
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
        }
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
            Self::World(_) => {
                actions.push(Packs);

                if writable {
                    actions.extend([Backup, Rename]);
                }
            }
            Self::Asset(_) => {}
        }

        actions.push(CopyName);

        if instance.content_directory().is_some() {
            actions.push(File);
        }

        if writable && !matches!(self, Self::World(_)) {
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
            Self::World(wid) => {
                let Some(item) = instance.worlds.iter().find(|w| w.id == wid) else {
                    return;
                };

                if command == Backup {
                    let action =
                        crate::minecraft::world::backup::Action::Save(item.record.folder.clone());
                    return view.run_backup(id, action, window, cx);
                }

                (
                    &item.record.name,
                    PathBuf::from("saves").join(&item.record.folder),
                )
            }
            Self::Asset(aid) => {
                let Some(item) = instance.assets.iter().find(|a| a.id == aid) else {
                    return;
                };

                let record = &item.record;
                let owner = record
                    .world
                    .as_ref()
                    .map(|w| PathBuf::from("saves").join(w))
                    .unwrap_or_default();

                (
                    &record.name,
                    owner.join(record.folder.name()).join(&record.filename),
                )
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
                view.apply_mod_action(id, ModRequest::One(kind, mid), window, cx);
            }
            (Self::Asset(aid), Remove) => view.remove_content(id, aid, window, cx),
            (Self::World(wid), Packs) => {
                view.set_content_kind(ResourceKind::Data, Some(wid), window, cx)
            }
            (Self::World(wid), Rename) => view.rename_world(id, wid, window, cx),
            _ => {}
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

    #[test]
    fn worlds_have_backup_without_removal_and_busy_content_is_read_only() {
        let mut instance = Instance::new(1, "Test".into(), "1.21".into(), Loader::Vanilla, None);
        instance.directory = Some("test".into());
        assert_eq!(
            Target::World(2).commands(&instance, false),
            [Packs, Backup, Rename, CopyName, File]
        );
        assert_eq!(
            Target::World(2).commands(&instance, true),
            [Packs, CopyName, File]
        );
        assert_eq!(
            Target::Asset(3).commands(&instance, false),
            [CopyName, File, Remove]
        );
        assert_eq!(Target::Asset(3).commands(&instance, true), [CopyName, File]);
    }
}
