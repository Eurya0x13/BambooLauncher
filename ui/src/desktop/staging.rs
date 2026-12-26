//! Shared pieces of the pages that stand on a scene: panels, faces and their grid.
use super::widgets::menu;
use crate::design_system::{
    Button, ButtonMotion, ButtonState, Choice, Continuous as _, Curve, IconName, SelectEvent,
    SelectFieldState, palette, sized_icon, tokens::*,
};
use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};
use gpui_kit::prelude::FluentBuilder as _;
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

pub(super) const RESOURCE_HEAD: f32 = logical::METRIC_RESOURCE_HEADER;
pub(super) const TOP: f32 = logical::SPACE_S4;
pub(super) const BOTTOM: f32 = logical::SPACE_S8;
#[cfg(not(target_os = "android"))]
pub(super) const GAP: f32 = logical::SPACE_S2;

pub(super) const LIST_TRACK: f32 = logical::METRIC_SCROLL_TRACK;

/// Use a stable hit area even while the thumb is hidden. The inset leaves
/// room for a selection highlight when the thumb widens during a drag.
pub(super) fn scrollbar_lane(scrollbar: Scrollbar, scale: f32) -> Div {
    let width = px(LIST_TRACK * scale);
    let inset = px(4. * scale);
    let bar = scrollbar
        .mode(ScrollbarMode::Hover)
        .viewport_from_layout()
        .styles(|style| {
            style
                .track(|s| s.width(width))
                .thumb(|s| s.width(METRIC_SCROLL_THUMB * scale).inset(inset))
                .thumb_hover(|s| s.width(METRIC_SCROLL_THUMB_ACTIVE * scale).inset(inset))
                .thumb_active(|s| s.width(METRIC_SCROLL_THUMB_ACTIVE * scale).inset(inset))
        });

    div()
        .absolute()
        .right_0()
        .top_0()
        .bottom_0()
        .w(width)
        .child(bar)
}

pub(super) fn units(value: f32) -> gpui_kit::Rems {
    ui_length(px(value))
}

#[cfg(target_os = "android")]
const TAB_MIN: f32 = logical::METRIC_TAB_MIN;
#[cfg(target_os = "android")]
const TAB_PAD: f32 = logical::SPACE_COMPACT;
#[cfg(target_os = "android")]
const TAB_GAP: f32 = logical::SPACE_MICRO;

/// The same widths as the rendered strip, including the minimum for short labels.
#[cfg(target_os = "android")]
pub(super) fn touch_tabs_width<const N: usize>(widths: [f32; N]) -> f32 {
    let gaps = N.saturating_sub(1) as f32 * TAB_GAP;
    gaps + widths
        .into_iter()
        .map(|text| (text + TAB_PAD * 2.).max(TAB_MIN))
        .sum::<f32>()
}

/// Compact category tabs share hit areas, selection and overflow behavior.
#[cfg(target_os = "android")]
pub(super) fn touch_tabs<T: Copy + Eq, L: Into<SharedString>, const N: usize>(
    id: &'static str,
    label: &'static str,
    tabs: [(T, L); N],
    selected: T,
    cx: &App,
    bind: impl Fn(T, Button) -> Button,
) -> gpui_kit::Stateful<Div> {
    use super::widgets::row;

    let c = palette(cx);
    row()
        .id(id)
        .role(Role::Group)
        .aria_label(label)
        .overflow_x_scroll()
        .flex_shrink_0()
        .gap(units(TAB_GAP))
        .children(tabs.into_iter().enumerate().map(|(index, (tab, label))| {
            let active = tab == selected;
            let label = label.into();
            let button = Button::animated((id, index), label.clone(), 180, move |f| {
                row()
                    .justify_center()
                    .min_w(units(TAB_MIN))
                    .h(ui_length(BUTTON_MEDIUM))
                    .px(units(TAB_PAD))
                    .text_size(ui_length(TEXT_ACTION.size))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if active { c.canvas } else { c.text })
                    .bg(if active {
                        c.text
                    } else {
                        c.surface_hover.opacity(f.tint)
                    })
                    .g2(Curve::Control)
                    .child(label)
            })
            .selected_in_content(active);
            bind(tab, button)
        }))
}

/// Measure in the same units as the row so both edges follow translated labels.
pub(super) fn category_tabs<T: Copy + Eq, const N: usize>(
    marker: &crate::design_system::NavigationMarker,
    id: &'static str,
    items: [(T, SharedString, IconName); N],
    selected: T,
    mut colors: Palette,
    spacing: [f32; 3],
    window: &Window,
    cx: &App,
    bind: impl Fn(T, Button) -> Button,
) -> Div {
    use super::widgets::row;
    use crate::design_system::action_glyph;

    let [font, pad, gap] = spacing;
    let scale = f32::from(window.rem_size()) / 16.;
    let mut style = window.text_style();
    style.font_weight = FontWeight::MEDIUM;
    let mut end = 0.;
    let mut goal = None;
    let slots = items.each_ref().map(|(value, label, _)| {
        let text = line_width(label, px(font * scale), &style, window);
        let width = (text / scale).ceil() + f32::from(ICON_SMALL) + gap + 2. * pad;
        let slot = [end, width];
        if *value == selected {
            goal = Some(slot);
        }
        end += width + 2.;
        slot
    });

    let mut frame = marker.frame(goal, px(0.), window, cx);
    frame.curve = Curve::Control;
    colors.text_muted = colors.text;
    let fill = div()
        .absolute()
        .top_0()
        .left(units(frame.left))
        .w(units(frame.width))
        .h(ui_length(BUTTON_MEDIUM))
        .bg(colors.text)
        .g2(frame.curve);

    let buttons = items
        .into_iter()
        .enumerate()
        .map(|(i, (value, label, glyph))| {
            let active = value == selected;
            let bounds = slots[i];
            let label_lift = units(-font * inline_label_lift(&label));
            let button = frame.button((id, i), label.clone(), bounds, active, colors, move |f| {
                let lift = if active { 0. } else { 2. * f.icon_hover };
                row()
                    .relative()
                    .top(px(f.icon_depth))
                    .w(units(bounds[1]))
                    .h(ui_length(BUTTON_MEDIUM))
                    .justify_center()
                    .gap(units(gap))
                    .whitespace_nowrap()
                    .text_size(units(font))
                    .font_weight(FontWeight::MEDIUM)
                    .child(div().relative().top(units(-lift)).child(action_glyph(
                        glyph,
                        ui_length(ICON_SMALL),
                        f,
                    )))
                    .child(div().relative().top(label_lift).child(label))
            });
            bind(value, button)
        });

    row()
        .relative()
        .gap(ui_length(SPACE_MICRO))
        .child(fill)
        .children(buttons)
}

/// Scene controls retain the stronger touch feedback on Android.
pub(super) fn stage_hover(c: Palette, amount: f32) -> Hsla {
    if cfg!(target_os = "android") {
        c.surface_pressed.opacity(amount)
    } else {
        c.surface_hover.opacity(amount)
    }
}

pub(super) fn icon_duration(android_ms: u64) -> u64 {
    if cfg!(target_os = "android") {
        android_ms
    } else {
        crate::design_system::ICON_HOVER_MS
    }
}

pub(super) fn icon_ink(colors: Palette, hover: f32) -> Hsla {
    if cfg!(target_os = "android") {
        colors.text
    } else {
        colors.text.blend(colors.accent.opacity(hover))
    }
}

/// A section tile over the scene. The current section inverts it.
pub(super) fn face(
    id: impl Into<gpui_kit::ElementId>,
    label: impl Into<SharedString>,
    size: (f32, f32),
    active: bool,
    cx: &App,
    body: impl FnOnce(Hsla, Hsla, ButtonMotion) -> Div + 'static,
) -> Button {
    let c = palette(cx);
    let id = id.into();
    Button::animated(id.clone(), label, icon_duration(220), move |f| {
        let rest = if cfg!(target_os = "android") {
            c.surface.blend(c.surface_hover.opacity(f.hover))
        } else {
            c.state_layer(c.surface, f.tint, f.depth)
        };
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
                    .when_else(
                        cfg!(target_os = "android"),
                        // The outline would read as a halo around an inverted tile.
                        |tile| subtle_material(tile, fill, 1. - amount.clamp(0., 1.), c),
                        |tile| tile.bg(fill).g2(Curve::Panel),
                    )
                    .text_color(ink)
                    .child(body(ink, dim, f).size_full())
            }),
        }
    })
    .focus_curve(Curve::Panel)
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

#[cfg(not(target_os = "android"))]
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
                .size(ui_length(ICON_MEDIUM))
                .flex()
                .items_center()
                .justify_center()
                .text_color(c.text_muted)
                .text_size(ui_length(TEXT_CAPTION.size))
                .line_height(ui_length(TEXT_CAPTION.line_height))
                .child("/"),
        )
}

/// Shadows of panels over a scene. On Android they match the Panel face.
pub(super) const STAGE_RADIUS: Pixels = RADIUS_PANEL;

/// The face of a stage panel. Phones have no room for the larger floating corner.
pub(super) fn stage_curve() -> Curve {
    if cfg!(target_os = "android") {
        Curve::Panel
    } else {
        Curve::Floating
    }
}

/// The shared look of touch cards and panels: an opaque fill, a hairline and a faint shadow.
/// Call it before adding children. `edge` fades the outline without moving the content.
/// Controls inside use `control_surface` and stay flat.
pub(super) fn subtle_material(element: Div, fill: Hsla, edge: f32, colors: Palette) -> Div {
    element
        .bg(fill)
        .border(STROKE_DIVIDER)
        .border_color(colors.hairline().opacity(edge))
        .g2_stroke(Curve::Panel, STROKE_DIVIDER)
        .rounded(RADIUS_PANEL)
        .shadow(vec![ambient_shadow(colors.shadow)])
}

/// Tint the background once so text and controls remain fully opaque.
pub(super) fn stage_panel(cx: &App) -> Div {
    let colors = palette(cx);

    div()
        .when_else(
            cfg!(target_os = "android"),
            |panel| subtle_material(panel, colors.surface, 1., colors),
            |panel| {
                panel
                    .bg(colors.surface)
                    .g2(stage_curve())
                    .rounded(STAGE_RADIUS)
            },
        )
        .occlude()
}

pub(super) fn chip(cx: &App) -> Div {
    div()
        .px(ui_length(SPACE_S2))
        .py(ui_length(SPACE_MICRO))
        .bg(palette(cx).surface_pressed.opacity(0.85))
        .g2(Curve::Chip)
        .text_size(ui_length(TEXT_CAPTION.size))
        .line_height(ui_length(TEXT_CAPTION.line_height))
}

pub(super) fn stage_title(text: &'static str, cx: &App) -> Div {
    div()
        .flex_shrink_0()
        .text_size(ui_length(TEXT_HERO.size))
        .line_height(ui_length(TEXT_HERO.line_height))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(palette(cx).text)
        .child(text)
}

/// Filters on the page background use the raised surface to match the search field.
pub(super) fn field_face(
    id: &'static str,
    label: impl Into<SharedString>,
    active: bool,
    clears: bool,
    cx: &App,
) -> impl FnOnce(bool) -> Button + 'static {
    let face = MenuFace::Field {
        active,
        clears,
        inset: false,
    };
    menu_face(id, label.into(), face, cx)
}

/// Fields inside a settings card need a fill that stands apart from the card.
pub(super) fn setting_face(
    id: &'static str,
    label: String,
    inherited: bool,
    cx: &App,
) -> impl FnOnce(bool) -> Button + 'static {
    menu_face(id, label.into(), MenuFace::Setting { inherited }, cx)
}

/// A full-width filter uses the same trigger, popup and change event as a scene chip.
pub(super) fn filter_field<T: Clone + Default + PartialEq + 'static>(
    id: &'static str,
    label: &'static str,
    state: &Entity<SelectFieldState<T>>,
    options: std::rc::Rc<[Choice<T>]>,
    cx: &App,
) -> Div {
    let current = state.read(cx).selected_value().cloned().unwrap_or_default();
    let caption = options
        .iter()
        .find(|choice| choice.value == current)
        .map_or_else(|| label.into(), Choice::text);
    let active = current != T::default();
    let face = field_face(id, caption, active, false, cx);

    filter_menu(id, label, face, options, current, state).w_full()
}

/// Fields of a filter card need a fill that stands apart from the card.
pub(super) fn sheet_face(
    id: &'static str,
    label: impl Into<SharedString>,
    active: bool,
    clears: bool,
    cx: &App,
) -> impl FnOnce(bool) -> Button + 'static {
    let face = MenuFace::Field {
        active,
        clears,
        inset: cfg!(target_os = "android"),
    };
    menu_face(id, label.into(), face, cx)
}

/// Opens the filter card. The number counts changed menus and never moves the toolbar.
#[cfg(target_os = "android")]
pub(super) fn filter_toggle(
    id: &'static str,
    open: bool,
    count: usize,
    cx: &App,
    toggle: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
) -> Div {
    let c = palette(cx);
    let action = if open {
        tr!("收起筛选")
    } else {
        tr!("展开筛选")
    };
    let label = if count > 0 {
        format!("{action} · {count}")
    } else {
        action.to_owned()
    };
    let badge = (count > 0).then(|| {
        div()
            .absolute()
            .top(ui_length(-SPACE_S1))
            .right(ui_length(-SPACE_S1))
            .flex()
            .items_center()
            .justify_center()
            .size(ui_length(ICON_SMALL))
            .bg(c.accent)
            .rounded(RADIUS_FULL)
            .text_size(ui_length(TEXT_MICRO.size))
            .line_height(ui_length(TEXT_MICRO.line_height))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(c.on_accent)
            .child(count.to_string())
    });

    div()
        .relative()
        .child(
            Button::icon_only(id, label, IconName::Funnel)
                .variant(crate::design_system::ButtonVariant::Outline)
                .selected(open || count > 0)
                .on_click(toggle),
        )
        .children(badge)
}

/// A compact card over the results of a touch page. Place it in a relative container
/// below the toolbar. A tap beside the card closes it and never reaches the results.
#[cfg(target_os = "android")]
pub(super) fn filter_sheet(
    fields: impl IntoIterator<Item = Div>,
    changed: bool,
    reset: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
    close: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Div {
    use super::widgets::{column, row};
    use crate::design_system::ButtonVariant;

    let c = palette(cx);
    let close = std::rc::Rc::new(close);
    let outside = close.clone();
    let grid = div()
        .grid()
        .grid_cols(2)
        .gap(ui_length(SPACE_S2))
        .children(fields.into_iter().map(|field| div().min_w_0().child(field)));
    let actions = row()
        .flex_none()
        .justify_end()
        .gap(ui_length(SPACE_S2))
        .child(
            Button::new("reset-filters", tr!("清除筛选"))
                .tile()
                .variant(ButtonVariant::Ghost)
                .state(ButtonState::disabled_if(!changed))
                .on_click(reset),
        )
        .child(
            Button::new("finish-filters", tr!("完成"))
                .tile()
                .variant(ButtonVariant::Primary)
                .on_click(move |event, window, cx| close(event, window, cx)),
        );
    let card = subtle_material(column(), c.surface, 1., c)
        .absolute()
        .top_0()
        .right_0()
        .w(ui_length(METRIC_FILTER_SHEET))
        .max_w_full()
        .max_h_full()
        .p(ui_length(SPACE_S3))
        .gap(ui_length(SPACE_S3))
        .shadow(vec![popover_shadow(c.shadow)])
        .occlude()
        .id("filter-sheet")
        .role(Role::Group)
        .aria_label(tr!("展开筛选"))
        .child(
            div()
                .id("filter-fields")
                .min_h_0()
                .overflow_y_scroll()
                .child(grid),
        )
        .child(actions);

    div()
        .absolute()
        .inset_0()
        .child(
            div()
                .id("filter-outside")
                .absolute()
                .inset_0()
                .occlude()
                .on_click(move |event, window, cx| outside(event, window, cx)),
        )
        .child(card)
}

/// A secondary toolbar action keeps the same menu and keyboard behavior as a form field.
#[cfg(not(target_os = "android"))]
pub(super) fn toolbar_face(
    id: &'static str,
    label: SharedString,
    active: bool,
    cx: &App,
) -> impl FnOnce(bool) -> Button + 'static {
    menu_face(id, label, MenuFace::Toolbar { active }, cx)
}

enum MenuFace {
    #[cfg_attr(target_os = "android", allow(dead_code))]
    Toolbar {
        active: bool,
    },
    Field {
        active: bool,
        clears: bool,
        inset: bool,
    },
    Setting {
        inherited: bool,
    },
}

fn menu_face(
    id: &'static str,
    label: SharedString,
    face: MenuFace,
    cx: &App,
) -> impl FnOnce(bool) -> Button + 'static {
    let c = palette(cx);
    move |open| menu_button(id, label, face, c, open)
}

/// Both halves share a single field surface. Only paint the local interaction.
pub(super) fn filter_feedback(c: Palette, hover: f32, depth: f32) -> Hsla {
    let pressed = depth.clamp(0., 1.);
    c.surface_hover
        .blend(c.surface_pressed.opacity(pressed))
        .opacity(hover.max(pressed).clamp(0., 1.))
}

fn menu_button(
    id: &'static str,
    label: SharedString,
    face: MenuFace,
    c: Palette,
    open: bool,
) -> Button {
    let toolbar = matches!(face, MenuFace::Toolbar { .. });
    let (active, clears, inherited, setting) = match face {
        MenuFace::Toolbar { active } => (active, false, false, false),
        MenuFace::Field {
            active,
            clears,
            inset,
        } => (active, clears, false, inset),
        MenuFace::Setting { inherited } => (false, false, inherited, true),
    };
    let split = clears;
    let text = label.clone();
    let (height, typography, arrow) = if toolbar {
        (BUTTON_SMALL, TEXT_BODY, ICON_COMPACT)
    } else {
        (TOOLBAR_FIELD_HEIGHT, TEXT_ACTION, ICON_SMALL)
    };

    let button = Button::animated(id, label, 180, move |f| {
        let rest = if split {
            gpui_kit::transparent_black()
        } else if active && !cfg!(target_os = "android") && c.canvas.l >= 0.5 {
            c.control_surface().blend(c.accent.opacity(0.12))
        } else if active {
            c.surface_selected
        } else if setting {
            if cfg!(target_os = "android") {
                c.control_surface()
            } else if c.canvas.l < 0.5 {
                c.surface_raised
            } else {
                c.canvas
            }
        } else {
            c.floating_surface()
        };

        typography
            .apply(div())
            .relative()
            .when(!split, |el| el.top(px(f.icon_depth)))
            .flex()
            .items_center()
            .min_w_0()
            .h(ui_length(height))
            .w_full()
            .justify_between()
            .when_else(
                cfg!(target_os = "android"),
                |el| {
                    el.px(ui_length(SPACE_COMPACT))
                        .border(STROKE_CONTROL)
                        .border_color(gpui_kit::transparent_black())
                },
                |el| el.px(ui_length(BUTTON_DESKTOP_PADDING)),
            )
            .when(split, |el| el.pr(ui_length(SPACE_S1)))
            .when(toolbar, |el| el.px(ui_length(SPACE_S2)))
            .gap(ui_length(if toolbar { SPACE_S1 } else { SPACE_S2 }))
            .bg(if toolbar && !active {
                filter_feedback(c, if open { 1. } else { f.tint }, f.depth)
            } else if split {
                filter_feedback(c, f.tint, f.depth)
            } else if active {
                c.accent_layer(rest, f.hover, f.depth)
            } else {
                c.state_layer(rest, f.hover, f.depth)
            })
            .g2_stroke(
                if split { Curve::Left } else { Curve::Control },
                STROKE_CONTROL,
            )
            .font_weight(FontWeight::MEDIUM)
            .text_color(if toolbar && !active {
                c.text_muted
                    .blend(c.text.opacity(if open { 1. } else { f.tint }))
            } else if split {
                c.accent
            } else if active {
                c.on_selected
            } else if inherited {
                c.text_muted
            } else {
                c.text
            })
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .when(split, |el| el.relative().top(px(f.icon_depth)))
                    .child(text),
            )
            .children((!clears).then(|| {
                div().flex_shrink_0().child(menu::Arrow {
                    id,
                    open,
                    size: arrow,
                    scale: f.icon_scale(),
                })
            }))
    });
    if split {
        button.full_width().focus_inside(Curve::Left)
    } else {
        button.full_width().focus_curve(Curve::Control)
    }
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
    face: impl FnOnce(bool) -> Button + 'static,
    options: impl AsRef<[Choice<T>]> + 'static,
    current: T,
    field: &Entity<SelectFieldState<T>>,
) -> Div {
    filter_menu_with(
        id,
        name,
        face,
        options,
        current,
        field,
        menu::Presentation::Plain,
    )
}

pub(super) fn filter_menu_with<T: Clone + PartialEq + 'static>(
    id: &'static str,
    name: &'static str,
    face: impl FnOnce(bool) -> Button + 'static,
    options: impl AsRef<[Choice<T>]> + 'static,
    current: T,
    field: &Entity<SelectFieldState<T>>,
    presentation: menu::Presentation<T>,
) -> Div {
    let field = field.clone();
    let menu = menu::attach_choices_with(
        id,
        face,
        name,
        options,
        current,
        presentation,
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
            let state = 0.08 * f.hover + 0.04 * f.depth.max(0.);
            (fill.blend(ink.opacity(state)), ink)
        } else {
            (c.surface_disabled, c.text_disabled)
        };

        div()
            .relative()
            .top(px(f.depth))
            .flex()
            .items_center()
            .justify_center()
            .gap(ui_length(SPACE_S2))
            .w_full()
            .h(ui_length(METRIC_LIST_DENSE))
            .text_size(ui_length(TEXT_BODY.size))
            .bg(fill)
            .g2(Curve::Control)
            .font_weight(FontWeight::MEDIUM)
            .text_color(ink)
            .child(sized_icon(icon, ICON_SMALL))
            .child(label)
    })
    .focus_curve(Curve::Control)
    .state(ButtonState::disabled_if(!ready))
    .full_width()
}
