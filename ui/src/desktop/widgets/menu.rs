//! Shared presentation for launch, context, overflow and value menus.
mod mark;
mod versions;

use super::{column, row};
use crate::design_system::tokens::{
    BUTTON_MEDIUM, ICON_INLINE, METRIC_MENU_THUMB, METRIC_MENU_THUMB_HOVER, RADIUS_FLOATING,
    RADIUS_PANEL, SPACE_MICRO, SPACE_S1, SPACE_S2, SPACE_S3, STROKE_DIVIDER, TEXT_ACTION,
    TEXT_BODY, TEXT_LABEL, logical, ui_length,
};
use crate::design_system::{
    Button, Choice, Continuous, Curve, IconName, InputState, search_field_on,
};
use crate::desktop::home::{effects, lift, night, palette, progress};
pub(in crate::desktop) use bamboo_ui_widgets::menu::pointer;
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, AnyElement, App, Div, ElementId, Entity, Focusable as _, FontWeight, Hsla,
    InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, Pixels, RenderOnce,
    ScrollStrategy, SharedString, StatefulInteractiveElement as _, Styled as _,
    UniformListScrollHandle, WeakEntity, Window,
    base::{Popover, PopoverState},
    div, px, uniform_list,
};
pub(in crate::desktop) use mark::Mark;
use std::{cell::Cell, rc::Rc, time::Instant};
use versions::Versions;

pub(in crate::desktop) const PANEL_WIDTH: f32 = logical::METRIC_MENU_WIDTH;
const MENU_WIDTH: f32 = if cfg!(target_os = "android") {
    PANEL_WIDTH - logical::SPACE_S1
} else {
    PANEL_WIDTH
};

pub(in crate::desktop) enum Kind {
    Action {
        glyph: IconName,
        detail: Option<String>,
        danger: bool,
        divider: bool,
    },
    Value {
        selected: bool,
        mark: Option<Mark>,
    },
}

pub(in crate::desktop) struct Item {
    selected: bool,
    value: bool,
    divider: bool,
    button: Box<dyn FnOnce(f32, f32, Hsla, Option<bool>) -> Button>,
}

pub(in crate::desktop) struct Panel {
    pub width: f32,
    pub entries: Vec<Item>,
    pub header: Option<Div>,
    pub header_height: f32,
}

/// Read the popover's open state independently of hover, focus and selected value.
#[derive(IntoElement)]
pub(in crate::desktop) struct Arrow {
    pub id: &'static str,
    pub open: bool,
    pub size: Pixels,
    pub scale: f32,
}

impl RenderOnce for Arrow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let amount = if cfg!(target_os = "android") && cx.reduce_motion() {
            f32::from(self.open)
        } else {
            crate::design_system::selection_amount(self.id.into(), self.open, window, cx)
        };
        let side = ui_length(self.size).to_pixels(window.rem_size());
        effects::glyph(
            IconName::ChevronDown,
            side.into(),
            180. * amount,
            self.scale,
        )
    }
}

pub(in crate::desktop) fn attach(
    id: impl Into<ElementId>,
    trigger: impl IntoElement + 'static,
    button: MouseButton,
    title: String,
    entries: impl FnOnce(WeakEntity<PopoverState>, &App) -> Vec<Item> + 'static,
) -> AnyElement {
    attach_actions(
        id,
        move |_| trigger.into_any_element(),
        button,
        title,
        entries,
    )
}

pub(in crate::desktop) fn dropdown(
    id: impl Into<ElementId>,
    trigger: impl FnOnce(bool) -> Button + 'static,
    title: String,
    entries: impl FnOnce(WeakEntity<PopoverState>, &App) -> Vec<Item> + 'static,
) -> AnyElement {
    attach_actions(
        id,
        move |open| trigger(open).into_any_element(),
        MouseButton::Left,
        title,
        entries,
    )
}

fn attach_actions(
    id: impl Into<ElementId>,
    trigger: impl FnOnce(bool) -> AnyElement + 'static,
    button: MouseButton,
    title: String,
    entries: impl FnOnce(WeakEntity<PopoverState>, &App) -> Vec<Item> + 'static,
) -> AnyElement {
    attach_panel(id, trigger, button, title, move |state, _, cx| {
        Rows::Actions(Panel {
            width: MENU_WIDTH,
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
        width: Option<Pixels>,
        search: Option<Entity<InputState>>,
        build: Box<dyn Fn(usize, &App) -> Item>,
    },
}

pub(in crate::desktop) fn attach_choices<T: Clone + PartialEq + 'static>(
    id: &'static str,
    trigger: impl FnOnce(bool) -> Button + 'static,
    title: &'static str,
    options: impl AsRef<[Choice<T>]> + 'static,
    current: T,
    choose: impl Fn(&T, &mut Window, &mut App) + 'static,
) -> AnyElement {
    attach_choices_with(
        id,
        trigger,
        title,
        options,
        current,
        Presentation::Plain,
        choose,
    )
}

/// Presentation is specific to the field. Stored choices and their selection stay unchanged.
pub(in crate::desktop) enum Presentation<T> {
    Plain,
    Field(Pixels),
    Icons(fn(&Choice<T>) -> Mark),
    Versions(fn(&T) -> Option<&str>),
}

pub(in crate::desktop) fn attach_choices_with<T: Clone + PartialEq + 'static>(
    id: &'static str,
    trigger: impl FnOnce(bool) -> Button + 'static,
    title: &'static str,
    options: impl AsRef<[Choice<T>]> + 'static,
    current: T,
    presentation: Presentation<T>,
    choose: impl Fn(&T, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let entries = move |state: WeakEntity<PopoverState>, window: &mut Window, cx: &mut App| {
        let choose = Rc::new(choose);
        let items = options.as_ref();
        let mut search = None;
        let mut width = None;
        let mut mark = None;
        let mut matching = None;
        match presentation {
            Presentation::Plain => {}
            Presentation::Field(size) => width = Some(size),
            Presentation::Icons(icon) => mark = Some(icon),
            Presentation::Versions(version) => {
                let versions =
                    Versions::new(items, version, state.clone(), choose.clone(), window, cx);
                search = Some(versions.input);
                matching = versions.matching;
            }
        }

        let count = matching.as_ref().map_or(items.len(), Vec::len);
        let index = move |i: usize| matching.as_ref().map_or(i, |ids| ids[i]);
        let selected = (0..count).position(|i| items[index(i)].value == current);
        let build = move |i: usize, cx: &App| {
            let source = index(i);
            let choice = &options.as_ref()[source];
            let value = choice.value.clone();
            let choose = choose.clone();
            let kind = Kind::Value {
                selected: Some(i) == selected,
                mark: mark.map(|icon| icon(choice)),
            };

            item(
                source,
                choice.text(),
                kind,
                state.clone(),
                cx,
                move |window, cx| {
                    choose(&value, window, cx);
                },
            )
        };

        Rows::Choices {
            count,
            selected,
            width,
            search,
            build: Box::new(build),
        }
    };

    attach_panel(
        id,
        move |open| trigger(open).into_any_element(),
        MouseButton::Left,
        title.into(),
        entries,
    )
}

fn attach_panel(
    id: impl Into<ElementId>,
    trigger: impl FnOnce(bool) -> AnyElement + 'static,
    button: MouseButton,
    title: String,
    entries: impl FnOnce(WeakEntity<PopoverState>, &mut Window, &mut App) -> Rows + 'static,
) -> AnyElement {
    let body = move |state: WeakEntity<PopoverState>, above, window: &mut Window, cx: &mut App| {
        let entries = entries(state.clone(), window, cx);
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
            .trigger_with(move |open, _, _| trigger(open))
            .content(move |_, window, cx| body(cx.weak_entity(), above.get(), window, cx))
            .into_any_element()
    } else {
        pointer(id, trigger(false), move |popup, window, cx| {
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
    item(
        id,
        label.into(),
        Kind::Value {
            selected,
            mark: None,
        },
        popup,
        cx,
        run,
    )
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
    let value = matches!(kind, Kind::Value { .. });
    let (glyph, detail, danger, selected, divider) = match kind {
        Kind::Action {
            glyph,
            detail,
            danger,
            divider,
        } => (Some(Mark::Glyph(glyph)), detail, danger, false, divider),
        Kind::Value { selected, mark } => (mark, None, false, selected, false),
    };

    let c = palette(cx);
    let reduce = cx.reduce_motion();
    let button = move |amount, height: f32, ink: Hsla, cursor: Option<bool>| {
        let scale = height / f32::from(BUTTON_MEDIUM);
        let padding = SPACE_S3 * scale;
        let spoken = detail.as_ref().map_or_else(
            || label.clone(),
            |state| format!("{label} - {state}").into(),
        );
        let button = Button::animated(("menu-item", id), spoken, 290, move |f| {
            let tint = if cursor.unwrap_or(selected) {
                1.
            } else {
                f.tint
            };
            let fg = if danger {
                c.danger
            } else {
                ink.blend(c.accent.opacity(tint))
            };
            let icon = if danger || selected {
                fg
            } else {
                c.text_muted.blend(c.accent.opacity(f.tint))
            };
            let content = row()
                .w_full()
                .h(px(height))
                .gap(padding)
                .px(padding)
                .text_size(ui_length(TEXT_ACTION.size))
                .line_height(ui_length(TEXT_ACTION.line_height))
                .text_color(fg)
                .font_weight(FontWeight::MEDIUM)
                .bg(if danger {
                    c.danger.opacity(0.12 * tint)
                } else if selected || cfg!(target_os = "android") {
                    c.surface_selected.opacity(tint)
                } else {
                    c.surface_hover.opacity(tint)
                })
                .g2(Curve::Control)
                .children(glyph.map(|glyph| {
                    let motion = if reduce { Default::default() } else { f };
                    glyph.paint(ICON_INLINE * scale, motion).text_color(icon)
                }))
                .child(div().flex_1().min_w_0().truncate().child(label))
                .children(selected.then(|| {
                    div().flex_none().text_color(c.accent).child(effects::glyph(
                        IconName::Check,
                        f32::from(ICON_INLINE) * scale,
                        0.,
                        1.,
                    ))
                }))
                .children(detail.map(|state| {
                    div()
                        .flex_none()
                        .text_size(ui_length(TEXT_LABEL.size))
                        .text_color(c.text_muted)
                        .child(state)
                }));

            lift(amount)
                .w_full()
                .child(content.relative().top(px(f.icon_depth)))
        });
        button
            .full_width()
            .focus_inside(Curve::Control)
            .on_click(move |_, window, cx| {
                let _ = popup.update(cx, |state, cx| state.dismiss(window, cx));
                run(window, cx);
            })
    };

    Item {
        value,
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

/// A narrow indicator with a wider hit area. GPUI owns the drag and fade behavior.
fn menu_scrollbar(scroll: &UniformListScrollHandle, ink: Hsla) -> Div {
    let clear = gpui_kit::transparent_black();
    let indicator = Scrollbar::vertical(scroll)
        .id("menu-scrollbar")
        .viewport_from_layout()
        .styles(|style| {
            style
                .track(|s| s.width(SPACE_S3).bg(clear))
                .track_hover(|s| s.width(SPACE_S3).bg(clear))
                .track_active(|s| s.width(SPACE_S3).bg(clear))
                .thumb(|s| {
                    s.width(METRIC_MENU_THUMB)
                        .inset(SPACE_MICRO)
                        .bg(ink.opacity(0.45))
                })
                .thumb_hover(|s| {
                    s.width(METRIC_MENU_THUMB_HOVER)
                        .inset(SPACE_MICRO)
                        .bg(ink.opacity(0.7))
                })
                .thumb_active(|s| s.width(METRIC_MENU_THUMB_HOVER).inset(SPACE_MICRO).bg(ink))
        });

    div()
        .absolute()
        .right(-SPACE_S2)
        .top_0()
        .bottom_0()
        .w(SPACE_S3)
        .child(indicator)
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
        let (panel_ms, row_ms, stagger) = if cfg!(target_os = "android") {
            (250., 420., 18.)
        } else {
            (160., 155., 7.)
        };
        let t = progress(started, 0., panel_ms, window, cx);
        let pixels = |length| f32::from(ui_length(length).to_pixels(window.rem_size()));
        let row = pixels(BUTTON_MEDIUM);
        let menu_width = pixels(px(MENU_WIDTH));
        let search = match &self {
            Self::Choices { search, .. } => search.as_ref(),
            _ => None,
        };
        let header = if search.is_some() {
            row + pixels(SPACE_S2)
        } else {
            0.
        };
        let query = search.map(|input| input.read(cx).value());
        let search_focus = search.map(|input| input.focus_handle(cx));
        let (count, selected, width, natural) = match &self {
            Self::Actions(panel) => {
                let items = &panel.entries;
                let lines = items.iter().filter(|e| e.divider).count() as f32;
                let selected = items.iter().position(|item| item.selected);
                let divider = f32::from(STROKE_DIVIDER + SPACE_S1 * 2.);
                let height = panel.header_height + row * items.len() as f32 + divider * lines;
                // Explicit widths (such as the split launch button) match their trigger.
                let width = if !cfg!(target_os = "android") && panel.width == PANEL_WIDTH {
                    menu_width
                } else {
                    panel.width
                };
                (items.len(), selected, width, height)
            }
            Self::Choices {
                count,
                selected,
                width,
                ..
            } => (
                *count,
                *selected,
                width.map_or(menu_width, f32::from),
                header + row * (*count).clamp(1, 10) as f32,
            ),
        };
        let choices = !cfg!(target_os = "android")
            && match &self {
                Self::Choices { .. } => true,
                Self::Actions(panel) => {
                    panel.header.is_none() && panel.entries.iter().all(|item| item.value)
                }
            };
        let inset = f32::from(SPACE_S2);
        let natural = natural + 2. * inset;
        let viewport = window.viewport_size();
        #[cfg(target_os = "android")]
        let (edge, keyboard) = {
            let safe = bamboo_design::android_insets::logical(window).0;
            let keyboard = bamboo_design::android_insets::ime_inset(window);
            let bottom = safe.bottom.max(keyboard);
            (f32::from(safe.top + bottom), keyboard)
        };
        #[cfg(not(target_os = "android"))]
        let (edge, keyboard) = (0., px(0.));

        let width = width.min(f32::from(viewport.width) - 18.);
        let available = f32::from(viewport.height) - 20. - edge;
        let height = if matches!(self, Self::Choices { .. }) {
            // Only show whole rows. The search stays outside the scrolling viewport.
            let fixed = 2. * inset + header;
            let rows = ((available - fixed) / row).floor().max(1.);
            natural.min(fixed + rows * row)
        } else {
            natural.min(available.max(58.))
        };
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
            (Rc::new(handles), scroll, query.clone())
        });

        if state.read(cx).0.len() != count || state.read(cx).2 != query {
            state.update(cx, |(handles, scroll, previous), cx| {
                Rc::make_mut(handles).resize_with(count, || cx.focus_handle().tab_stop(true));
                if count > 0 {
                    if let Some(i) =
                        selected.filter(|_| query.as_ref().is_none_or(|q| q.is_empty()))
                    {
                        scroll.scroll_to_item(i, ScrollStrategy::Center);
                    } else {
                        scroll.scroll_to_item(0, ScrollStrategy::Top);
                    }
                }
                *previous = query;
            });
        }
        let (handles, scroll, _) = state.read(cx).clone();
        let keys = handles.clone();
        let render = move |i: usize, item: Item, window: &Window, cx: &App| {
            let delay = i.min(6) as f32 * stagger;
            let amount = progress(started, delay, row_ms, window, cx);
            let cursor = choices.then(|| {
                if window.last_input_was_keyboard() {
                    keys.get(i).is_some_and(|handle| handle.is_focused(window))
                } else {
                    item.selected
                }
            });
            let mut button = (item.button)(amount, row, ink, cursor);
            if let Some(handle) = keys.get(i) {
                button = button.track_focus(handle);
            }
            div().h(px(row)).flex_none().child(button)
        };

        let body = match self {
            Self::Choices {
                count,
                build,
                search,
                ..
            } => {
                let controls = search.map(|input| {
                    div().flex_none().h(px(header)).child(search_field_on(
                        "version-query",
                        tr!("搜索版本号"),
                        false,
                        &input,
                        c.control_surface(),
                        cx,
                    ))
                });
                let mut body = column().size_full().gap_0().children(controls);
                if count == 0 {
                    body = body.child(
                        super::row()
                            .h(px(row))
                            .justify_center()
                            .text_size(ui_length(TEXT_BODY.size))
                            .text_color(c.text_muted)
                            .child(tr!("没有匹配的内容。")),
                    );
                } else {
                    let list = uniform_list("menu-values", count, move |range, window, cx| {
                        range.map(|i| render(i, build(i, cx), window, cx)).collect()
                    })
                    .track_scroll(&scroll)
                    .size_full();

                    // The thumb floats in the inset, so all rows have the same trailing edge.
                    let overflow = row * count as f32 > height - header - 2. * inset;
                    body = body.child(
                        div()
                            .relative()
                            .w_full()
                            .flex_1()
                            .min_h_0()
                            .child(list)
                            .when(overflow, |el| {
                                el.child(menu_scrollbar(&scroll, c.text_muted))
                            }),
                    );
                }
                body.into_any_element()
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
                                .h(STROKE_DIVIDER)
                                .my(SPACE_S1)
                                .mx(SPACE_S2)
                                .bg(c.border),
                        );
                    }
                    body = body.child(render(i, item, window, cx));
                }
                body.into_any_element()
            }
        };

        let panel = column()
            .absolute()
            .top(px(offset))
            .w_full()
            .h(px(height * (0.93 + 0.07 * t)))
            .opacity(t);
        let touch = cfg!(target_os = "android");
        let panel = panel
            .bg(c.floating_surface())
            .g2(if touch { Curve::Panel } else { Curve::Floating })
            .rounded(if touch { RADIUS_PANEL } else { RADIUS_FLOATING })
            .shadow(effects::panel_shadow(cx))
            .p(SPACE_S2);

        div()
            .relative()
            .w(px(width))
            // The anchor resolver fits this full envelope to the window. Only the panel
            // is painted, leaving the software keyboard below the search and its rows.
            .h(px(height) + keyboard)
            .when(cfg!(target_os = "android"), |el| {
                // A tap outside dismisses the popup. Never also activate a card underneath.
                let popup = popup.clone();
                el.on_mouse_down_out(move |_, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                    let _ = popup.update(cx, |state, cx| state.dismiss(window, cx));
                })
            })
            .on_key_down(move |e, window, cx| {
                let count = handles.len();
                let key = e.keystroke.key.as_str();
                let index = handles.iter().position(|h| h.is_focused(window));
                if let Some(input) = &search_focus
                    && !input.is_focused(window)
                    && (key == "/" || (key == "up" && index == Some(0)))
                {
                    input.focus(window, cx);
                    cx.stop_propagation();
                    return;
                }
                if count == 0 {
                    return;
                }
                let next = match (key, index) {
                    ("up", Some(i)) => (i + count - 1) % count,
                    ("down", Some(i)) => (i + 1) % count,
                    ("down", None) if search_focus.is_some() => 0,
                    _ => return,
                };
                scroll.scroll_to_item(next, ScrollStrategy::Nearest);
                handles[next].focus(window, cx);
                cx.stop_propagation();
            })
            .child(panel.child(body))
    }
}
