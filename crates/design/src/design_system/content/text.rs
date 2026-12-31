// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
//! Single-line GPUI adaptations of MochiBlurTransition, MochiDisplacement and MochiCounterText.
mod blur;
mod inline;
mod marquee;
mod selection;
pub use selection::SelectionFrame;
mod wheel;

pub use inline::InlineText;
pub use marquee::marquee_text;

use crate::design_system::{
    motion::{animation_frame, fade_easing, response::Spring},
    smooth,
    tokens::{MOTION_FADE_IN, MOTION_FADE_OUT, SPACE_S2},
};
use bamboo_gpui_effects::{BlurFrame, TextLayer};
use gpui_kit::{
    App, ContentMask, Div, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    Pixels, RenderOnce, SharedString, StatefulInteractiveElement as _, Styled as _, TextAlign,
    Window, canvas, div, point, px,
};
use std::{cell::RefCell, time::Instant};

/// One text slot shared across views that mount in different GPUI subtrees.
/// The owner resets it when there is no heading on screen.
#[derive(Clone, Default)]
pub struct BlurTextState(std::rc::Rc<RefCell<Layers>>);

impl BlurTextState {
    pub fn reset(&self) {
        *self.0.borrow_mut() = Layers::default();
    }

    pub fn text(&self, value: &'static str) -> impl IntoElement + use<> {
        SharedLabel(self.clone(), value.into())
    }
}

#[derive(IntoElement)]
struct SharedLabel(BlurTextState, SharedString);

impl RenderOnce for SharedLabel {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let now = Instant::now();
        let snap = cx.reduce_motion()
            || window.is_a11y_active()
            || !window.is_window_active()
            || !window.is_visible();
        let state = self.0;
        let mut layers = state.0.borrow_mut();
        layers.update(&self.1, Mode::Replace, now, snap);
        if layers.slots.len() == 1 && !layers.slots[0].layer.running() {
            return self.1.into_any_element();
        }
        let width = measure(&self.1, window);
        layers
            .render(Mode::Replace, now, window, TextSlot::Natural)
            .w(width)
            .into_any_element()
    }
}

/// One line of changing text. The element inherits font, weight, foreground and line height.
#[derive(IntoElement)]
pub struct ChangingText {
    id: ElementId,
    value: SharedString,
    mode: Mode,
    slot: TextSlot,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TextSlot {
    Natural,
    Centered,
    Group(TextChange),
}

/// Sample related lines together. Their index is the group state, independent
/// of whether individual measurements happen to increase or decrease.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct TextChange {
    index: usize,
    now: Instant,
}

impl TextChange {
    pub fn new(index: usize) -> Self {
        Self {
            index,
            now: Instant::now(),
        }
    }
}

impl ChangingText {
    /// The enclosing block owns clipping, so blur can cross the line boundary.
    pub fn together(mut self, group: TextChange) -> Self {
        self.slot = TextSlot::Group(group);
        self
    }

    /// A two-state button reserves its widest label. Center each layer in that
    /// same slot so a longer incoming word never passes through an ellipsis.
    pub(crate) fn centered_in_slot(mut self) -> Self {
        self.slot = TextSlot::Centered;
        self
    }
}

#[derive(Clone, Copy)]
enum Mode {
    Replace,
    InPlace,
    Roll(bool),
    Selection(usize),
    Count(i64),
    Formatted(i8),
}

fn label(id: impl Into<ElementId>, value: impl Into<SharedString>, mode: Mode) -> ChangingText {
    let value = value.into();
    let value = if value.contains(['\n', '\r']) {
        value.replace(['\n', '\r'], " ").into()
    } else {
        value
    };
    ChangingText {
        id: id.into(),
        value,
        mode,
        slot: TextSlot::Natural,
    }
}

pub fn blur_text(id: impl Into<ElementId>, text: impl Into<SharedString>) -> ChangingText {
    label(id, text, Mode::Replace)
}

/// Blur moving ink without zooming the glyphs or scaling long values to fit.
pub fn blur_text_in_place(id: impl Into<ElementId>, text: impl Into<SharedString>) -> ChangingText {
    label(id, text, Mode::InPlace)
}

/// Roll a committed choice vertically, keeping its baseline, font size and hit region stable.
pub fn selection_text(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    index: usize,
) -> ChangingText {
    label(id, text, Mode::Selection(index))
}

pub fn roll_text(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    forward: bool,
) -> ChangingText {
    label(id, text, Mode::Roll(forward))
}

pub fn counter_text(id: impl Into<ElementId>, value: i64) -> ChangingText {
    formatted_counter(id, value, value.to_string())
}

/// Keep the direction of the underlying measurement across changes of unit or precision.
pub fn formatted_counter(
    id: impl Into<ElementId>,
    value: i64,
    text: impl Into<SharedString>,
) -> ChangingText {
    label(id, text, Mode::Count(value))
}

const SELECTION_RESPONSE: f32 = 0.34;
const REPLACE_BLUR: f32 = 7.;
const SUBTLE_BLUR: f32 = 3.5;
const REPLACE_ZOOM: f32 = 0.86;

#[derive(Clone)]
struct Slot {
    surface: TextLayer,
    text: SharedString,
    layer: Spring,
    sign: f32,
    shift: Spring,
    leaving: bool,
    fade_start: Instant,
    fade_from: f32,
}

impl Slot {
    fn move_choice(&mut self, now: Instant) {
        let shift = if self.leaving { self.sign } else { 0. };
        self.shift
            .advance(now, shift, SELECTION_RESPONSE, 1., 0.001);
        self.layer
            .advance(now, f32::from(!self.leaving), SELECTION_RESPONSE, 1., 0.001);
    }

    fn alpha(&self, now: Instant) -> f32 {
        let (duration, x2, to) = if self.leaving {
            (MOTION_FADE_OUT, 1., 0.)
        } else {
            (MOTION_FADE_IN, 0.2, 1.)
        };
        let t =
            now.saturating_duration_since(self.fade_start).as_secs_f32() / duration.as_secs_f32();
        self.fade_from + (to - self.fade_from) * fade_easing(t, x2)
    }

    fn pose(&self, mode: Mode, now: Instant, height: Pixels, unit: f32, density: f32) -> Pose {
        let p = self.layer.frame.position;
        if matches!(mode, Mode::Roll(_)) {
            return Pose {
                alpha: self.alpha(now),
                y: height * (1. - p) * self.sign,
                ..Pose::default()
            };
        }
        let (scale, slide, radius) = match mode {
            Mode::Replace => (REPLACE_ZOOM, 0., REPLACE_BLUR),
            Mode::InPlace => (1., 0., REPLACE_BLUR),
            Mode::Selection(_) => (1., 0., SUBTLE_BLUR),
            _ => (0.94, 0.55, 5.),
        };
        let (alpha, blur) = blur::sample(p, radius, unit, density);
        Pose {
            scale: scale + (1. - scale) * p,
            alpha,
            blur,
            y: if matches!(mode, Mode::Selection(_)) {
                height * self.shift.frame.position
            } else {
                height * (1. - p) * self.sign * slide
            },
        }
    }
}

#[derive(Clone, Default)]
struct Layers {
    index: usize,
    slots: Vec<Slot>,
    roll_width: Option<Spring>,
}

impl Layers {
    fn update(&mut self, value: &SharedString, mode: Mode, now: Instant, snap: bool) {
        if snap {
            self.slots.clear();
            self.roll_width = None;
        }
        let sign = match mode {
            Mode::Selection(index) => {
                let direction = if index < self.index { -1. } else { 1. };
                self.index = index;
                direction
            }
            Mode::Roll(true) => 1.,
            Mode::Roll(false) => -1.,
            Mode::Formatted(direction) => direction as f32,
            _ => 0.,
        };
        if !self.slots.iter().any(|slot| slot.text == *value) {
            let from = if self.slots.is_empty() { 1. } else { 0. };
            self.slots.push(Slot {
                surface: TextLayer::default(),
                text: value.clone(),
                layer: Spring::rest(from),
                sign,
                shift: Spring::rest(if matches!(mode, Mode::Selection(_)) {
                    (1. - from) * sign
                } else {
                    0.
                }),
                leaving: false,
                fade_start: now,
                fade_from: from,
            });
        }
        // A -> B -> A resumes the old slot. Other layers keep retiring on
        // their original clock rather than fading again on every retarget.
        self.slots.retain_mut(|slot| {
            let leaving = slot.text != *value;
            if leaving != slot.leaving {
                if matches!(mode, Mode::Selection(_)) {
                    // A second input may arrive before the next paint. Sample the
                    // previous targets up to that instant before reversing velocity.
                    slot.move_choice(now);
                }
                slot.fade_from = slot.alpha(now);
                slot.fade_start = now;
                if leaving && (matches!(mode, Mode::Selection(_)) || !slot.layer.running()) {
                    slot.sign = -sign;
                }
                slot.leaving = leaving;
            }
            if matches!(mode, Mode::Selection(_)) {
                // Retarget translation independently to avoid a jump across the slot.
                slot.move_choice(now);
            } else {
                let (response, damping) = match mode {
                    Mode::Roll(_) => (0.34, 1.),
                    _ if leaving => (0.28, 1.),
                    Mode::Replace | Mode::InPlace => (0.48, 1.),
                    _ => (0.44, 0.86),
                };
                slot.layer
                    .advance(now, f32::from(!leaving), response, damping, 0.001);
            }
            !leaving || slot.layer.running()
        });
    }

    fn running(&self) -> bool {
        self.slots
            .iter()
            .any(|s| s.layer.running() || s.shift.running())
    }

    fn render(&mut self, mode: Mode, now: Instant, window: &mut Window, layout: TextSlot) -> Div {
        let height = window.line_height();
        let unit = f32::from(window.rem_size()) / 16.;
        let mut sum = 0.;
        let mut weight = 0.;
        let mut target = 0.;
        let grouped = matches!(layout, TextSlot::Group(_));
        // Keep grouped captions close to the associated digit wheel.
        let distance = if grouped { SPACE_S2 * unit } else { height };
        let mut body = div().relative().h(height);
        for slot in &self.slots {
            let width = measure(&slot.text, window);
            if !slot.leaving {
                target = f32::from(width);
            }
            let p = slot.layer.frame.position.clamp(0., 1.);
            sum += f32::from(width) * p;
            weight += p;
            let pose = slot.pose(mode, now, distance, unit, window.scale_factor());
            if pose.alpha <= 0.001 {
                continue;
            }
            if matches!(mode, Mode::Replace | Mode::InPlace | Mode::Selection(_)) {
                body = body.child(replace_ink(
                    slot,
                    pose,
                    unit,
                    mode,
                    grouped,
                    layout == TextSlot::Centered,
                ));
            } else {
                body = body.child(ink(slot.text.clone(), pose, false));
            }
        }
        let mut width = sum / weight.max(0.001);
        if matches!(mode, Mode::InPlace | Mode::Selection(_)) {
            body = body.min_w_0().max_w_full();
            width = width.ceil();
        }
        if matches!(mode, Mode::Selection(_)) && !grouped {
            body = body.overflow_hidden();
        }
        if matches!(mode, Mode::Roll(_)) {
            let spring = self.roll_width.get_or_insert_with(|| Spring::rest(target));
            width = spring.advance(now, target, 0.34, 1., 0.05).position;
            body = body.overflow_hidden();
        }
        if self.running() || self.roll_width.as_ref().is_some_and(Spring::running) {
            body = body.child(animation_frame());
        }
        match layout {
            TextSlot::Centered => body.w_full(),
            _ => body.w(px(width)),
        }
    }
}

fn measure(text: &SharedString, window: &Window) -> Pixels {
    let style = window.text_style();
    let size = style.font_size.to_pixels(window.rem_size());
    window
        .text_system()
        .layout_line(text.clone(), size, &[style.to_run(text.len())], None)
        .width
}

pub(super) struct Pose {
    pub(super) alpha: f32,
    pub(super) scale: f32,
    pub(super) blur: f32,
    pub(super) y: Pixels,
}

impl Default for Pose {
    fn default() -> Self {
        Self {
            alpha: 1.,
            scale: 1.,
            blur: 0.,
            y: Pixels::ZERO,
        }
    }
}

// Render an unscaled mask once per label. Zoom only changes the sprite bounds,
// so reversing an unfinished transition reuses both the mask and its GPU binding.
fn replace_ink(
    slot: &Slot,
    pose: Pose,
    unit: f32,
    mode: Mode,
    grouped: bool,
    centered_slot: bool,
) -> impl IntoElement {
    let text = slot.text.clone();
    let surface = slot.surface.clone();
    let fit_outgoing = slot.leaving && matches!(mode, Mode::Replace);
    let elide = !grouped && !matches!(mode, Mode::Replace);
    canvas(
        move |bounds, window, cx| {
            let mut style = window.text_style();
            style.color = style.color.opacity(pose.alpha);
            let size = style.font_size.to_pixels(window.rem_size());
            let runs = [style.to_run(text.len())];
            // The wrapper estimates widths by grapheme and can be wider than a
            // shaped line. Only elide when the real glyphs exceed the visible slot.
            let mut line = window
                .text_system()
                .shape_line(text.clone(), size, &runs, None);
            if elide && line.width > bounds.size.width + px(1.) {
                let mut wrapper = cx.text_system().line_wrapper(style.font(), size);
                let (text, runs) = wrapper.truncate_line(
                    text,
                    bounds.size.width,
                    "…",
                    &runs,
                    gpui_kit::TruncateFrom::End,
                );
                line = window.text_system().shape_line(text, size, &runs, None);
            }
            // Fit a retiring long name into the destination before applying the
            // blur. The target's tabs must not move or be covered by old ink.
            let fit = if fit_outgoing && line.width > bounds.size.width {
                (f32::from(bounds.size.width) / f32::from(line.width)).clamp(0.01, 1.)
            } else {
                1.
            };
            let radius = if matches!(mode, Mode::Selection(_)) {
                SUBTLE_BLUR
            } else {
                REPLACE_BLUR
            };
            let max_sigma = blur::max_sigma(radius, unit, window.scale_factor());
            let frame = BlurFrame {
                color: style.color,
                zoom: pose.scale * fit,
                sigma: px(pose.blur.max(max_sigma * (1. - fit)) * fit * pose.scale),
                max_sigma: px(max_sigma),
            };
            (line, frame)
        },
        move |mut bounds, (line, frame), window, cx| {
            if grouped {
                // Layout width follows the spring. Ink retains its natural width
                // throughout the caption transition.
                bounds.size.width = line.width;
            }
            if centered_slot {
                bounds.origin.x += (bounds.size.width - line.width).max(Pixels::ZERO) * 0.5;
            }
            bounds.origin.y += pose.y;
            if frame.sigma > Pixels::ZERO {
                let mask = ContentMask {
                    bounds: bounds.dilate(frame.sigma * 3.),
                };
                let painted = window.with_content_mask(Some(mask), |window| {
                    surface.paint(&line, bounds, frame, window, cx)
                });
                if painted.is_some() {
                    return;
                }
            }
            if fit_outgoing && line.width > bounds.size.width + px(1.) {
                return;
            }
            let _ = line.paint(
                bounds.origin,
                bounds.size.height,
                TextAlign::Left,
                None,
                window,
                cx,
            );
        },
    )
    .absolute()
    .inset_0()
}

// The inline and standalone wheels share the same shaped glyphs and local samples.
pub(super) struct RollerInk {
    line: gpui_kit::ShapedLine,
    pose: Pose,
    samples: usize,
}

impl RollerInk {
    pub(super) fn new(text: SharedString, pose: Pose, window: &Window) -> Self {
        let mut style = window.text_style();
        let size = style.font_size.to_pixels(window.rem_size()) * pose.scale;
        let blurred = pose.blur * window.scale_factor() > 0.4;
        let samples = if blurred { 17 } else { 1 };
        let alpha = pose.alpha.min(1.);
        let gain = if samples == 1 {
            alpha
        } else {
            1. - (1. - alpha.min(0.92)).powf(1. / samples as f32)
        };
        style.color = style.color.opacity(gain);
        let runs = [style.to_run(text.len())];
        let line = window.text_system().shape_line(text, size, &runs, None);
        Self {
            line,
            pose,
            samples,
        }
    }

    pub(super) fn paint(
        self,
        bounds: gpui_kit::Bounds<Pixels>,
        center: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Self {
            line,
            pose,
            samples,
        } = self;
        let x = if center {
            bounds.center().x - line.width * 0.5
        } else {
            bounds.left() + line.width * (1. / pose.scale - 1.) * 0.5
        };
        for i in 0..samples {
            let u = i as f32 / samples as f32;
            let radius = px(pose.blur * (-0.5 * (1. - u).ln()).sqrt());
            let (dy, dx) = (i as f32 * 2.399963).sin_cos();
            let origin = point(x + radius * dx, bounds.top() + pose.y + radius * dy);
            let _ = line.paint(
                origin,
                bounds.size.height,
                TextAlign::Left,
                None,
                window,
                cx,
            );
        }
    }
}

pub(super) fn ink(text: SharedString, pose: Pose, center: bool) -> impl IntoElement {
    canvas(
        move |_, window, _| RollerInk::new(text, pose, window),
        move |bounds, ink, window, cx| ink.paint(bounds, center, window, cx),
    )
    .absolute()
    .inset_0()
}

impl RenderOnce for ChangingText {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let snap = cx.reduce_motion()
            || window.is_a11y_active()
            || !window.is_window_active()
            || !window.is_visible();
        let now = match self.slot {
            TextSlot::Group(group) => group.now,
            _ => Instant::now(),
        };
        let body = window.with_element_namespace(self.id.clone(), |window| match self.mode {
            Mode::Count(_) | Mode::Formatted(_) => {
                let state = window
                    .use_keyed_state("wheel", cx, |_, _| RefCell::<wheel::Counter>::default());
                state
                    .read(cx)
                    .borrow_mut()
                    .render(&self.value, self.mode, now, snap, window)
            }
            _ => {
                let state =
                    window.use_keyed_state("layers", cx, |_, _| RefCell::<Layers>::default());
                let mut layers = state.read(cx).borrow_mut();
                layers.update(&self.value, self.mode, now, snap);
                layers.render(self.mode, now, window, self.slot)
            }
        });
        body.id(self.id).aria_label(self.value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn page_names_survive_a_view_change_but_not_a_page_without_a_title() {
        let shell = BlurTextState::default();
        let resources = shell.clone();
        let now = Instant::now();
        shell
            .0
            .borrow_mut()
            .update(&"实例".into(), Mode::Replace, now, false);
        resources
            .0
            .borrow_mut()
            .update(&"资源".into(), Mode::Replace, now, false);
        assert_eq!(shell.0.borrow().slots.len(), 2);
        shell.reset();
        resources
            .0
            .borrow_mut()
            .update(&"资源".into(), Mode::Replace, now, false);
        let layers = shell.0.borrow();
        assert_eq!(layers.slots.len(), 1);
        assert!(!layers.slots[0].layer.running());
    }

    #[test]
    fn in_place_blur_keeps_glyph_size_and_baseline_when_interrupted() {
        let mut layers = Layers::default();
        let now = Instant::now();
        let mut changed = false;
        for (millis, name) in [(0, "long value"), (20, "A"), (70, "A"), (90, "long value")] {
            let time = now + Duration::from_millis(millis);
            layers.update(&name.into(), Mode::InPlace, time, false);
            for slot in &layers.slots {
                let pose = slot.pose(Mode::InPlace, time, px(18.), 1.5, 1.);
                assert_eq!(pose.scale, 1.);
                assert_eq!(pose.y, Pixels::ZERO);
                changed |= pose.blur > 0.;
            }
        }
        assert!(changed);
    }

    #[test]
    fn interrupted_blur_restores_the_same_layer_and_velocity() {
        let now = Instant::now();
        let mid = now + Duration::from_millis(71);
        let mut layers = Layers::default();
        let a = "未连接".into();
        let b = "正在连接…".into();
        layers.update(&a, Mode::Replace, now, false);
        layers.update(&b, Mode::Replace, now, false);
        layers.update(&b, Mode::Replace, mid, false);
        let pose = layers.slots[0].layer.frame;
        assert!(pose.velocity < 0.);
        layers.update(&a, Mode::Replace, mid, false);
        assert_eq!(layers.slots[0].layer.frame, pose);
        assert_eq!(layers.slots.len(), 2);
        layers.update(&a, Mode::Replace, mid + Duration::from_secs(1), false);
        assert_eq!(layers.slots.len(), 1);
        assert_eq!(layers.slots[0].text, a);
    }

    #[test]
    fn roll_sides_follow_direction_and_reduce_motion_snaps() {
        for forward in [false, true] {
            let now = Instant::now();
            let mid = now + Duration::from_millis(45);
            let mode = Mode::Roll(forward);
            let mut layers = Layers::default();
            let a = "Sunday".into();
            let b = "Monday".into();
            layers.update(&a, mode, now, false);
            layers.update(&b, mode, now, false);
            layers.update(&b, mode, mid, false);
            let entry = layers.slots[1].pose(mode, mid, px(24.), 1., 1.);
            let exit = layers.slots[0].pose(mode, mid, px(24.), 1., 1.);
            assert_eq!(entry.y > Pixels::ZERO, forward);
            assert_eq!(exit.y < Pixels::ZERO, forward);
            layers.update(&a, mode, mid, true);
            assert_eq!(layers.slots.len(), 1);
            assert!(!layers.slots[0].layer.running());
            assert_eq!(layers.slots[0].alpha(mid), 1.);
        }
    }
}
