//! Context actions are scoped to the clicked item, independent of the preview.
use super::*;
use crate::desktop::widgets::menu;
use gpui_kit::{MouseButton, WeakEntity};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Item {
    Skin(usize),
    Cape(Uuid),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Preview,
    Restore,
    Copy,
    Rename,
    Remove,
}

impl Item {
    fn name(self, form: &Form) -> Option<&str> {
        match self {
            Self::Skin(index) => Some(&form.tiles.get(index)?.name),
            Self::Cape(id) => match form.data.as_ref()? {
                Data::Offline(_) => form
                    .local_capes
                    .iter()
                    .find(|c| c.0 == id)
                    .map(|c| c.1.as_str()),
                Data::Online(w) => w
                    .capes
                    .iter()
                    .find(|c| c.id == id)
                    .map(|c| c.alias.as_str()),
            },
        }
    }

    pub(super) fn local(self, form: &Form) -> bool {
        match self {
            Self::Skin(index) => form.tiles.get(index).is_some_and(|t| t.local),
            Self::Cape(id) => {
                !form.online
                    && !skin::capes::is_builtin(id)
                    && form.local_capes.iter().any(|c| c.0 == id)
            }
        }
    }

    fn duplicate(self, form: &Form, name: &str) -> bool {
        let key = name.to_lowercase();
        match self {
            Self::Skin(index) => form
                .tiles
                .iter()
                .enumerate()
                .any(|(i, t)| i != index && t.name.to_lowercase() == key),
            Self::Cape(id) => form
                .local_capes
                .iter()
                .any(|(i, n)| *i != id && n.to_lowercase() == key),
        }
    }

    pub(super) fn preview(self, view: &mut AppShell, cx: &mut Context<AppShell>) {
        let Some(f) = view.skin_form() else { return };
        if f.busy && !f.refreshing && !(matches!(self, Self::Skin(_)) && f.saving_cape.is_some()) {
            return;
        }

        match self {
            Self::Skin(i) if i < f.tiles.len() && f.equipped_skin() != Some(i) => {
                f.preview_skin((f.pending != Some(i)).then_some(i), cx);
            }
            Self::Cape(id) if self.name(f).is_some() => {
                f.trying_cape = (f.cape != Some(id) && f.trying_cape != Some(id)).then_some(id);
                f.sync_player(cx);
                f.player.update(cx, |p, cx| p.show_back(cx));
                cx.notify();
            }
            _ => {}
        }
    }

    pub(super) fn menu(
        self,
        form: &Form,
        trigger: Button,
        button: MouseButton,
        owner: WeakEntity<AppShell>,
        _cx: &App,
    ) -> AnyElement {
        let Some(name) = self.name(form).map(str::to_owned) else {
            return trigger.into_any_element();
        };

        let header = button == MouseButton::Left;
        let (trying, equipped, id) = match self {
            Self::Skin(i) => (
                form.pending == Some(i),
                header && form.pending.is_none(),
                format!("skin-menu-{i}"),
            ),
            Self::Cape(id) => (
                form.trying_cape == Some(id),
                form.cape == Some(id),
                format!("cape-menu-{id}"),
            ),
        };
        let editable = self.local(form) && !form.editing_library && (!form.busy || form.refreshing);

        menu::attach(
            if header { format!("{id}-header") } else { id },
            trigger,
            button,
            name,
            move |popup, cx| {
                actions(editable, trying, equipped)
                    .into_iter()
                    .enumerate()
                    .map(|(i, action)| {
                        let (label, icon) = match action {
                            Action::Preview => (tr!("试穿"), IconName::Eye),
                            Action::Restore => (tr!("取消试穿"), IconName::Undo2),
                            Action::Copy => (tr!("复制名称"), IconName::Copy),
                            Action::Rename => (tr!("重命名"), IconName::Pencil),
                            Action::Remove => (tr!("移除"), IconName::Trash),
                        };
                        let owner = owner.clone();

                        menu::entry(
                            i,
                            label,
                            icon,
                            action == Action::Remove,
                            popup.clone(),
                            cx,
                            move |window, cx| {
                                let _ =
                                    owner.update(cx, |view, cx| self.run(action, view, window, cx));
                            },
                        )
                    })
                    .collect()
            },
        )
    }

    fn run(
        self,
        action: Action,
        view: &mut AppShell,
        window: &mut Window,
        cx: &mut Context<AppShell>,
    ) {
        let Some(f) = view.skin_form() else { return };
        let Some(name) = self.name(f).map(str::to_owned) else {
            return;
        };

        match action {
            Action::Preview | Action::Restore => self.preview(view, cx),
            Action::Copy => {
                cx.write_to_clipboard(ClipboardItem::new_string(name));
                view.notify_success(tr!("已复制"), cx);
            }
            Action::Rename if self.local(f) => {
                let key = f.key.clone();
                let (title, label) = match self {
                    Self::Skin(_) => (tr!("重命名皮肤"), tr!("皮肤名称")),
                    Self::Cape(_) => (tr!("重命名披风"), tr!("披风名称")),
                };
                view.prompt(
                    title,
                    label,
                    name,
                    tr!("保存"),
                    window,
                    cx,
                    move |view, value| {
                        skin::names::error(value).or_else(|| {
                            view.accounts
                                .appearance
                                .as_ref()
                                .filter(|f| self.duplicate(f, value))
                                .map(|_| tr!("库中已有同名条目。"))
                        })
                    },
                    move |view, value, _, cx| {
                        if view
                            .accounts
                            .appearance
                            .as_ref()
                            .is_some_and(|f| Arc::ptr_eq(&f.key, &key))
                        {
                            self.rename(view, value, cx);
                        }
                    },
                );
            }
            Action::Remove if self.local(f) => match self {
                Self::Skin(i) => view.remove_skin_copy(i, window, cx),
                Self::Cape(id) => view.remove_local_cape(id, window, cx),
            },
            _ => {}
        }
    }

    fn rename(self, view: &mut AppShell, name: String, cx: &mut Context<AppShell>) {
        let Some(f) = view
            .skin_form()
            .filter(|f| self.local(f) && !f.editing_library && (!f.busy || f.refreshing))
        else {
            return;
        };

        if self.name(f) == Some(name.as_str()) {
            return;
        }

        let key = f.key.clone();
        f.editing_library = true;
        let job = match self {
            Self::Skin(i) => {
                let entry = skin::library::Entry {
                    name: f.tiles[i].name.clone(),
                    skin: f.tiles[i].preview.skin.clone(),
                };

                cx.background_executor()
                    .spawn(async move { (entry.rename(&name), name) })
            }
            Self::Cape(id) => cx
                .background_executor()
                .spawn(async move { (skin::capes::rename(id, &name), name) }),
        };
        cx.spawn(async move |view, cx| {
            let (result, name) = job.await;
            let _ = view.update(cx, |view, cx| {
                let Some(f) = view.skin_form().filter(|f| Arc::ptr_eq(&key, &f.key)) else {
                    return;
                };

                f.editing_library = false;

                match result {
                    Ok(()) => {
                        match self {
                            Self::Skin(i) => f.tiles[i].name = name,
                            Self::Cape(id) => {
                                if let Some(item) = f.local_capes.iter_mut().find(|c| c.0 == id) {
                                    item.1 = name;
                                }
                            }
                        }

                        view.notify_success(tr!("已保存名称"), cx);
                    }
                    Err(e) => view.notify_error(format!("{e:#}"), cx),
                }

                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

fn actions(editable: bool, trying: bool, equipped: bool) -> Vec<Action> {
    let mut items = Vec::new();
    if !equipped {
        items.push(if trying {
            Action::Restore
        } else {
            Action::Preview
        });
    }

    items.push(Action::Copy);

    if editable {
        items.push(Action::Rename);

        if !equipped {
            items.push(Action::Remove);
        }
    }

    items
}

#[cfg(test)]
mod tests {
    use super::{Action::*, actions};

    #[test]
    fn menu_protects_builtins_official_capes_and_worn_items() {
        assert_eq!(actions(false, false, false), [Preview, Copy]);
        assert_eq!(actions(false, true, false), [Restore, Copy]);
        assert_eq!(actions(false, false, true), [Copy]);
        assert_eq!(actions(true, false, true), [Copy, Rename]);
        assert_eq!(actions(true, true, false), [Restore, Copy, Rename, Remove]);
    }
}
