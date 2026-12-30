//! Home menus keep the full destination box for hit testing and positioning.
//! Only the paper and ink inside that box move, including when opening upwards.
use super::tasks::{Target, Task};
use super::*;
use crate::desktop::launch::Overrides;
use gpui_kit::{Anchor, ElementId, WeakEntity, base::PopoverState};

#[derive(Clone, Copy)]
pub(super) enum Menu {
    Launch(ItemId, f32),
    Instance(ItemId),
    Import,
    Tasks,
}

#[derive(Clone, Copy, PartialEq)]
enum Action {
    Start(ItemId),
    Safe(ItemId),
    Detail(ItemId),
    Edit(ItemId),
    Duplicate(ItemId),
    Remove(ItemId),
    Import(bool),
    Launch(ItemId),
    Download(ItemId),
}

impl Action {
    fn run(self, view: &mut AppShell, window: &mut Window, cx: &mut Context<AppShell>) {
        match self {
            Self::Start(id) if !view.launch_state(id).1 => {
                view.launch_from(id, view.route, None, window, cx)
            }
            Self::Safe(id) if !view.launch_state(id).1 => view.launch_configured(
                id,
                view.route,
                Overrides {
                    exclusions: Some(Default::default()),
                    ..Default::default()
                },
                window,
                cx,
            ),
            Self::Detail(id) => view.open_home_detail(id, window, cx),
            Self::Edit(id) if !view.instance_busy(id) => view.compose_home(id, window, cx),
            Self::Duplicate(id) if !view.instance_busy(id) => {
                view.choose_instance_copy(id, window, cx)
            }
            Self::Remove(id) if !view.instance_busy(id) => {
                view.confirm_remove_instance(id, window, cx)
            }
            Self::Launch(id) => view.navigate(Route::Launch(id), window, cx),
            Self::Download(id) => view.open_download(id, window, cx),
            Self::Import(directory) => view.pick_instance_source(directory, window, cx),
            _ => {}
        }
    }
}

struct Entry {
    label: SharedString,
    detail: Option<String>,
    glyph: IconName,
    action: Action,
    divider: bool,
}

struct Panel {
    width: f32,
    entries: Vec<Entry>,
    owner: WeakEntity<AppShell>,
}

impl Panel {
    fn add(&mut self, label: &'static str, glyph: IconName, action: Action, divider: bool) {
        self.entries.push(Entry {
            label: label.into(),
            detail: None,
            glyph,
            action,
            divider,
        });
    }

    fn add_task(&mut self, task: Task) {
        self.entries.push(Entry {
            label: task.title.into(),
            detail: Some(task.state),
            glyph: task.glyph,
            action: match task.target {
                Target::Launch(id) => Action::Launch(id),
                Target::Download(id) => Action::Download(id),
            },
            divider: false,
        });
    }

    fn build(kind: Menu, view: &AppShell, cx: &Context<AppShell>) -> Self {
        use Action::*;
        let mut panel = Panel {
            width: menu::PANEL_WIDTH,
            entries: vec![],
            owner: cx.weak_entity(),
        };

        match kind {
            Menu::Launch(id, width) => {
                panel.width = width;
                panel.add(tr!("正常启动"), IconName::Play, Start(id), false);
                panel.add(tr!("安全启动"), IconName::ShieldCheck, Safe(id), false);
                if view.route != Route::Detail(id) {
                    panel.add(tr!("实例详情"), IconName::ArrowUpRight, Detail(id), true);
                }
            }
            Menu::Instance(id) => {
                if view.library.instance(id).is_none() {
                    return panel;
                }
                let ready = !view.instance_busy(id);
                if ready && !view.launch_blocked(id) {
                    panel.add(tr!("启动游戏"), IconName::Play, Start(id), false);
                }
                panel.add(tr!("实例详情"), IconName::ArrowUpRight, Detail(id), false);
                if ready {
                    panel.add(tr!("编辑实例"), IconName::Pencil, Edit(id), true);
                    panel.add(tr!("复制实例"), IconName::Copy, Duplicate(id), false);
                    panel.add(tr!("移除实例"), IconName::Trash, Remove(id), true);
                }
            }
            Menu::Tasks => {
                panel.width = 316.;
                for task in view.tasks() {
                    panel.add_task(task);
                }
            }
            Menu::Import => {
                panel.add(tr!("导入实例"), IconName::Package, Import(true), false);
                panel.add(tr!("导入整合包"), IconName::Layers2, Import(false), false);
            }
        }

        panel
    }

    fn actions(self, state: WeakEntity<PopoverState>, cx: &App) -> menu::Panel {
        let entries = self
            .entries
            .into_iter()
            .enumerate()
            .map(|(i, item)| {
                let owner = self.owner.clone();
                let action = item.action;
                let danger = matches!(action, Action::Remove(_));

                menu::item(
                    i,
                    item.label,
                    menu::Kind::Action {
                        glyph: item.glyph,
                        detail: item.detail,
                        danger,
                        divider: item.divider,
                    },
                    state.clone(),
                    cx,
                    move |window, cx| {
                        let _ = owner.update(cx, |view, cx| action.run(view, window, cx));
                    },
                )
            })
            .collect();

        menu::Panel {
            width: self.width,
            entries,
        }
    }
}

impl AppShell {
    pub(super) fn home_more(&self, item: ItemId, cx: &Context<Self>) -> AnyElement {
        let panel = Panel::build(Menu::Instance(item), self, cx);
        menu::sized_icon_dropdown(
            ("instance-more", item),
            tr!("更多操作"),
            IconName::Ellipsis,
            BUTTON_SMALL,
            move |state, cx| panel.actions(state, cx).entries,
        )
    }

    pub(super) fn dropdown(
        &self,
        id: impl Into<ElementId>,
        kind: Menu,
        trigger: impl FnOnce(bool) -> Button + 'static,
        cx: &Context<Self>,
    ) -> AnyElement {
        let panel = Panel::build(kind, self, cx);
        let opens_above = matches!(self.route, Route::Instances | Route::Detail(_))
            && matches!(kind, Menu::Launch(..));
        let anchor = if matches!(kind, Menu::Tasks) {
            Anchor::BottomLeft
        } else if opens_above {
            Anchor::BottomRight
        } else {
            Anchor::TopRight
        };

        menu::anchored_panel(
            id,
            anchor,
            move |open| trigger(open).into_any_element(),
            None,
            move |state, cx| panel.actions(state, cx),
        )
    }

    pub(super) fn home_context(
        &self,
        id: ItemId,
        trigger: Button,
        cx: &Context<Self>,
    ) -> AnyElement {
        let panel = Panel::build(Menu::Instance(id), self, cx);
        menu::pointer(("home-context", id), trigger, move |state, cx| {
            panel.actions(state, cx)
        })
    }
}
