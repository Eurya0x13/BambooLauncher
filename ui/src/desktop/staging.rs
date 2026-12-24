//! Shared pieces of the pages that stand on a scene: panels, faces and their grid.
use super::widgets::menu;
use crate::design_system::{
    Button, ButtonState, Choice, Continuous as _, Curve, IconName, SelectEvent, SelectFieldState,
    palette, sized_icon, tokens::*,
};
use gpui_kit::{
    App, Div, Entity, FontWeight, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    Pixels, Role, SharedString, StatefulInteractiveElement as _, Styled as _, TextStyle, Window,
    div, px,
};
use std::{cell::RefCell, collections::HashMap};

#[derive(Clone, PartialEq, Eq, Hash)]
struct LineWidthKey {
    text: String,
    family: SharedString,
    size: u32,
    weight: u32,
}

struct LineWidthCache {
    newer: HashMap<LineWidthKey, f32>,
    older: HashMap<LineWidthKey, f32>,
}

impl LineWidthCache {
    const LIMIT: usize = 256;

    fn new() -> Self {
        Self {
            newer: HashMap::new(),
            older: HashMap::new(),
        }
    }

    fn get(&mut self, key: &LineWidthKey) -> Option<f32> {
        if let Some(&width) = self.newer.get(key) {
            return Some(width);
        }
        let (owned, width) = self.older.remove_entry(key)?;
        self.insert(owned, width);
        Some(width)
    }

    fn insert(&mut self, key: LineWidthKey, width: f32) {
        if self.newer.len() >= Self::LIMIT {
            self.older = std::mem::take(&mut self.newer);
        }
        self.newer.insert(key, width);
    }
}

thread_local! {
    static LINE_WIDTHS: RefCell<LineWidthCache> = RefCell::new(LineWidthCache::new());
}

pub(in crate::desktop) fn line_width(
    text: &str,
    size: Pixels,
    style: &TextStyle,
    window: &Window,
) -> f32 {
    let key = LineWidthKey {
        text: text.to_owned(),
        family: style.font_family.clone(),
        size: f32::from(size).to_bits(),
        weight: style.font_weight.0.to_bits(),
    };
    if let Some(width) = LINE_WIDTHS.with_borrow_mut(|cache| cache.get(&key)) {
        return width;
    }

    let run = [style.to_run(text.len())];
    let line = window
        .text_system()
        .layout_line(text.to_owned(), size, &run, None);
    let width = f32::from(line.width);
    LINE_WIDTHS.with_borrow_mut(|cache| cache.insert(key, width));
    width
}

pub(super) const RESOURCE_HEAD: f32 = 48.;
pub(super) const TOP: f32 = 15.;
pub(super) const BOTTOM: f32 = 32.;
pub(super) const GAP: f32 = 8.;

pub(super) fn units(value: f32) -> gpui_kit::Rems {
    ui_length(px(value))
}

/// A dark face over the scene. The current section inverts it.
pub(super) fn face(
    id: impl Into<gpui_kit::ElementId>,
    label: impl Into<SharedString>,
    size: (f32, f32),
    active: bool,
    cx: &App,
    body: impl FnOnce(Hsla, Hsla) -> Div + 'static,
) -> Button {
    let c = palette(cx);
    let id = id.into();
    Button::animated(id.clone(), label, 220, move |f| {
        let rest = c.surface.blend(c.surface_hover.opacity(f.hover));
        TileFace {
            id,
            active,
            paint: Box::new(move |amount| {
                let fill = rest.blend(c.text.opacity(amount));
                // Keep lettering legible as the surface passes through mid-grey.
                let (ink, dim) = if amount >= 0.5 {
                    (c.canvas, c.canvas.opacity(0.7))
                } else {
                    (c.text, c.text_muted)
                };

                div()
                    .relative()
                    .top(px(f.depth))
                    .w(units(size.0))
                    .h(units(size.1))
                    .bg(fill)
                    .g2(Curve::Panel)
                    .text_color(ink)
                    .child(body(ink, dim).size_full())
            }),
        }
    })
    .selected_in_content(active)
}

#[derive(IntoElement)]
struct TileFace {
    id: gpui_kit::ElementId,
    active: bool,
    paint: Box<dyn FnOnce(f32) -> Div>,
}

impl gpui_kit::RenderOnce for TileFace {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let amount = crate::design_system::selection_amount(self.id, self.active, window, cx);
        (self.paint)(amount)
    }
}

pub(super) fn figure(value: String, size: f32) -> Div {
    div()
        .text_size(units(size))
        .line_height(units(size * 1.15))
        .font_weight(FontWeight::SEMIBOLD)
        .child(value)
}

/// Center the shortcut against the input's laid-out height, including compact fields.
pub(super) fn search_shortcut(c: Palette) -> Div {
    div()
        .absolute()
        .right(units(10.))
        .top_0()
        .bottom_0()
        .flex()
        .items_center()
        .child(
            div()
                .size(units(20.))
                .flex()
                .items_center()
                .justify_center()
                .text_color(c.text_muted)
                .text_size(units(12.))
                .line_height(units(16.))
                .border_1()
                .border_color(c.border)
                .bg(c.canvas)
                .g2(Curve::Chip)
                .child("/"),
        )
}

/// Tint the background once so text and controls remain fully opaque.
pub(super) fn stage_panel(cx: &App) -> Div {
    let colors = palette(cx);

    div()
        .bg(colors.surface)
        .border(STROKE_DIVIDER)
        .border_color(colors.border)
        .g2_stroke(Curve::Floating, STROKE_DIVIDER)
        .rounded(RADIUS_PANEL)
        .occlude()
}

pub(super) fn chip(cx: &App) -> Div {
    div()
        .px(units(8.))
        .py(units(2.))
        .bg(palette(cx).surface_pressed.opacity(0.85))
        .g2(Curve::Chip)
        .text_size(units(12.))
        .line_height(units(17.))
}

pub(super) fn stage_title(text: &'static str, cx: &App) -> Div {
    div()
        .flex_shrink_0()
        .text_size(units(36.))
        .line_height(units(44.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(palette(cx).text)
        .child(text)
}

pub(super) fn chip_face(
    id: &'static str,
    label: impl Into<SharedString>,
    active: bool,
    cx: &App,
) -> Button {
    filter_face(id, label, active, false, cx)
}

/// The closed state of a filter. An applied filter is tinted. One that clears in
/// place gives the arrow's room to its close button.
pub(super) fn filter_face(
    id: &'static str,
    label: impl Into<SharedString>,
    active: bool,
    clears: bool,
    cx: &App,
) -> Button {
    menu_face(id, label.into(), active, clears, false, cx)
}

pub(super) fn setting_face(id: &'static str, label: String, inherited: bool, cx: &App) -> Button {
    menu_face(id, label.into(), false, false, inherited, cx)
}

fn menu_face(
    id: &'static str,
    label: SharedString,
    active: bool,
    clears: bool,
    inherited: bool,
    cx: &App,
) -> Button {
    let c = palette(cx);
    let text = label.clone();

    Button::animated(id, label, 180, move |f| {
        let rest = if active {
            c.surface_selected
        } else {
            c.surface_raised
        };

        div()
            .relative()
            .top(px(f.depth))
            .flex()
            .items_center()
            .min_w_0()
            .h(units(36.))
            .px(units(11.))
            .gap(units(6.))
            .bg(rest.blend(c.surface_pressed.opacity(f.hover)))
            .g2(Curve::Control)
            .text_size(units(14.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(if active {
                c.on_selected
            } else if inherited {
                c.text_muted
            } else {
                c.text
            })
            .child(div().min_w_0().truncate().child(text))
            .children((!clears).then(|| {
                div()
                    .flex_shrink_0()
                    .child(sized_icon(IconName::ChevronDown, ICON_SMALL))
            }))
    })
}

/// The one action a panel ends with. It spans the panel.
pub(super) fn stage_action(
    id: &'static str,
    label: &'static str,
    done: bool,
    ready: bool,
    cx: &App,
) -> Button {
    let c = palette(cx);

    Button::animated(id, label, 260, move |f| {
        let (fill, ink) = if ready {
            (c.accent.blend(c.accent_hover.opacity(f.hover)), c.on_accent)
        } else {
            (c.surface_disabled, c.text_disabled)
        };
        let glyph = if done {
            IconName::Check
        } else {
            IconName::Plus
        };

        div()
            .relative()
            .top(px(f.depth))
            .flex()
            .items_center()
            .justify_center()
            .gap(units(9.))
            .w_full()
            .h(units(50.))
            .bg(fill)
            .g2(Curve::Panel)
            .text_size(units(16.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(ink)
            .child(sized_icon(glyph, ICON_SMALL))
            .child(label)
    })
    .full_width()
}

/// Shrink a long name before cutting it.
pub(super) fn fit_title(
    name: &str,
    width: f32,
    height: f32,
    window: &Window,
    cx: &App,
) -> impl IntoElement {
    let name = name.replace(['\n', '\r'], " ");
    let base = height * 0.8;
    let mut style = window.text_style();
    style.font_weight = FontWeight::SEMIBOLD;
    let measured = line_width(&name, px(base), &style, window);
    let fit = (width / measured.max(1.)).clamp(0.5, 1.);

    div()
        .id("page-title")
        .role(Role::Heading)
        .aria_level(1)
        .aria_label(name.clone())
        .w_full()
        .truncate()
        .h(units(height))
        .line_height(units(height))
        .text_size(units(base * fit * 0.98))
        .text_color(palette(cx).text)
        .font_weight(FontWeight::SEMIBOLD)
        .child(name)
}

/// The chip opens every value. Choosing one acts like the regular field.
pub(super) fn filter_menu<T: Clone + PartialEq + 'static>(
    id: &'static str,
    name: &'static str,
    face: Button,
    options: impl AsRef<[Choice<T>]> + 'static,
    current: T,
    field: &Entity<SelectFieldState<T>>,
) -> Div {
    let field = field.clone();
    let menu = menu::attach_choices(
        id,
        face,
        name,
        options,
        current,
        move |value, window, cx| {
            choose(&field, value, window, cx);
        },
    );

    div().min_w_0().child(menu)
}

pub(super) fn choose<T: Clone + PartialEq + 'static>(
    field: &Entity<SelectFieldState<T>>,
    value: &T,
    window: &mut Window,
    cx: &mut App,
) {
    field.update(cx, |field, cx| {
        field.set_selected_value(value, window, cx);
        cx.emit(SelectEvent::Confirm(Some(value.clone())));
    });
}

/// A centered action as wide as its container, in the given fill and ink.
pub(super) fn stage_button(
    id: &'static str,
    label: &'static str,
    icon: IconName,
    (fill, ink): (Hsla, Hsla),
    ready: bool,
    cx: &App,
) -> Button {
    let c = palette(cx);

    Button::animated(id, label, 200, move |f| {
        let (fill, ink) = if ready {
            (fill.blend(ink.opacity(0.14 * f.hover)), ink)
        } else {
            (c.surface_raised, c.text_disabled)
        };

        div()
            .relative()
            .top(px(f.depth))
            .flex()
            .items_center()
            .justify_center()
            .gap(units(8.))
            .w_full()
            .h(units(42.))
            .bg(fill)
            .g2(Curve::Control)
            .text_size(units(14.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(ink)
            .child(sized_icon(icon.clone(), ICON_SMALL))
            .child(label)
    })
    .full_width()
    .state(ButtonState::disabled_if(!ready))
}
