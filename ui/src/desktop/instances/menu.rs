use super::*;
use crate::desktop::widgets::menu;
use gpui_kit::{AnyElement, MouseButton, WeakEntity};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Launch,
    Details,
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
        if !home {
            actions.push(Action::Home);
        }

        actions.extend([Action::Copy, Action::Delete]);
    }

    actions
}

impl AppShell {
    pub(in crate::desktop) fn instance_menu(
        &self,
        instance: &Instance,
        trigger: Button,
        owner: WeakEntity<Self>,
    ) -> AnyElement {
        let id = instance.id;
        let title = instance.name.clone();

        menu::attach(
            ("instance-menu", id),
            trigger,
            MouseButton::Right,
            title,
            move |popup, cx| {
                let Some(shell) = owner.upgrade() else {
                    return vec![];
                };

                let view = shell.read(cx);

                let Some(item) = view.library.instance(id) else {
                    return vec![];
                };

                actions(
                    item.directory.is_some(),
                    view.library.home == Some(id),
                    view.instance_busy(id),
                    view.launch_blocked(id),
                )
                .into_iter()
                .enumerate()
                .map(|(i, action)| {
                    let (label, glyph) = match action {
                        Action::Launch => (tr!("启动游戏"), IconName::Play),
                        Action::Details => (tr!("查看详情"), IconName::Info),
                        Action::Home => (tr!("在首页使用"), IconName::House),
                        Action::Copy => (tr!("复制实例"), IconName::Copy),
                        Action::Delete => (tr!("删除实例"), IconName::Trash),
                    };
                    let owner = owner.clone();

                    menu::entry(
                        i,
                        label,
                        glyph,
                        action == Action::Delete,
                        popup.clone(),
                        cx,
                        move |window, cx| {
                            let _ = owner.update(cx, |view, cx| {
                                let Some(item) = view.library.instance(id) else {
                                    return;
                                };

                                if action != Action::Details
                                    && (item.directory.is_none() || view.instance_busy(id))
                                {
                                    return;
                                }

                                match action {
                                    Action::Launch => {
                                        view.launch_from(id, view.route, None, window, cx)
                                    }
                                    Action::Details => view.open_detail(id, window, cx),
                                    Action::Home => view.select_home_instance(id, cx),
                                    Action::Copy => view.choose_instance_copy(id, window, cx),
                                    Action::Delete => view.confirm_remove_instance(id, window, cx),
                                }
                            });
                        },
                    )
                })
                .collect()
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Action::*, actions};

    #[test]
    fn instance_menu_matches_available_operations() {
        assert_eq!(
            actions(true, false, false, false),
            [Launch, Details, Home, Copy, Delete]
        );
        assert_eq!(actions(true, true, false, true), [Details, Copy, Delete]);
        assert_eq!(actions(false, false, false, false), [Details]);
        assert_eq!(actions(true, false, true, true), [Details]);
    }
}
