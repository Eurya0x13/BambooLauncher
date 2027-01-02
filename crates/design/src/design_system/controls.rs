mod activity;
mod check;
mod loading;
mod overscroll;
mod switch;
mod wave;
pub(super) use activity::indicator as loading_glyph;
pub use overscroll::{ClampedWheel, ElasticWheel, elastic_list, elastic_scroll, elastic_viewport};

use std::{cell::Cell, rc::Rc, time::Duration, time::Instant};

use gpui_kit::assets::IconName;
use gpui_kit::base::{
    Checkbox, CheckboxState, ElementExt as _, LayoutDirection, Switch, Tab, Tabs,
};
use gpui_kit::component::{Icon, Sizable as _, scroll::Scrollbar};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Bounds, BoxShadow, Div, ElementId, FontWeight, Hsla, InteractiveElement as _,
    IntoElement, ParentElement as _, PathBuilder, Pixels, Refineable as _, RenderOnce, Role,
    ScrollHandle, SharedString, Stateful, StatefulInteractiveElement as _, StyleRefinement,
    Styled as _, UniformList, UniformListScrollHandle, Window, canvas, div, point, px, relative,
    size,
};

use super::{
    Continuous, Curve, NavigationMarker, TabScroll, control_glyph, luminance, motion::Transition,
    palette, press, tokens::*,
};

/// An inset separator. Edge variants overlay a relatively positioned row.
#[derive(IntoElement)]
pub enum Divider {
    Top,
    Bottom,
    Inline,
    Vertical,
}

impl RenderOnce for Divider {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = palette(cx);
        let opacity = if c.canvas.l < 0.5 { 0.11 } else { 0.085 };
        let thickness = px(1. / window.scale_factor());
        let line = div().flex_none().bg(c.text.opacity(opacity));

        match self {
            Self::Top => line.w_full().h(thickness).absolute().left_0().top_0(),
            Self::Bottom => line.w_full().h(thickness).absolute().left_0().bottom_0(),
            Self::Inline => line.w_full().h(thickness),
            Self::Vertical => line.w(thickness).h(ui_length(METRIC_SPLIT_DIVIDER)),
        }
    }
}

pub fn tabs(
    id: &'static str,
    labels: &[&'static str],
    selected: usize,
    surface_opacity: f32,
    on_select: impl Fn(&usize, &mut Window, &mut App) + 'static,
    cx: &App,
) -> impl IntoElement {
    AdaptiveTabs {
        id,
        labels: labels.to_vec(),
        colors: palette(cx),
        selected,
        surface_opacity,
        on_select: Rc::new(on_select),
    }
}

#[derive(IntoElement)]
struct AdaptiveTabs {
    id: &'static str,
    labels: Vec<&'static str>,
    colors: Palette,
    selected: usize,
    surface_opacity: f32,
    on_select: Rc<dyn Fn(&usize, &mut Window, &mut App)>,
}

// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// MochiTabRow.kt: keep native roving focus, measure each real slot and use
// the same fractional index for its tint and the round-capped line.
impl RenderOnce for AdaptiveTabs {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self {
            id,
            labels,
            colors,
            selected,
            surface_opacity,
            on_select,
        } = self;
        let compact = compact_window(window);
        let position = window.with_element_namespace(id, |window| {
            window.use_keyed_state("underline", cx, |_, _| NavigationMarker::default())
        });
        let count = labels.len();
        let frame = position.read(cx).tab_row(Some(selected), count, window, cx);
        let measured = Rc::new(std::cell::RefCell::new(vec![[0.; 2]; count]));
        let tabs = Tabs::new(id)
            .flex()
            .flex_row()
            .when_else(compact, |tabs| tabs.flex_shrink_0(), |tabs| tabs.w_full())
            .children(labels.into_iter().enumerate().map(|(index, label)| {
                let on_select = Rc::clone(&on_select);
                let measured = Rc::clone(&measured);
                let tint = frame.tab_color(index, colors);
                let (motion, sensor) = press::feedback(
                    (id, index).into(),
                    MOTION_FADE_OUT,
                    cx.reduce_motion(),
                    window,
                    cx,
                );

                Tab::new(index)
                    .accessibility_label(label)
                    .set_position(index + 1, count)
                    .selected(index == selected)
                    .min_w(ui_length(BUTTON_LARGE))
                    .min_h(ui_length(BUTTON_LARGE))
                    .when(cfg!(target_os = "android"), |tab| {
                        tab.min_h(CONTROL_TOUCH_MIN_TARGET)
                    })
                    .when_else(
                        compact,
                        |tab| {
                            tab.px(ui_length(SPACE_S4))
                                .flex_shrink_0()
                                .whitespace_nowrap()
                        },
                        |tab| tab.px(ui_length(SPACE_S1)).flex_1(),
                    )
                    .py(ui_length(SPACE_S2))
                    .relative()
                    .text_color(tint)
                    .cursor_pointer()
                    .focus_visible(move |style| {
                        let ring = BoxShadow {
                            color: colors.focus_ring,
                            offset: point(Pixels::ZERO, Pixels::ZERO),
                            blur_radius: Pixels::ZERO,
                            spread_radius: STROKE_FOCUS,
                            inset: true,
                        };
                        style
                            .rounded(ui_length(control_radius()))
                            .shadow(vec![ring])
                    })
                    .on_prepaint(move |bounds, _, _| {
                        measured.borrow_mut()[index] =
                            [f32::from(bounds.left()), f32::from(bounds.size.width)];
                    })
                    .on_click(move |_, window, cx| on_select(&index, window, cx))
                    .child(sensor)
                    .child(frame.tab_face(colors, motion, surface_opacity))
                    .child(
                        TEXT_BODY
                            .label(div().min_w_0(), label)
                            .font_weight(FontWeight::MEDIUM),
                    )
            }));

        let viewport = compact.then(|| {
            window.with_element_namespace(id, |window| {
                window.use_keyed_state("tab-viewport", cx, |_, _| TabScroll::default())
            })
        });
        div()
            .relative()
            .id(id)
            .min_w_0()
            .when_some(viewport.as_ref(), |strip, state| {
                let state = state.clone();
                strip
                    .flex()
                    .overflow_x_scroll()
                    .track_scroll(state.read(cx).handle())
                    .on_scroll(move |_, _, cx| state.read(cx).stop())
            })
            .child(tabs)
            .child(
                canvas(
                    move |bounds, window, cx| {
                        let slots = measured.borrow();
                        if let Some(viewport) = &viewport {
                            let widths = slots
                                .iter()
                                .enumerate()
                                .map(|(i, slot)| (slot[1], i == selected));
                            let width = f32::from(bounds.size.width);
                            viewport
                                .read(cx)
                                .reveal(width, widths, window, cx.reduce_motion());
                        }
                        let stroke =
                            ui_length(METRIC_TAB_INDICATOR_HEIGHT).to_pixels(window.rem_size());
                        let [left, width] = frame.tab_line(&slots, f32::from(stroke))?;
                        Some(Bounds::new(
                            point(px(left), bounds.bottom() - stroke),
                            size(px(width), stroke),
                        ))
                    },
                    move |_, line, window, _| {
                        if let Some(line) = line {
                            Curve::Pill.paint(
                                line,
                                colors.on_selected.opacity(frame.width),
                                window,
                            );
                        }
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
    }
}

pub fn checkbox(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    checked: bool,
    mixed: bool,
    disabled: bool,
    on_change: impl Fn(&bool, &mut Window, &mut App) + 'static,
) -> CheckBox {
    CheckBox {
        id: id.into(),
        label: label.into(),
        checked,
        mixed,
        disabled,
        tile: false,
        on_change: Box::new(on_change),
        style: StyleRefinement::default(),
        children: Vec::new(),
    }
    .min_h(CONTROL_MIN_TARGET)
    .min_w(CONTROL_MIN_TARGET)
    .items_center()
    .justify_center()
}

type ToggleHandler = Box<dyn Fn(&bool, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct CheckBox {
    id: ElementId,
    label: SharedString,
    checked: bool,
    mixed: bool,
    disabled: bool,
    tile: bool,
    on_change: ToggleHandler,
    style: StyleRefinement,
    children: Vec<AnyElement>,
}

impl CheckBox {
    /// Fill the entire option row while retaining a single keyboard and pointer target.
    pub fn tile(mut self) -> Self {
        self.tile = true;
        self.flex_1()
            .min_w_0()
            .min_h(ui_length(BUTTON_MEDIUM))
            .px(ui_length(SPACE_S3))
            .py(ui_length(SPACE_S1))
            .gap(ui_length(SPACE_S2))
            .justify_start()
    }
}

impl gpui_kit::Styled for CheckBox {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl gpui_kit::ParentElement for CheckBox {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for CheckBox {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = palette(cx);
        let active = self.checked || self.mixed;
        let focus = window
            .use_keyed_state(self.id.clone(), cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let show_focus = !self.disabled
            && focus.is_focused(window)
            && (window.last_input_was_keyboard() || window.is_a11y_active());
        let disabled = self.disabled;
        let mixed = self.mixed && !self.checked;
        let pose = check::motion(
            self.id.clone(),
            active,
            mixed,
            disabled,
            check::Initial::Current,
            window,
            cx,
        );
        let amount = pose.amount();
        let (f, sensor) =
            press::feedback(self.id.clone(), MOTION_FAST, cx.reduce_motion(), window, cx);
        let mut face = colors;
        if !disabled && !self.tile {
            face.accent = colors
                .accent
                .blend(colors.accent_hover.opacity(f.tint))
                .blend(colors.accent_pressed.opacity(f.depth.clamp(0., 1.)));
        }
        let indicator = check::indicator(pose, disabled, show_focus, face);
        let tile = self.tile.then(|| {
            let base = colors.canvas.blend(colors.surface_selected.opacity(amount));
            let (fill, ink) = if disabled {
                (colors.surface_disabled, colors.text_disabled)
            } else if active {
                (
                    colors.accent_layer(base, f.tint, f.depth),
                    colors.on_selected,
                )
            } else {
                (colors.state_layer(base, f.tint, f.depth), colors.text)
            };

            (fill, ink)
        });
        let mut root = Checkbox::new(self.id)
            .checked(self.checked)
            .indeterminate(mixed)
            .disabled(disabled)
            .accessibility_label(self.label)
            .relative()
            .when(!self.tile && !disabled, |el| {
                let alpha = 0.05 * f.tint + 0.08 * f.depth.clamp(0., 1.);
                el.bg(colors.text.opacity(alpha)).g2(Curve::Pill)
            })
            .when_some(tile, |el, (fill, ink)| {
                el.bg(fill).g2(Curve::Control).text_color(ink)
            })
            .when(!disabled, |el| el.child(sensor))
            .flex()
            .flex_row()
            .track_focus(&focus)
            .when(!disabled, |el| el.cursor_pointer())
            .on_change(move |state, _event, window, cx| {
                let next = state == CheckboxState::Checked;
                #[cfg(target_os = "android")]
                if !disabled
                    && window.is_window_active()
                    && check::confirm(
                        &_event,
                        (!mixed).then_some(self.checked),
                        next,
                        crate::android::launcher(cx),
                    )
                {
                    crate::android::feedback(cx, crate::android::Haptic::Confirm);
                }
                (self.on_change)(&next, window, cx)
            })
            .child(indicator)
            .children(self.children);
        root.style().refine(&self.style);
        root.when(
            compact_window(window) || window.last_input_was_touch(),
            |root| {
                root.min_h(CONTROL_TOUCH_MIN_TARGET)
                    .min_w(CONTROL_TOUCH_MIN_TARGET)
            },
        )
    }
}

pub fn labeled_checkbox(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    checked: bool,
    disabled: bool,
    on_change: impl Fn(&bool, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let label = label.into();

    checkbox(id, label.clone(), checked, false, disabled, on_change)
        .min_h(ui_length(BUTTON_MEDIUM))
        .px(ui_length(SPACE_S2))
        .justify_start()
        .gap(ui_length(SPACE_S2))
        .child(TEXT_LABEL.label(div(), label))
}

pub fn choice_mark(selected: bool, cx: &App) -> Div {
    let colors = palette(cx);

    div()
        .size(ICON_SMALL)
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .when(selected, |mark| {
            mark.bg(colors.accent)
                .g2(Curve::Thumb)
                .text_color(colors.on_accent)
                .child(Icon::new(IconName::Check).with_size(SPACE_S3))
        })
}

/// A noninteractive checkbox for a parent that owns the entire hit area.
pub fn checkbox_mark(id: impl Into<ElementId>, checked: bool) -> impl IntoElement {
    CheckMark {
        id: id.into(),
        checked,
    }
}

#[derive(IntoElement)]
struct CheckMark {
    id: ElementId,
    checked: bool,
}

impl RenderOnce for CheckMark {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pose = check::motion(
            self.id,
            self.checked,
            false,
            false,
            check::Initial::Reveal,
            window,
            cx,
        );
        check::indicator(pose, false, false, palette(cx))
    }
}

pub fn toggle(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    checked: bool,
    disabled: bool,
    on_change: impl Fn(&bool, &mut Window, &mut App) + 'static,
) -> Toggle {
    Toggle {
        id: id.into(),
        label: label.into(),
        checked,
        disabled,
        thumb_check: false,
        on_change: Box::new(on_change),
    }
}

/// Pressing changes diameter around the moving center. Leave room for the off-state outline.
fn switch_thumb(amount: f32, held: f32, rtl: bool) -> [Pixels; 2] {
    let amount = amount.clamp(0., 1.);
    let normal = SWITCH_THUMB_OFF_SIZE + (SWITCH_THUMB_SIZE - SWITCH_THUMB_OFF_SIZE) * amount;
    let pressed = SWITCH_THUMB_PRESSED_SIZE - SWITCH_OUTLINE_WIDTH * (2. * (1. - amount));
    let diameter = normal + (pressed - normal) * held.clamp(0., 1.);
    let position = if rtl { 1. - amount } else { amount };
    let center = SWITCH_TRACK_HEIGHT / 2. + (SWITCH_TRACK_WIDTH - SWITCH_TRACK_HEIGHT) * position;

    [center - diameter / 2., diameter]
}

fn switch_off_ink(colors: Palette, track: Hsla) -> Hsla {
    let background = luminance(track) + 0.05;
    for candidate in [colors.outline, colors.secondary_label] {
        let ink = track.blend(candidate);
        let foreground = luminance(ink) + 0.05;
        if foreground.max(background) >= 3. * foreground.min(background) {
            return ink;
        }
    }
    colors.text
}

#[test]
fn pressing_a_switch_keeps_both_endpoints_centered_and_clear_of_the_outline() {
    assert_eq!(switch_thumb(0., 0., false)[1], SWITCH_THUMB_OFF_SIZE);
    assert_eq!(switch_thumb(1., 0., false)[1], SWITCH_THUMB_SIZE);
    assert_eq!(
        switch_thumb(0., 1., false)[1],
        SWITCH_THUMB_PRESSED_SIZE - SWITCH_OUTLINE_WIDTH * 2.
    );
    assert_eq!(switch_thumb(1., 1., false)[1], SWITCH_THUMB_PRESSED_SIZE);
    for held in [-0.1, 0., 0.5, 1., 1.1] {
        for step in 0..=20 {
            let amount = step as f32 / 20.;
            let [left, size] = switch_thumb(amount, held, false);
            let [right, mirrored] = switch_thumb(amount, held, true);
            let [rest, diameter] = switch_thumb(amount, 0., false);
            assert_eq!(size, mirrored);
            assert!((left + right + size - SWITCH_TRACK_WIDTH).abs() < px(0.001));
            assert!((left + size / 2. - rest - diameter / 2.).abs() < px(0.001));
            assert!(size + SWITCH_OUTLINE_WIDTH * (2. * (1. - amount)) < SWITCH_TRACK_HEIGHT);
        }
    }
}

#[test]
fn switch_off_thumb_survives_a_theme_with_an_invisible_outline() {
    for mut colors in [Palette::dark(), Palette::light()] {
        let track = colors.surface;
        colors.outline = track;
        colors.secondary_label = track;
        assert_eq!(switch_off_ink(colors, track), colors.text);
    }
}

#[derive(IntoElement)]
pub struct Toggle {
    id: ElementId,
    label: SharedString,
    checked: bool,
    disabled: bool,
    thumb_check: bool,
    on_change: ToggleHandler,
}

impl Toggle {
    /// Opt in to the checked thumb glyph. Plain switches keep a blank thumb.
    pub fn with_thumb_check(mut self) -> Self {
        self.thumb_check = true;
        self
    }
}

impl RenderOnce for Toggle {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        switch::render(self, window, cx)
    }
}

pub(super) fn focus_outline(color: Hsla) -> Div {
    div()
        .absolute()
        .inset(-(STROKE_FOCUS + STROKE_FOCUS_OFFSET))
        .rounded(RADIUS_NONE)
        .border(STROKE_FOCUS)
        .border_color(color)
}

fn progress_node(id: ElementId, label: &'static str, fraction: f32) -> (Stateful<Div>, f32) {
    let fraction = if fraction.is_finite() {
        fraction.clamp(0., 1.)
    } else {
        0.
    };

    let node = div()
        .id(id)
        .role(Role::ProgressIndicator)
        .aria_label(label)
        .aria_min_numeric_value(0.)
        .aria_max_numeric_value(100.)
        .aria_numeric_value(f64::from(fraction) * 100.)
        .w_full();

    (node, fraction)
}

/// A determinate transfer. Use the actual task state to stop motion during pause or cancellation.
pub fn transfer_progress(
    id: impl Into<ElementId>,
    label: &'static str,
    fraction: f32,
    active: bool,
    cx: &App,
) -> Stateful<Div> {
    let (node, fraction) = progress_node(id.into(), label, fraction);
    let rtl = LayoutDirection::global(cx).is_rtl();

    node.flex_none()
        .h(ui_length(WAVE_STROKE + WAVE_AMPLITUDE * 2.))
        .child(wave::bar(fraction, active, rtl, palette(cx)))
}

pub fn progress(
    id: impl Into<ElementId>,
    label: &'static str,
    fraction: f32,
    cx: &App,
) -> Stateful<Div> {
    let colors = palette(cx);
    let id = id.into();
    let (node, fraction) = progress_node(id.clone(), label, fraction);

    node.h(LINEAR_TRACK_HEIGHT)
        .overflow_hidden()
        .bg(colors.track())
        .g2(Curve::Pill)
        .child(progress_fill(id, fraction, colors.accent))
}

/// Overlay a round trip band on a relative track while total work is unknown.
pub fn progress_sweep(id: impl Into<ElementId>, color: Hsla) -> impl IntoElement {
    loading::Cycle::Sweep(id.into(), color)
}

pub fn progress_fill(id: ElementId, fraction: f32, color: Hsla) -> impl IntoElement {
    let fill = div()
        .h_full()
        .when(fraction > 0., |bar| bar.min_w(LINEAR_TRACK_HEIGHT))
        .bg(color)
        .g2(Curve::Pill);
    progress_width(id, fraction, fill)
}

/// Animate only the painted width. Labels and accessibility values use the live fraction.
pub fn progress_width(id: ElementId, fraction: f32, fill: Div) -> impl IntoElement {
    ProgressFill {
        id,
        fraction: fraction.clamp(0., 1.),
        fill,
    }
}

#[derive(IntoElement)]
struct ProgressFill {
    id: ElementId,
    fraction: f32,
    fill: Div,
}

impl RenderOnce for ProgressFill {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let now = Instant::now();
        let state = window.use_keyed_state(self.id.clone(), cx, |_, _| {
            Cell::new(Transition::settled(self.fraction, now))
        });
        let state = state.read(cx);
        let transition = state.get().advance(self.fraction, now, cx.reduce_motion());

        state.set(transition);
        let (fraction, _) = transition.sample(now, window);

        self.fill.w(relative(fraction))
    }
}

// Animate each region once, never each bar or list item.
pub fn skeleton_pulse(id: &'static str, content: Div, cx: &App) -> AnyElement {
    if cx.reduce_motion() {
        return content.into_any_element();
    }

    loading::Cycle::Skeleton(id, content).into_any_element()
}

pub fn loading_spinner(size: Pixels, cx: &App) -> impl IntoElement {
    loading::Cycle::Spinner(size, palette(cx).accent_ink)
}

/// Inline form of the same activity indicator used in waiting dialogs.
pub fn loading_mark(cx: &App) -> impl IntoElement {
    loading_glyph(palette(cx).accent_ink).size(ICON_LARGE)
}

pub fn loading_indicator(id: &'static str, message: &'static str, cx: &App) -> impl IntoElement {
    loading_status(id, message, cx).py(SPACE_S4)
}

pub(super) fn loading_status(id: &'static str, message: &'static str, cx: &App) -> Stateful<Div> {
    let colors = palette(cx);

    div()
        .id(id)
        .role(Role::Status)
        .aria_label(message)
        .flex()
        .min_w_0()
        .items_center()
        .gap(SPACE_S3)
        .text_color(colors.text_muted)
        .child(loading_mark(cx))
        .child(TEXT_LABEL.label(div().min_w_0(), message))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum StatusTone {
    Neutral,
    Active,
    Success,
    Warning,
    Danger,
}

impl StatusTone {
    pub fn marker(self) -> Option<IconName> {
        match self {
            Self::Success => Some(IconName::Check),
            Self::Warning => Some(IconName::TriangleAlert),
            Self::Danger => Some(IconName::CircleX),
            Self::Neutral | Self::Active => None,
        }
    }

    pub fn color(self, colors: Palette) -> Hsla {
        match self {
            Self::Neutral => colors.text_muted,
            Self::Active => colors.text,
            Self::Success => colors.success,
            Self::Warning => colors.warning,
            Self::Danger => colors.danger,
        }
    }
}

pub fn status(label: impl Into<SharedString>, tone: StatusTone, cx: &App) -> Div {
    let label = label.into();
    status_content(TEXT_LABEL.label(div().min_w_0(), label), tone, cx)
}

/// A custom status label keeps the standard marker, tone and alignment.
pub fn status_content(label: Div, tone: StatusTone, cx: &App) -> Div {
    let Some(marker) = tone.marker() else {
        return label
            .text_color(tone.color(palette(cx)))
            .when(matches!(tone, StatusTone::Active), |text| {
                text.font_weight(FontWeight::SEMIBOLD)
            });
    };

    div()
        .flex()
        .min_w_0()
        .items_center()
        .gap(SPACE_S1)
        .text_color(tone.color(palette(cx)))
        .child(
            control_glyph(marker, ICON_SMALL)
                .with_size(ICON_SMALL)
                .flex_shrink_0(),
        )
        .child(label)
}

pub fn scrollable(
    id: impl Into<ElementId>,
    scroll: &ScrollHandle,
    content: impl IntoElement,
) -> Stateful<Div> {
    div()
        .id(id)
        .relative()
        .flex()
        .flex_col()
        .min_w_0()
        .min_h_0()
        .child(elastic_scroll(
            scroll,
            div()
                .id("scroll-viewport")
                .flex_1()
                .min_w_0()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(scroll)
                .child(content),
        ))
        // GPUI measures every viewport child, including absolute elements.
        .child(Scrollbar::vertical(scroll).id("viewport-scrollbar"))
}

pub fn list_scrollbar(element: UniformList, scroll: &UniformListScrollHandle) -> Div {
    div()
        .relative()
        .flex()
        .flex_col()
        .min_h_0()
        .child(overscroll::elastic_uniform(
            scroll,
            element.track_scroll(scroll),
        ))
        .child(Scrollbar::vertical(scroll).id("list-scrollbar"))
}
