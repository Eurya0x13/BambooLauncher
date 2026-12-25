use super::*;
use crate::desktop::widgets::menu;
use gpui_kit::{AnyElement, MouseButton, WeakEntity};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Launch,
    Details,
    Landscape,
    Logs,
    Advanced,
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

impl AppShell {
    pub(super) fn instance_actions(
        &self,
        instance: &Instance,
        trigger: Button,
        owner: WeakEntity<Self>,
        button: MouseButton,
    ) -> AnyElement {
        let id = instance.id;
        let key = if button == MouseButton::Left {
            "instance-overflow-menu"
        } else {
            "instance-menu"
        };
        let title = instance.name.clone();

        menu::attach((key, id), trigger, button, title, move |popup, cx| {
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
            if button == MouseButton::Left {
                options.insert(0, Action::Logs);
                options.insert(1, Action::Advanced);
            }
            if view.appearance.staged && !cfg!(target_os = "android") {
                options.retain(|action| !matches!(action, Action::Launch | Action::Details));
            }
            #[cfg(target_os = "android")]
            if view.route == Route::Detail(id) {
                options.retain(|action| !matches!(action, Action::Launch | Action::Logs));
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
                        #[cfg(target_os = "android")]
                        Action::Details if view.route == Route::Detail(id) => {
                            (tr!("概览"), IconName::Info)
                        }
                        Action::Details => (tr!("查看详情"), IconName::Info),
                        Action::Edit => (tr!("编辑实例"), IconName::Pencil),
                        Action::Favorite => (
                            if tags.is_some_and(|tags| tags.favorite) {
                                tr!("取消收藏")
                            } else {
                                tr!("收藏")
                            },
                            IconName::Star,
                        ),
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
                                    && action == Action::Edit
                                    && !cfg!(target_os = "android")),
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
                                        | Action::Landscape
                                        | Action::Logs
                                        | Action::Advanced
                                ) && (view.instance_busy(id)
                                    || item.directory.is_none()
                                        && !(cfg!(target_os = "android")
                                            && action == Action::Delete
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
                                    #[cfg(target_os = "android")]
                                    Action::Details if view.route == Route::Detail(id) => {
                                        view.set_detail_tab(DetailTab::Overview, window, cx)
                                    }
                                    Action::Details => view.open_detail(id, window, cx),
                                    #[cfg(target_os = "android")]
                                    Action::Edit if view.route == Route::Detail(id) => {
                                        view.set_detail_tab(DetailTab::Settings, window, cx);
                                        reset_scroll(&view.detail.scroll);
                                        if let Some(form) = view.detail.settings.get(&id) {
                                            form.name.focus_handle(cx).focus(window, cx);
                                        }
                                    }
                                    Action::Edit => view.compose_home(Some(id), window, cx),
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
                                    Action::Home => view.select_home_instance(id, cx),
                                    Action::Copy => view.choose_instance_copy(id, window, cx),
                                    Action::Delete => view.confirm_remove_instance(id, window, cx),
                                }
                            });
                        },
                    )
                })
                .collect()
        })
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
