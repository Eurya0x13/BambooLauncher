//! Home menus keep the full destination box for hit testing and positioning.
//! Only the paper and ink inside that box move, including when opening upwards.
use super::tasks::{Target, Task};
use super::*;
use crate::design_system::{Continuous, Curve};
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
            width: 218.,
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
                let Some(item) = view.library.instance(id) else {
                    return panel;
                };
                panel.header_height = 43.;
                panel.header = Some(
                    div()
                        .mx(px(3.))
                        .mb(px(4.))
                        .px(px(10.))
                        .pt(px(9.))
                        .h(px(39.))
                        .flex_none()
                        .truncate()
                        .text_size(px(13.))
                        .line_height(px(17.))
                        .text_color(colors.text_muted)
                        .border_b_1()
                        .border_color(colors.border)
                        .child(item.name.clone()),
                );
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
                            .px(px(14.))
                            .pt(px(8.))
                            .h(px(60.))
                            .flex_none()
                            .gap(px(3.))
                            .text_size(px(15.))
                            .line_height(px(20.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(div().truncate().child(account.name.clone()))
                            .child(
                                div()
                                    .text_size(px(13.))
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
        let c = palette(cx);
        let started = window.use_keyed_state("paper-arrival", cx, |_, _| Instant::now());
        let started = Some(*started.read(cx));
        let t = progress(started, 0., 250., window, cx);
        let row = if cfg!(target_os = "android") {
            44.
        } else {
            39.
        };
        let lines = self.entries.iter().filter(|e| e.divider).count() as f32;
        let natural = 14. + self.header_height + row * self.entries.len() as f32 + 11. * lines;
        let viewport = window.viewport_size();
        #[cfg(target_os = "android")]
        let edge = {
            let safe = bamboo_design::android_insets::logical(window).0;
            f32::from(safe.top + safe.bottom)
        };
        #[cfg(not(target_os = "android"))]
        let edge = 0.;

        let width = self.width.min(f32::from(viewport.width) - 18.);
        let height = natural.min((f32::from(viewport.height) - 20. - edge).max(58.));
        let delta = (1. - t) * 6.;
        let offset = if up.get() {
            delta + height * 0.07 * (1. - t)
        } else {
            -delta
        };
        let ink = if night(cx) { 0xe7efee } else { 0x24312e };
        let ink = Hsla::from(gpui_kit::rgb(ink));
        let mut body = column()
            .id("home-menu-items")
            .min_h_0()
            .gap_0()
            .overflow_y_scroll()
            .children(self.header);

        for (i, item) in self.entries.into_iter().enumerate() {
            if item.divider {
                body = body.child(
                    div()
                        .flex_none()
                        .h(px(1.))
                        .my(px(5.))
                        .mx(px(7.))
                        .bg(c.border),
                );
            }

            let owner = self.owner.clone();
            let popup = state.clone();
            let action = item.action;
            let danger = matches!(action, Action::Remove(_));
            let glyph = item.glyph;
            let label = item.label;
            let detail = item.detail;
            let spoken = detail.as_ref().map_or_else(
                || label.clone(),
                |state| format!("{label} - {state}").into(),
            );
            let amount = progress(started, i as f32 * 18., 420., window, cx);
            let button = Button::animated(("home-menu-item", i), spoken, 290, move |f| {
                let fg = if danger {
                    c.danger
                } else {
                    ink.blend(c.accent.opacity(f.tint))
                };
                let icon = if danger {
                    fg
                } else {
                    c.text_muted.blend(c.accent.opacity(f.tint))
                };
                let content = super::row()
                    .w_full()
                    .h(px(row))
                    .gap(px(12.))
                    .px(px(12.))
                    .text_size(px(14.))
                    .text_color(fg)
                    .font_weight(FontWeight::MEDIUM)
                    .bg(c.surface_selected.opacity(f.tint))
                    .g2(Curve::Control)
                    .child(div().text_color(icon).child(effects::glyph(
                        glyph,
                        17.,
                        0.,
                        1. - f.depth * 0.14,
                    )))
                    .child(div().flex_1().min_w_0().truncate().child(label))
                    .children(detail.map(|state| {
                        div()
                            .flex_none()
                            .text_size(px(13.))
                            .text_color(c.text_muted)
                            .child(state)
                    }));

                lift(amount)
                    .w_full()
                    .child(content.relative().top(px(f.depth)))
            })
            .full_width()
            .on_click(move |_, window, cx| {
                let _ = popup.update(cx, |state, cx| state.dismiss(window, cx));
                let _ = owner.update(cx, |view, cx| action.run(view, window, cx));
            });

            body = body.child(div().h(px(row)).flex_none().child(button));
        }

        div()
            .relative()
            .w(px(width))
            .h(px(height))
            .on_key_down(|e, window, cx| {
                match e.keystroke.key.as_str() {
                    "up" => window.focus_prev(cx),
                    "down" => window.focus_next(cx),
                    _ => return,
                }
                cx.stop_propagation();
            })
            .child(
                column()
                    .absolute()
                    .top(px(offset))
                    .w_full()
                    .h(px(height * (0.93 + 0.07 * t)))
                    .opacity(t)
                    .bg(c.surface_raised)
                    .border_1()
                    .border_color(c.surface_raised.blend(ink.opacity(0.14)))
                    .g2(Curve::Floating)
                    .rounded(px(17.))
                    .shadow(effects::panel_shadow(cx))
                    .p(px(6.))
                    .child(body),
            )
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
