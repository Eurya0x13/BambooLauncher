// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
//! Single-line GPUI adaptations of MochiBlurTransition, MochiDisplacement and MochiCounterText.
#[cfg(feature = "gallery")]
mod wheel;

use crate::design_system::{
    motion::{fade_easing, response::Spring},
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
        let snap = cx.reduce_motion() || window.is_a11y_active() || !window.is_window_active();
        let state = self.0;
        let mut layers = state.0.borrow_mut();
        layers.update(&self.1, Mode::Replace, now, snap);
        if layers.slots.len() == 1 && !layers.slots[0].layer.running() {
            return self.1.into_any_element();
        }
        let width = measure(&self.1, window);
        layers
            .render(Mode::Replace, now, window)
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
}

#[derive(Clone, Copy)]
enum Mode {
    Replace,
    InPlace,
    Roll(bool),
    #[cfg(feature = "gallery")]
    Count(i64),
    #[cfg(feature = "gallery")]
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
    }
}

pub fn blur_text(id: impl Into<ElementId>, text: impl Into<SharedString>) -> ChangingText {
    label(id, text, Mode::Replace)
}

/// Blur moving ink without zooming the glyphs or scaling long values to fit.
pub fn blur_text_in_place(id: impl Into<ElementId>, text: impl Into<SharedString>) -> ChangingText {
    label(id, text, Mode::InPlace)
}

pub fn roll_text(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    forward: bool,
) -> ChangingText {
    label(id, text, Mode::Roll(forward))
}

#[cfg(feature = "gallery")]
pub fn counter_text(id: impl Into<ElementId>, value: i64) -> ChangingText {
    label(id, value.to_string(), Mode::Count(value))
}

const REPLACE_BLUR: f32 = 7.;
const REPLACE_ZOOM: f32 = 0.86;

struct Slot {
    surface: TextLayer,
    text: SharedString,
    layer: Spring,
    sign: f32,
    leaving: bool,
    fade_start: Instant,
    fade_from: f32,
}

impl Slot {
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

    fn pose(&self, mode: Mode, now: Instant, height: Pixels, unit: f32) -> Pose {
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
            _ => (0.94, 0.55, 5.),
        };
        let alpha = smooth(p / 0.86);
        let blur = if p >= 0.997 || alpha < 0.01 {
            0.
        } else {
            radius * unit * (1. - p.max(0.).powf(1.6))
        };
        Pose {
            scale: scale + (1. - scale) * p,
            alpha,
            blur,
            y: height * (1. - p) * self.sign * slide,
        }
    }
}

#[derive(Default)]
struct Layers {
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
            Mode::Roll(true) => 1.,
            Mode::Roll(false) => -1.,
            #[cfg(feature = "gallery")]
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
                slot.fade_from = slot.alpha(now);
                slot.fade_start = now;
                if leaving && !slot.layer.running() {
                    slot.sign = -sign;
                }
                slot.leaving = leaving;
            }
            let (response, damping) = match mode {
                Mode::Roll(_) => (0.34, 1.),
                _ if leaving => (0.28, 1.),
                Mode::Replace | Mode::InPlace => (0.48, 1.),
                #[cfg(feature = "gallery")]
                _ => (0.44, 0.86),
            };
            slot.layer
                .advance(now, f32::from(!leaving), response, damping, 0.001);
            !leaving || slot.layer.running()
        });
    }

    fn render(&mut self, mode: Mode, now: Instant, window: &mut Window) -> Div {
        let height = window.line_height();
        let unit = f32::from(window.rem_size()) / 16.;
        let mut sum = 0.;
        let mut weight = 0.;
        let mut target = 0.;
        let mut body = div().relative().h(height);
        for slot in &self.slots {
            let width = measure(&slot.text, window);
            if !slot.leaving {
                target = f32::from(width);
            }
            let p = slot.layer.frame.position.clamp(0., 1.);
            sum += f32::from(width) * p;
            weight += p;
            let pose = slot.pose(mode, now, height, unit);
            if pose.alpha <= 0.001 {
                continue;
            }
            if matches!(mode, Mode::Replace | Mode::InPlace) {
                body = body.child(replace_ink(slot, pose, unit, matches!(mode, Mode::InPlace)));
            } else {
                body = body.child(ink(slot.text.clone(), pose, false));
            }
        }
        let mut width = sum / weight.max(0.001);
        if matches!(mode, Mode::InPlace) {
            body = body.min_w_0().max_w_full();
            width = width.ceil();
        }
        if matches!(mode, Mode::Roll(_)) {
            let spring = self.roll_width.get_or_insert_with(|| Spring::rest(target));
            width = spring.advance(now, target, 0.34, 1., 0.05).position;
            body = body.overflow_hidden();
        }
        if self.slots.iter().any(|s| s.layer.running())
            || self.roll_width.as_ref().is_some_and(Spring::running)
        {
            window.request_animation_frame();
        }
        body.w(px(width))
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
fn replace_ink(slot: &Slot, pose: Pose, unit: f32, fixed: bool) -> impl IntoElement {
    let text = slot.text.clone();
    let surface = slot.surface.clone();
    let fit_outgoing = slot.leaving && !fixed;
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
            if fixed && line.width > bounds.size.width + px(1.) {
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
            let frame = BlurFrame {
                color: style.color,
                zoom: pose.scale * fit,
                sigma: px(pose.blur.max(REPLACE_BLUR * unit * (1. - fit)) * fit),
                max_sigma: px(REPLACE_BLUR * unit / REPLACE_ZOOM),
            };
            (line, frame)
        },
        move |bounds, (line, frame), window, cx| {
            if f32::from(frame.sigma) * window.scale_factor() > 0.4 {
                let mask = ContentMask {
                    bounds: bounds.dilate(SPACE_S2 * unit),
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

// The separate rolling and per-digit demo effects keep their original sampling.
pub(super) fn ink(text: SharedString, pose: Pose, center: bool) -> impl IntoElement {
    canvas(
        move |_, window, _| {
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
            (line, samples)
        },
        move |bounds, (line, samples), window, cx| {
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
        },
    )
    .absolute()
    .inset_0()
}

impl RenderOnce for ChangingText {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let snap = cx.reduce_motion() || window.is_a11y_active() || !window.is_window_active();
        let now = Instant::now();
        let body = window.with_element_namespace(self.id.clone(), |window| match self.mode {
            #[cfg(feature = "gallery")]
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
                layers.render(self.mode, now, window)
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
                let pose = slot.pose(Mode::InPlace, time, px(18.), 1.5);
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
            let entry = layers.slots[1].pose(mode, mid, px(24.), 1.);
            let exit = layers.slots[0].pose(mode, mid, px(24.), 1.);
            assert_eq!(entry.y > Pixels::ZERO, forward);
            assert_eq!(exit.y < Pixels::ZERO, forward);
            layers.update(&a, mode, mid, true);
            assert_eq!(layers.slots.len(), 1);
            assert!(!layers.slots[0].layer.running());
            assert_eq!(layers.slots[0].alpha(mid), 1.);
        }
    }
}
