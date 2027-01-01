//! Shared pieces of the pages that stand on a scene: panels, faces and their grid.
mod search;
mod tabs;
pub(crate) use tabs::PageSwipe;
mod title;
mod toolbar;

use crate::design_system::{
    Button, ButtonMotion, ButtonState, Choice, Continuous as _, Curve, IconName, SelectEvent,
    SelectFieldState, palette, sized_icon, tokens::*,
};
use crate::menu;
use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Div, Entity, FontWeight, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    Pixels, Role, SharedString, StatefulInteractiveElement as _, Styled as _, TextStyle, Window,
    div, px,
};
pub use search::ToolbarSearch;
use std::{borrow::Cow, cell::RefCell, collections::HashMap};
pub use tabs::{TabViewport, counted_tabs, scrollable_tab_width, segmented_tabs};
pub use title::{StageTitle, measured_stage_title};
pub use toolbar::{FilterSheet, FilterText, filter_button, filter_sheet, filter_toggle};
pub use toolbar::{choice_chips, clearable_filter, counted_filter, filter_picker};

#[derive(Clone, PartialEq, Eq, Hash)]
struct LineWidthKey<'a> {
    text: Cow<'a, str>,
    family: SharedString,
    size: u32,
    weight: u32,
}

struct LineWidthCache {
    newer: HashMap<LineWidthKey<'static>, f32>,
    older: HashMap<LineWidthKey<'static>, f32>,
}

impl LineWidthCache {
    const LIMIT: usize = 256;

    fn new() -> Self {
        Self {
            newer: HashMap::new(),
            older: HashMap::new(),
        }
    }

    fn promote(&mut self, key: &LineWidthKey<'static>) -> Option<f32> {
        let (owned, width) = self.older.remove_entry(key)?;
        self.insert(owned, width);
        Some(width)
    }

    fn insert(&mut self, key: LineWidthKey<'static>, width: f32) {
        if self.newer.len() >= Self::LIMIT {
            self.older = std::mem::take(&mut self.newer);
        }
        self.newer.insert(key, width);
    }
}

thread_local! {
    static LINE_WIDTHS: RefCell<LineWidthCache> = RefCell::new(LineWidthCache::new());
}

pub fn line_width(text: &str, size: Pixels, style: &TextStyle, window: &Window) -> f32 {
    let key = LineWidthKey {
        text: Cow::Borrowed(text),
        family: style.font_family.clone(),
        size: f32::from(size).to_bits(),
        weight: style.font_weight.0.to_bits(),
    };
    // Borrow the label on hot hits. Only promotion and insertion require a static key.
    if let Some(width) = LINE_WIDTHS.with_borrow(|cache| cache.newer.get(&key).copied()) {
        return width;
    }
    let key = LineWidthKey {
        text: Cow::Owned(text.to_owned()),
        ..key
    };
    if let Some(width) = LINE_WIDTHS.with_borrow_mut(|cache| cache.promote(&key)) {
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

#[cfg(test)]
mod line_width_tests {
    use super::*;

    fn key(text: &'static str) -> LineWidthKey<'static> {
        LineWidthKey {
            text: Cow::Borrowed(text),
            family: "Test".into(),
            size: 14f32.to_bits(),
            weight: 400f32.to_bits(),
        }
    }

    #[test]
    fn borrowed_hits_preserve_style_and_generation_boundaries() {
        let mut cache = LineWidthCache::new();
        for i in 0..=LineWidthCache::LIMIT {
            let owned = LineWidthKey {
                text: Cow::Owned(i.to_string()),
                ..key("")
            };
            cache.insert(owned, i as f32);
        }

        assert_eq!(cache.older.len(), LineWidthCache::LIMIT);
        assert_eq!(cache.promote(&key("0")), Some(0.));
        assert_eq!(cache.older.len(), LineWidthCache::LIMIT - 1);
        assert_eq!(cache.newer.get(&key("0")).copied(), Some(0.));
        assert_eq!(cache.newer.len(), 2);

        let mut larger = key("0");
        larger.size = 15f32.to_bits();
        assert!(!cache.newer.contains_key(&larger));
        let mut bold = key("0");
        bold.weight = 700f32.to_bits();
        assert!(!cache.newer.contains_key(&bold));
        let mut other = key("0");
        other.family = "Other".into();
        assert!(!cache.newer.contains_key(&other));
    }
}

pub const TOP: f32 = logical::SPACE_S4;
pub const BOTTOM: f32 = logical::SPACE_S8;
pub const GAP: f32 = logical::SPACE_S2;
pub const TITLE_GAP: Pixels = SPACE_S5;

/// The rail takes the place of the heading on compact pages. All other routes
/// start their title row at the same distance below the shell's safe inset.
pub fn stage_top(compact: bool) -> f32 {
    if compact { logical::SPACE_S2 } else { TOP }
}

pub fn stage_bottom(compact: bool) -> f32 {
    if compact { logical::SPACE_S2 } else { BOTTOM }
}

pub const LIST_TRACK: f32 = logical::METRIC_SCROLL_TRACK;

/// Use a stable hit area even while the thumb is hidden. The inset leaves
/// room for a selection highlight when the thumb widens during a drag.
pub fn scrollbar_lane(scrollbar: Scrollbar, scale: f32) -> Div {
    let width = px(LIST_TRACK * scale);
    let inset = SPACE_S1 * scale;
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

pub fn units(value: f32) -> gpui_kit::Rems {
    ui_length(px(value))
}

pub fn stage_hover(c: Palette, amount: f32) -> Hsla {
    c.surface_hover.opacity(amount)
}

pub fn icon_ink(colors: Palette, hover: f32) -> Hsla {
    colors.text.blend(colors.accent_ink.opacity(hover))
}

/// Secondary text on a selected container. It stays above 4.5:1 in both built-in themes.
pub fn selected_detail(ink: Hsla) -> Hsla {
    ink.opacity(0.86)
}

/// A section tile over the scene. The current section takes the selected container.
pub fn face(
    id: impl Into<gpui_kit::ElementId>,
    label: impl Into<SharedString>,
    size: (f32, f32),
    active: bool,
    cx: &App,
    body: impl FnOnce(Hsla, Hsla, ButtonMotion) -> Div + 'static,
) -> Button {
    let c = palette(cx);
    let id = id.into();
    Button::animated(id.clone(), label, 220, move |f| TileFace {
        id,
        active,
        paint: Box::new(move |amount| {
            let rest = c.state_layer(c.surface, f.tint, f.depth);
            let fill = rest.blend(c.surface_selected.opacity(amount));
            let ink = c.text.blend(c.on_selected.opacity(amount));
            let dim = if amount >= 0.5 {
                selected_detail(c.on_selected)
            } else {
                c.text_muted
            };

            div()
                .relative()
                .top(px(f.depth))
                .w(units(size.0))
                .h(units(size.1))
                .bg(fill)
                .g2(Curve::Panel)
                .text_color(ink)
                .child(body(ink, dim, f).size_full())
        }),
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

pub fn figure(value: String, size: f32) -> Div {
    div()
        .text_size(units(size))
        .line_height(units(size * 1.15))
        .font_weight(FontWeight::SEMIBOLD)
        .child(value)
}

/// Block scene gestures beneath the panel without adding an extra paint layer.
pub fn stage_panel(cx: &App) -> Div {
    crate::card::surface(div(), palette(cx)).occlude()
}

pub fn chip(cx: &App) -> Div {
    div()
        .px(ui_length(SPACE_S2))
        .py(ui_length(SPACE_MICRO))
        .bg(palette(cx).surface_pressed.opacity(0.85))
        .g2(Curve::Chip)
        .text_size(ui_length(TEXT_CAPTION.size))
        .line_height(ui_length(TEXT_CAPTION.line_height))
}

/// Filters on the page background use the raised surface to match the search field.
pub fn field_face(
    id: &'static str,
    label: impl Into<SharedString>,
    active: bool,
    clears: bool,
    cx: &App,
) -> impl FnOnce(bool, usize) -> Button + 'static {
    FilterPlacement::Page.face(id, label, active, clears, cx)
}

/// A full-width filter uses the same trigger, popup and change event as a scene chip.
pub fn filter_field<T: Clone + Default + PartialEq + 'static>(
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
pub fn sheet_face(
    id: &'static str,
    label: impl Into<SharedString>,
    active: bool,
    clears: bool,
    cx: &App,
) -> impl FnOnce(bool, usize) -> Button + 'static {
    FilterPlacement::Sheet.face(id, label, active, clears, cx)
}

/// Selectors share their menu and gestures across placements.
#[derive(Clone, Copy)]
pub enum FilterPlacement {
    Page,
    Sheet,
    Toolbar,
    /// Adjacent menus share the available width without shrinking their target height.
    ToolbarRow,
}

impl FilterPlacement {
    fn metrics(self) -> (crate::design_system::tokens::TextStyle, Pixels, Pixels) {
        match self {
            Self::Page => (TEXT_ACTION, BUTTON_PADDING, SPACE_S2),
            Self::Sheet => (TEXT_ACTION, SPACE_COMPACT + STROKE_CONTROL, SPACE_S2),
            Self::Toolbar => (TEXT_COMPACT, SPACE_S2, SPACE_S2),
            Self::ToolbarRow => (TEXT_COMPACT, SPACE_S1, SPACE_S1),
        }
    }

    /// Preferred logical width for the label and dropdown arrow.
    pub fn width(self, label: &str, window: &Window) -> f32 {
        let (text, padding, gap) = self.metrics();
        let scale = f32::from(window.rem_size()) / 16.;
        let mut style = window.text_style();
        style.font_weight = FontWeight::MEDIUM;
        let width = line_width(label, text.size * scale, &style, window);

        (width / scale).ceil() + f32::from(padding * 2. + gap + ICON_SMALL + SPACE_MICRO)
    }

    pub fn face(
        self,
        id: &'static str,
        label: impl Into<SharedString>,
        active: bool,
        clears: bool,
        cx: &App,
    ) -> impl FnOnce(bool, usize) -> Button + 'static {
        let c = palette(cx);
        let label = label.into();
        move |open, index| menu_button(id, label, self, active, clears, c, open, index)
    }
}

/// Both halves share a single field surface. Only paint the local interaction.
pub fn filter_feedback(c: Palette, hover: f32, depth: f32) -> Hsla {
    let pressed = depth.clamp(0., 1.);
    c.surface_hover
        .blend(c.surface_pressed.opacity(pressed))
        .opacity(hover.max(pressed).clamp(0., 1.))
}

fn menu_button(
    id: &'static str,
    label: SharedString,
    placement: FilterPlacement,
    active: bool,
    clears: bool,
    c: Palette,
    open: bool,
    index: usize,
) -> Button {
    let (label_style, padding, gap) = placement.metrics();
    let split = clears;
    let text = label.clone();
    let anchor = if split {
        None
    } else {
        menu::take_anchor_fill()
    };

    let button = Button::animated(id, label, 180, move |f| {
        let rest = if split {
            gpui_kit::transparent_black()
        } else if active {
            c.surface_selected
        } else {
            c.control_surface()
        };
        let fill = if split {
            filter_feedback(c, f.tint, f.depth)
        } else if active {
            c.accent_layer(rest, f.hover, f.depth)
        } else {
            c.state_layer(rest, f.hover, f.depth)
        };
        if let Some(paint) = &anchor {
            paint(fill);
        }

        crate::row()
            .relative()
            .when(!split, |el| el.top(px(f.icon_depth)))
            .min_w_0()
            .h(ui_length(TOOLBAR_FIELD_HEIGHT))
            .w_full()
            .when_else(
                matches!(
                    placement,
                    FilterPlacement::Toolbar | FilterPlacement::ToolbarRow
                ),
                |el| el.justify_center(),
                |el| el.justify_between(),
            )
            .px(ui_length(padding))
            .when(split, |el| el.pr(ui_length(SPACE_S1)))
            .gap(ui_length(gap))
            .when(anchor.is_none(), |el| {
                el.bg(fill)
                    .g2(if split { Curve::Left } else { Curve::Control })
            })
            .text_color(if active && !split {
                c.on_selected
            } else {
                c.text
            })
            .child(
                div()
                    .min_w_0()
                    .when(split, |el| el.relative().top(px(f.icon_depth)))
                    .child(
                        label_style
                            .apply(label_style.label_group(div().min_w_0().truncate(), &text))
                            .child(crate::design_system::content::text::selection_text(
                                "filter-value",
                                text,
                                index,
                            ))
                            .font_weight(FontWeight::MEDIUM),
                    ),
            )
            .children((!clears).then(|| {
                div().flex_shrink_0().child(menu::Arrow {
                    id,
                    open,
                    size: ICON_SMALL,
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
pub fn fit_title(
    name: &str,
    width: f32,
    height: f32,
    window: &Window,
    cx: &App,
) -> impl IntoElement {
    let name = name.replace(['\n', '\r'], " ");
    let base = height * 0.8;
    let style = title_text_style(window, FontWeight::BOLD);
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
        .font(style.font())
        .child(name)
}

/// The chip opens every value. Choosing one acts like the regular field.
pub fn filter_menu<T: Clone + PartialEq + 'static>(
    id: &'static str,
    name: &'static str,
    face: impl FnOnce(bool, usize) -> Button + 'static,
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

pub fn filter_menu_with<T: Clone + PartialEq + 'static>(
    id: &'static str,
    name: &'static str,
    face: impl FnOnce(bool, usize) -> Button + 'static,
    options: impl AsRef<[Choice<T>]> + 'static,
    current: T,
    field: &Entity<SelectFieldState<T>>,
    presentation: menu::Presentation<T>,
) -> Div {
    let field = field.clone();
    let index = options
        .as_ref()
        .iter()
        .position(|item| item.value == current)
        .map_or(0, |i| i + 1);
    let menu = menu::attach_choices_with(
        id,
        move |open| face(open, index),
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

pub fn choose<T: Clone + PartialEq + 'static>(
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
pub fn stage_button(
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

        crate::row()
            .relative()
            .top(px(f.depth))
            .justify_center()
            .gap(ui_length(SPACE_S2))
            .w_full()
            .h(ui_length(METRIC_LIST_DENSE))
            .bg(fill)
            .g2(Curve::Control)
            .text_color(ink)
            .child(sized_icon(icon, ICON_SMALL))
            .child(
                TEXT_BODY
                    .label(div(), label)
                    .font_weight(FontWeight::MEDIUM),
            )
    })
    .focus_curve(Curve::Control)
    .state(ButtonState::disabled_if(!ready))
    .full_width()
}
