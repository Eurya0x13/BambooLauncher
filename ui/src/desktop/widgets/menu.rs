//! Shared presentation for launch, context, overflow and value menus.
use super::{column, row};
use crate::design_system::{Button, Choice, Continuous, Curve, IconName};
use crate::desktop::home::{effects, lift, night, palette, progress};
pub(in crate::desktop) use bamboo_ui_widgets::menu::pointer;
use gpui_kit::{
    Anchor, AnyElement, App, Div, ElementId, Focusable as _, FontWeight, Hsla,
    InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, ScrollStrategy,
    SharedString, StatefulInteractiveElement as _, Styled as _, UniformListScrollHandle,
    WeakEntity, Window,
    base::{Popover, PopoverState},
    div, px, uniform_list,
};
use std::{cell::Cell, rc::Rc, time::Instant};

pub(in crate::desktop) enum Kind {
    Action {
        glyph: IconName,
        detail: Option<String>,
        danger: bool,
        divider: bool,
    },
    Value {
        selected: bool,
    },
}

pub(in crate::desktop) struct Item {
    selected: bool,
    divider: bool,
    button: Box<dyn FnOnce(f32, f32, Hsla) -> Button>,
}

pub(in crate::desktop) struct Panel {
    pub width: f32,
    pub entries: Vec<Item>,
    pub header: Option<Div>,
    pub header_height: f32,
}

pub(in crate::desktop) fn attach(
    id: impl Into<ElementId>,
    trigger: impl IntoElement + 'static,
    button: MouseButton,
    title: String,
    entries: impl FnOnce(WeakEntity<PopoverState>, &App) -> Vec<Item> + 'static,
) -> AnyElement {
    attach_panel(id, trigger, button, title, move |state, cx| {
        Rows::Actions(Panel {
            width: 214.,
            entries: entries(state, cx),
            header: None,
            header_height: 0.,
        })
    })
}

enum Rows {
    Actions(Panel),
    Choices {
        count: usize,
        selected: Option<usize>,
        build: Box<dyn Fn(usize, &App) -> Item>,
    },
}

pub(in crate::desktop) fn attach_choices<T: Clone + PartialEq + 'static>(
    id: &'static str,
    trigger: Button,
    title: &'static str,
    options: impl AsRef<[Choice<T>]> + 'static,
    current: T,
    choose: impl Fn(&T, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let entries = move |state: WeakEntity<PopoverState>, _: &App| {
        let count = options.as_ref().len();
        let selected = options
            .as_ref()
            .iter()
            .position(|item| item.value == current);
        let choose = Rc::new(choose);
        let build = move |index: usize, cx: &App| {
            let item = &options.as_ref()[index];
            let value = item.value.clone();
            let choose = choose.clone();

            option(
                index,
                item.text(),
                Some(index) == selected,
                state.clone(),
                cx,
                move |window, cx| choose(&value, window, cx),
            )
        };

        Rows::Choices {
            count,
            selected,
            build: Box::new(build),
        }
    };

    attach_panel(id, trigger, MouseButton::Left, title.into(), entries)
}

fn attach_panel(
    id: impl Into<ElementId>,
    trigger: impl IntoElement + 'static,
    button: MouseButton,
    title: String,
    entries: impl FnOnce(WeakEntity<PopoverState>, &App) -> Rows + 'static,
) -> AnyElement {
    let body = move |state: WeakEntity<PopoverState>, above, window: &mut Window, cx: &mut App| {
        let entries = entries(state.clone(), cx);
        entries
            .render(&state, above, window, cx)
            .id("menu-panel")
            .role(gpui_kit::Role::Group)
            .aria_label(title)
    };

    if button == MouseButton::Left {
        let above = Rc::new(Cell::new(false));
        let side = above.clone();
        Popover::new(id)
            .anchor(Anchor::TopRight)
            .offset(px(6.))
            .on_position(move |pos, target| side.set(pos.bounds.origin.y < target.origin.y))
            .trigger_with(move |_, _, _| trigger.into_any_element())
            .content(move |_, window, cx| body(cx.weak_entity(), above.get(), window, cx))
            .into_any_element()
    } else {
        pointer(id, trigger, move |popup, window, cx| {
            let above = window.mouse_position().y > window.viewport_size().height * 0.5;
            body(popup, above, window, cx).into_any_element()
        })
    }
}

/// One value of a filter. The current value carries a check mark.
pub(in crate::desktop) fn option(
    id: usize,
    label: impl Into<SharedString>,
    selected: bool,
    popup: WeakEntity<PopoverState>,
    cx: &App,
    run: impl Fn(&mut Window, &mut App) + 'static,
) -> Item {
    item(id, label.into(), Kind::Value { selected }, popup, cx, run)
}

pub(in crate::desktop) fn entry(
    id: usize,
    label: &'static str,
    glyph: IconName,
    destructive: bool,
    popup: WeakEntity<PopoverState>,
    cx: &App,
    run: impl Fn(&mut Window, &mut App) + 'static,
) -> Item {
    let kind = Kind::Action {
        glyph,
        detail: None,
        danger: destructive,
        divider: destructive,
    };

    item(id, label.into(), kind, popup, cx, run)
}

pub(in crate::desktop) fn item(
    id: usize,
    label: SharedString,
    kind: Kind,
    popup: WeakEntity<PopoverState>,
    cx: &App,
    run: impl Fn(&mut Window, &mut App) + 'static,
) -> Item {
    let (glyph, detail, danger, selected, divider) = match kind {
        Kind::Action {
            glyph,
            detail,
            danger,
            divider,
        } => (Some(glyph), detail, danger, false, divider),
        Kind::Value { selected } => (None, None, false, selected, false),
    };

    let c = palette(cx);
    let button = move |amount, height, ink: Hsla| {
        let spoken = detail.as_ref().map_or_else(
            || label.clone(),
            |state| format!("{label} - {state}").into(),
        );
        Button::animated(("menu-item", id), spoken, 290, move |f| {
            let tint = if selected { 1. } else { f.tint };
            let fg = if danger {
                c.danger
            } else {
                ink.blend(c.accent.opacity(tint))
            };
            let icon = if danger {
                fg
            } else {
                c.text_muted.blend(c.accent.opacity(f.tint))
            };
            let content = row()
                .w_full()
                .h(px(height))
                .gap(px(12.))
                .px(px(12.))
                .text_size(px(14.))
                .text_color(fg)
                .font_weight(FontWeight::MEDIUM)
                .bg(if danger {
                    c.danger.opacity(0.12 * tint)
                } else {
                    c.surface_selected.opacity(tint)
                })
                .g2(Curve::Control)
                .children(glyph.map(|glyph| {
                    div().flex_none().text_color(icon).child(effects::glyph(
                        glyph,
                        17.,
                        0.,
                        1. - f.depth * 0.14,
                    ))
                }))
                .child(div().flex_1().min_w_0().truncate().child(label))
                .children(selected.then(|| {
                    div().flex_none().text_color(c.accent).child(effects::glyph(
                        IconName::Check,
                        17.,
                        0.,
                        1.,
                    ))
                }))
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
            run(window, cx);
        })
    };

    Item {
        selected,
        divider,
        button: Box::new(button),
    }
}

impl Panel {
    pub(in crate::desktop) fn render(
        self,
        popup: &WeakEntity<PopoverState>,
        up: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Div {
        Rows::Actions(self).render(popup, up, window, cx)
    }
}

impl Rows {
    fn render(
        self,
        popup: &WeakEntity<PopoverState>,
        up: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Div {
        let c = palette(cx);
        let started = window.use_keyed_state(("paper-arrival", popup.entity_id()), cx, |_, _| {
            Instant::now()
        });
        let started = Some(*started.read(cx));
        let t = progress(started, 0., 250., window, cx);
        let row = if cfg!(target_os = "android") {
            44.
        } else {
            39.
        };
        let (count, selected, width, natural) = match &self {
            Self::Actions(panel) => {
                let items = &panel.entries;
                let lines = items.iter().filter(|e| e.divider).count() as f32;
                let selected = items.iter().position(|item| item.selected);
                let height = panel.header_height + row * items.len() as f32 + 11. * lines;
                (items.len(), selected, panel.width, height)
            }
            Self::Choices {
                count, selected, ..
            } => (*count, *selected, 214., row * (*count).min(10) as f32),
        };
        let natural = natural + 14.;
        let viewport = window.viewport_size();
        #[cfg(target_os = "android")]
        let edge = {
            let safe = bamboo_design::android_insets::logical(window).0;
            f32::from(safe.top + safe.bottom)
        };
        #[cfg(not(target_os = "android"))]
        let edge = 0.;

        let width = width.min(f32::from(viewport.width) - 18.);
        let height = natural.min((f32::from(viewport.height) - 20. - edge).max(58.));
        let delta = (1. - t) * 6.;
        let offset = if up {
            delta + height * 0.07 * (1. - t)
        } else {
            -delta
        };
        let ink = if night(cx) { 0xe7efee } else { 0x24312e };
        let ink = Hsla::from(gpui_kit::rgb(ink));
        let key = ("menu-keys", popup.entity_id());
        let state = window.use_keyed_state(key, cx, |window, cx| {
            let handles: Vec<_> = (0..count)
                .map(|_| cx.focus_handle().tab_stop(true))
                .collect();
            let scroll = UniformListScrollHandle::new();

            if let Some(i) = selected.filter(|&i| i < count) {
                let handle = handles[i].clone();
                scroll.scroll_to_item(i, ScrollStrategy::Center);
                let popup = popup.clone();
                window.on_next_frame(move |window, cx| {
                    if let Some(popup) = popup.upgrade()
                        && popup.read(cx).focus_handle(cx).is_focused(window)
                    {
                        handle.focus(window, cx);
                    }
                });
            }
            (Rc::new(handles), scroll)
        });
        let (handles, scroll) = state.read(cx).clone();
        let keys = handles.clone();
        let render = move |i: usize, item: Item, window: &Window, cx: &App| {
            let amount = progress(started, i.min(6) as f32 * 18., 420., window, cx);
            let mut button = (item.button)(amount, row, ink);
            if let Some(handle) = keys.get(i) {
                button = button.track_focus(handle);
            }
            div().h(px(row)).flex_none().child(button)
        };

        let body = match self {
            Self::Choices { count, build, .. } => {
                uniform_list("menu-values", count, move |range, window, cx| {
                    range.map(|i| render(i, build(i, cx), window, cx)).collect()
                })
                .track_scroll(&scroll)
                .size_full()
                .into_any_element()
            }
            Self::Actions(panel) => {
                let mut body = column()
                    .id("menu-items")
                    .min_h_0()
                    .gap_0()
                    .overflow_y_scroll()
                    .children(panel.header);

                for (i, item) in panel.entries.into_iter().enumerate() {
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
                    body = body.child(render(i, item, window, cx));
                }
                body.into_any_element()
            }
        };

        div()
            .relative()
            .w(px(width))
            .h(px(height))
            .on_key_down(move |e, window, cx| {
                let count = handles.len();
                let Some(index) = handles.iter().position(|h| h.is_focused(window)) else {
                    return;
                };
                let next = match e.keystroke.key.as_str() {
                    "up" => (index + count - 1) % count,
                    "down" => (index + 1) % count,
                    _ => return,
                };
                scroll.scroll_to_item(next, ScrollStrategy::Nearest);
                handles[next].focus(window, cx);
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
