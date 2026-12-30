use super::*;
use crate::desktop::widgets::menu;
use gpui_kit::{AnyElement, Pixels, Size, WeakEntity};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Launch,
    Details,
    Landscape,
    Logs,
    Advanced,
    Folder,
    Favorite,
    Pin,
    Edit,
    Home,
    Copy,
    Delete,
}

fn actions(ready: bool, home: bool, busy: bool, blocked: bool) -> Vec<Action> {
    let mut actions = vec![];
    if ready && !blocked && !busy {
        actions.push(Action::Launch);
    }

    actions.push(Action::Details);

    if ready && !busy {
        actions.extend([Action::Favorite, Action::Pin, Action::Edit]);
        if !home {
            actions.push(Action::Home);
        }

        actions.extend([Action::Copy, Action::Delete]);
    }

    actions
}

pub(super) enum Trigger {
    Overflow(gpui_kit::Pixels),
    Group {
        button: Button,
        bounds: Size<Pixels>,
        collapsed: bool,
    },
    Card(Button),
}

impl AppShell {
    pub(super) fn instance_actions(
        &self,
        instance: &Instance,
        trigger: Trigger,
        owner: WeakEntity<Self>,
    ) -> AnyElement {
        let id = instance.id;
        let explicit = !matches!(trigger, Trigger::Card(_));
        let collapsed = matches!(
            trigger,
            Trigger::Group {
                collapsed: true,
                ..
            }
        );
        let key = if explicit {
            "instance-overflow-menu"
        } else {
            "instance-menu"
        };
        let title = instance.name.clone();

        let entries = move |popup: WeakEntity<_>, cx: &App| {
            let Some(shell) = owner.upgrade() else {
                return vec![];
            };

            let view = shell.read(cx);

            let Some(item) = view.library.instance(id) else {
                return vec![];
            };

            let tags = view
                .instance_list
                .organizer
                .entries
                .get(&id)
                .map(|e| &e.tags);
            let mut options = actions(
                item.directory.is_some(),
                view.library.home == Some(id),
                view.instance_busy(id),
                view.launch_blocked(id),
            );
            if view.route == Route::Instances {
                options.insert(0, Action::Landscape);
            }

            // The page itself already shows both.
            if explicit {
                options.insert(0, Action::Logs);
                options.insert(1, Action::Advanced);
            }
            if view.route == Route::Detail(id) {
                options.retain(|action| !matches!(action, Action::Launch | Action::Details));
                if view.appearance.compact {
                    options.retain(|action| *action != Action::Logs);
                }
                if collapsed && item.content_directory().is_some() {
                    options.insert(0, Action::Folder);
                }
                if item.directory.is_none() && !view.instance_busy(id) {
                    options.push(Action::Delete);
                }
            }

            options
                .into_iter()
                .enumerate()
                .map(|(i, action)| {
                    let (label, glyph) = match action {
                        Action::Launch => (tr!("启动游戏"), IconName::Play),
                        Action::Landscape => (tr!("查看地景"), IconName::Maximize),
                        Action::Logs => (tr!("启动日志"), IconName::ScrollText),
                        Action::Advanced => (tr!("高级游戏设置"), IconName::Settings),
                        Action::Details => (tr!("查看详情"), IconName::Info),
                        Action::Folder => (super::strip::folder_label(), management::path_icon()),
                        Action::Edit => (tr!("编辑实例"), IconName::Pencil),
                        Action::Favorite => {
                            let starred = tags.is_some_and(|tags| tags.favorite);
                            let label = if starred {
                                tr!("取消收藏")
                            } else {
                                tr!("收藏")
                            };
                            (label, bamboo_ui_widgets::action::favorite_icon(starred))
                        }
                        Action::Pin => (
                            if tags.is_some_and(|tags| tags.pinned) {
                                tr!("取消置顶")
                            } else {
                                tr!("置顶")
                            },
                            IconName::Pin,
                        ),
                        Action::Home => (tr!("在首页使用"), IconName::House),
                        Action::Copy => (tr!("复制实例"), IconName::Copy),
                        Action::Delete => (tr!("删除实例"), IconName::Trash),
                    };
                    let owner = owner.clone();

                    let danger = action == Action::Delete;
                    menu::item(
                        i,
                        label.into(),
                        menu::Kind::Action {
                            glyph,
                            detail: None,
                            danger,
                            divider: danger
                                || (i > 0
                                    && action == Action::Favorite
                                    && !view.appearance.compact),
                        },
                        popup.clone(),
                        cx,
                        move |window, cx| {
                            let _ = owner.update(cx, |view, cx| {
                                let Some(item) = view.library.instance(id) else {
                                    return;
                                };

                                if !matches!(
                                    action,
                                    Action::Details
                                        | Action::Folder
                                        | Action::Landscape
                                        | Action::Logs
                                        | Action::Advanced
                                ) && (view.instance_busy(id)
                                    || item.directory.is_none()
                                        && !(action == Action::Delete
                                            && view.route == Route::Detail(id)))
                                {
                                    return;
                                }

                                match action {
                                    Action::Launch => {
                                        view.launch_from(id, view.route, None, window, cx)
                                    }
                                    Action::Landscape => view.inspect_landscape(id, window, cx),
                                    Action::Logs | Action::Advanced => {
                                        let tab = if action == Action::Logs {
                                            DetailTab::Logs
                                        } else {
                                            DetailTab::Settings
                                        };

                                        if view.route == Route::Detail(id) {
                                            view.set_detail_tab(tab, window, cx);
                                        } else {
                                            view.show_detail(id, view.route, tab, window, cx);
                                        }

                                        if action == Action::Advanced
                                            && let Some(form) = view.detail.settings.get(&id)
                                        {
                                            form.game.ui.update(cx, |ui, _| {
                                                ui.graphics_open = true;
                                            });
                                            cx.notify();
                                        }
                                    }
                                    Action::Details => view.open_detail(id, window, cx),
                                    Action::Folder => view.open_game_folder(id, cx),
                                    Action::Edit
                                        if view.appearance.compact
                                            && view.route == Route::Detail(id) =>
                                    {
                                        view.set_detail_tab(DetailTab::Settings, window, cx);
                                        reset_scroll(&view.detail.scroll);
                                        if let Some(form) = view.detail.settings.get(&id) {
                                            form.name.focus_handle(cx).focus(window, cx);
                                        }
                                    }
                                    Action::Edit => view.compose_home(id, window, cx),
                                    Action::Favorite | Action::Pin => {
                                        let org = &view.instance_list.organizer;
                                        let Some(entry) = org.entries.get(&id) else {
                                            return;
                                        };

                                        let mut tags = entry.tags.clone();
                                        if action == Action::Favorite {
                                            tags.favorite = !tags.favorite;
                                        } else {
                                            tags.pinned = !tags.pinned;
                                        }

                                        view.write_instance_tags(id, tags, window, cx);
                                    }
                                    Action::Home if view.route == Route::Instances => {
                                        view.pick_library_instance(id, cx);
                                    }
                                    Action::Home => view.select_home_instance(id, cx),
                                    Action::Copy => view.choose_instance_copy(id, window, cx),
                                    Action::Delete => view.confirm_remove_instance(id, window, cx),
                                }
                            });
                        },
                    )
                })
                .collect()
        };

        // Installed cards reserve a primary hold for batch selection. Their
        // secondary button and explicit overflow trigger still open this menu.
        match trigger {
            Trigger::Overflow(side) => {
                menu::sized_icon_dropdown((key, id), title, IconName::Ellipsis, side, entries)
            }
            Trigger::Card(body) if instance.directory.is_some() => {
                menu::attach_right_click((key, id), body, title, entries)
            }
            Trigger::Card(body) => menu::attach_context((key, id), body, title, entries),
            Trigger::Group { button, bounds, .. } => {
                menu::grouped_dropdown((key, id), button, bounds, title, entries)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Action::*, actions};

    #[test]
    fn instance_menu_matches_available_operations() {
        assert_eq!(
            actions(true, false, false, false),
            [Launch, Details, Favorite, Pin, Edit, Home, Copy, Delete]
        );
        assert_eq!(
            actions(true, true, false, true),
            [Details, Favorite, Pin, Edit, Copy, Delete]
        );
        assert_eq!(actions(false, false, false, false), [Details]);
        assert_eq!(actions(true, false, true, true), [Details]);
    }
}
