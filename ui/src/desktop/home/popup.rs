//! Home menus keep the full destination box for hit testing and positioning.
//! Only the paper and ink inside that box move, including when opening upwards.
use super::tasks::{Target, Task};
use super::*;
use crate::desktop::{launch::Overrides, settings::SettingsTab};
use gpui_kit::{
    Anchor, ElementId, RenderOnce, WeakEntity,
    base::{Popover, PopoverState},
};
use std::{cell::Cell, rc::Rc};

#[derive(Clone, Copy)]
pub(super) enum Menu {
    Launch(ItemId, f32),
    Instance(ItemId),
    Account,
    Import,
    Tasks,
}

#[derive(Clone, Copy, PartialEq)]
enum Action {
    Start(ItemId),
    Safe(ItemId),
    Inspect(ItemId),
    Edit(ItemId),
    Duplicate(ItemId),
    Remove(ItemId),
    Account,
    Appearance,
    Import(bool),
    Launch(ItemId),
    Download(ItemId),
}

impl Action {
    fn run(self, view: &mut AppShell, window: &mut Window, cx: &mut Context<AppShell>) {
        match self {
            Self::Start(id) if !view.launch_blocked(id) => {
                view.launch_from(id, Route::Home, None, window, cx)
            }
            Self::Safe(id) if !view.launch_blocked(id) => view.launch_configured(
                id,
                Route::Home,
                Overrides {
                    exclusions: Some(Default::default()),
                    ..Default::default()
                },
                window,
                cx,
            ),
            Self::Inspect(id) => view.inspect_home(id, window, cx),
            Self::Edit(id) if !view.instance_busy(id) => view.compose_home(Some(id), window, cx),
            Self::Duplicate(id) if !view.instance_busy(id) => {
                view.choose_instance_copy(id, window, cx)
            }
            Self::Remove(id) if !view.instance_busy(id) => {
                view.confirm_remove_instance(id, window, cx)
            }
            Self::Account => view.navigate(Route::Accounts, window, cx),
            Self::Appearance => {
                view.select_settings_tab(SettingsTab::Appearance, window, cx);
                view.navigate(Route::Settings, window, cx);
            }
            Self::Launch(id) => view.navigate(Route::Launch(id), window, cx),
            Self::Download(id) => view.open_download(id, window, cx),
            Self::Import(directory) => view.pick_instance_source(directory, window, cx),
            _ => {}
        }
    }
}

#[derive(IntoElement)]
pub(super) struct Arrow {
    pub id: &'static str,
    pub open: bool,
    pub depth: f32,
}

impl RenderOnce for Arrow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = crate::design_system::selection_amount(self.id.into(), self.open, window, cx);
        effects::glyph(IconName::ChevronDown, 16., 180. * t, 1. - 0.14 * self.depth)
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
    header: Option<Div>,
    header_height: f32,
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
        let colors = palette(cx);
        let mut panel = Panel {
            width: menu::PANEL_WIDTH,
            entries: vec![],
            header: None,
            header_height: 0.,
            owner: cx.weak_entity(),
        };

        match kind {
            Menu::Launch(id, width) => {
                panel.width = width;
                panel.add(tr!("正常启动"), IconName::Play, Start(id), false);
                panel.add(tr!("安全启动"), IconName::ShieldCheck, Safe(id), false);
                panel.add(tr!("实例详情"), IconName::ArrowUpRight, Inspect(id), true);
            }
            Menu::Instance(id) => {
                if view.library.instance(id).is_none() {
                    return panel;
                }
                let ready = !view.instance_busy(id);
                if ready && !view.launch_blocked(id) {
                    panel.add(tr!("启动游戏"), IconName::Play, Start(id), false);
                }
                panel.add(tr!("实例详情"), IconName::ArrowUpRight, Inspect(id), false);
                if ready {
                    panel.add(tr!("编辑实例"), IconName::Pencil, Edit(id), true);
                    panel.add(tr!("复制实例"), IconName::Copy, Duplicate(id), false);
                    panel.add(tr!("移除实例"), IconName::Trash, Remove(id), true);
                }
            }
            Menu::Account => {
                if let Some(account) = view.library.selected_account() {
                    panel.header_height = 60.;
                    panel.header = Some(
                        column()
                            .px(SPACE_S4)
                            .pt(SPACE_S2)
                            .h(HOME_RECENT_TILE_MIN_HEIGHT)
                            .flex_none()
                            .gap(SPACE_S1)
                            .text_size(TEXT_ACTION.size)
                            .line_height(TEXT_BODY.line_height)
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(div().truncate().child(account.name.clone()))
                            .child(
                                div()
                                    .text_size(TEXT_LABEL.size)
                                    .text_color(colors.text_muted)
                                    .font_weight(FontWeight::NORMAL)
                                    .child(account.kind.label()),
                            ),
                    );
                }
                panel.add(
                    tr!("切换账户"),
                    IconName::Package,
                    Account,
                    panel.header.is_some(),
                );
                panel.add(tr!("外观与动效"), IconName::Settings, Appearance, false);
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

    fn render(
        self,
        state: WeakEntity<PopoverState>,
        up: &Cell<bool>,
        window: &mut Window,
        cx: &mut App,
    ) -> Div {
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
            header: self.header,
            header_height: self.header_height,
            entries,
        }
        .render(&state, up.get(), window, cx)
    }
}

impl AppShell {
    pub(super) fn dropdown(
        &self,
        id: impl Into<ElementId>,
        kind: Menu,
        trigger: impl FnOnce(bool) -> Button + 'static,
        cx: &Context<Self>,
    ) -> AnyElement {
        let panel = Panel::build(kind, self, cx);
        let above = Rc::new(Cell::new(matches!(kind, Menu::Instance(_))));
        let side = above.clone();
        Popover::new(id)
            .anchor(if above.get() {
                Anchor::BottomRight
            } else {
                Anchor::TopRight
            })
            .offset(px(6.))
            .on_position(move |pos, target| side.set(pos.bounds.origin.y < target.origin.y))
            .trigger_with(move |open, _, _| trigger(open).into_any_element())
            .content(move |_, window, cx| panel.render(cx.weak_entity(), &above, window, cx))
            .into_any_element()
    }

    pub(super) fn home_context(
        &self,
        id: ItemId,
        trigger: Button,
        cx: &Context<Self>,
    ) -> AnyElement {
        let panel = Panel::build(Menu::Instance(id), self, cx);
        menu::pointer(("home-context", id), trigger, move |state, window, cx| {
            let above = window.mouse_position().y > window.viewport_size().height * 0.5;
            panel
                .render(state, &Cell::new(above), window, cx)
                .into_any_element()
        })
    }
}
