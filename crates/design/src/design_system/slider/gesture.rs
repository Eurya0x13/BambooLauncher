// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// M3Slider.kt, adapted to the shared pointer stream.

use super::motion::{Action, Motion};
use super::*;
use crate::design_system::{AxisDrag, gesture::TouchThresholds};
use crate::pointer::axis_drag;
use gpui_kit::base::slider::{SliderEvent, SliderValue};
use gpui_kit::{HitboxBehavior, Point, PointerKind, TouchPhase};
use std::{cell::Cell, rc::Rc};

// The launcher's sliders are linear and their step grid starts at min, including negative minima.
fn quantize(p: f32, min: f32, max: f32, step: f32) -> f32 {
    // Match GPUI's End key even when the last step is shorter than half a step.
    if p >= 1. {
        return max;
    }
    let distance = p.max(0.) * (max - min);
    if step.is_finite() && step > 0. {
        (min + (distance / step).round() * step).min(max)
    } else {
        min + distance
    }
}

// A cancellation can write the initial value back. Only crossing a real
// detent or tapping another stop should tick, never a rollback or key edit.
#[cfg(any(test, target_os = "android"))]
fn tick(touch: bool, action: Action, step: f32) -> bool {
    touch
        && step.is_finite()
        && step > 0.
        && matches!(action, Action::Change(_) | Action::Release(Some(_)))
}

// M3Slider.kt SliderTicks. Continuous tracks signal each end once, and only
// rearm after the thumb leaves its 0.1% dead zone. A new press starts fresh.
#[cfg(any(test, target_os = "android"))]
#[derive(Clone, Copy, Default)]
pub(super) struct EndStops {
    low: bool,
    high: bool,
}

#[cfg(any(test, target_os = "android"))]
impl EndStops {
    pub(super) fn reached(&mut self, action: Action, changed: bool) -> bool {
        let progress = match action {
            Action::Change(p) => p,
            Action::Release(Some(p)) if changed => p,
            _ => return false,
        };
        if progress > 0.001 {
            self.low = false;
        }
        if progress < 0.999 {
            self.high = false;
        }
        if progress <= 0. && !self.low {
            self.low = true;
            return true;
        }
        if progress >= 1. && !self.high {
            self.high = true;
            return true;
        }
        false
    }
}

struct Gesture {
    state: Entity<SliderState>,
    motion: Rc<Cell<Motion>>,
    bounds: Bounds<Pixels>,
    scale: f32,
    rtl: bool,
    reduce: bool,
}

impl Gesture {
    fn begin(&self, at: Point<Pixels>, touch: Option<TouchThresholds>, cx: &App) {
        let mut motion = self.motion.get();
        let start = f32::from(at.x - self.bounds.left()) / self.scale;
        let inset = f32::from(SLIDER_HANDLE_WIDTH) / 2.;
        let p = ((start - inset) / motion.width).clamp(0., 1.);
        let origin = if self.rtl { 1. - p } else { p };
        let initial = self.state.read(cx).value().end();
        motion.begin(
            at,
            touch,
            origin,
            initial,
            inset + f32::from(SLIDER_HANDLE_GAP),
        );
        self.motion.set(motion);
    }

    fn update(&self, at: Point<Pixels>, phase: TouchPhase, window: &mut Window, cx: &mut App) {
        let mut motion = self.motion.get();
        #[cfg(target_os = "android")]
        let touch = motion.active(true);
        let action = match phase {
            TouchPhase::Started => return,
            TouchPhase::Moved => motion.drag(at, self.scale, self.rtl, self.reduce),
            TouchPhase::Ended => motion.end(false),
            TouchPhase::Cancelled => motion.end(true),
        };
        self.motion.set(motion);
        if matches!(action, Action::Idle) {
            return;
        }
        self.state.update(cx, |state, cx| {
            let old = state.value();
            let next = match action {
                Action::Change(p) | Action::Release(Some(p)) => {
                    quantize(p, state.min_value(), state.max_value(), state.step_value())
                }
                Action::Cancel(initial) => initial,
                _ => old.end(),
            };
            let value = match old {
                SliderValue::Single(_) => SliderValue::Single(next),
                SliderValue::Range(start, _) => SliderValue::Range(start, next.max(start)),
            };
            #[cfg(target_os = "android")]
            if touch {
                let mut frame = self.motion.get();
                let step = state.step_value();
                let changed = old != value;
                let endpoint = !(step.is_finite() && step > 0.)
                    && crate::android::launcher(cx)
                    && frame.ends.reached(action, changed);
                if endpoint || (changed && tick(touch, action, step)) {
                    frame.ticks.segment(cx);
                }
                self.motion.set(frame);
            }
            if old != value {
                state.set_value(value, window, cx);
                cx.emit(SliderEvent::Change(value));
            }
            if matches!(action, Action::Release(_)) {
                cx.emit(SliderEvent::Release(value));
            }
        });
    }
}

pub(super) fn sensor(
    slider: &SquareSlider,
    motion: Rc<Cell<Motion>>,
    rtl: bool,
    reduce: bool,
    steps: f32,
) -> impl IntoElement + use<> {
    let state = slider.state.clone();
    let focus = slider.focus.clone();
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |bounds, hit, window, _| {
            let scale = f32::from(window.rem_size()) / 16.;
            let mut frame = motion.get();
            let width =
                (f32::from(bounds.size.width) / scale - f32::from(SLIDER_HANDLE_WIDTH)).max(1.);
            if frame.layout(width, scale, rtl, steps) {
                window.request_animation_frame();
            }
            motion.set(frame);
            let view = window.current_view();
            let gesture = Gesture {
                state,
                motion,
                bounds,
                scale,
                rtl,
                reduce,
            };
            axis_drag(&hit, AxisDrag::Horizontal, window, move |e, window, cx| {
                let touch = e.kind == PointerKind::Touch;
                let motion = gesture.motion.get();
                if e.phase == TouchPhase::Started {
                    if motion.active(false) || motion.active(true) {
                        return false;
                    }
                    if !touch {
                        focus.focus(window, cx);
                    }
                    let thresholds = touch.then(|| TouchThresholds::new(window));
                    gesture.begin(e.position, thresholds, cx);
                } else if motion.active(touch) {
                    if e.phase == TouchPhase::Ended {
                        e.consume_down();
                    }
                    gesture.update(e.position, e.phase, window, cx);
                } else {
                    return false;
                }
                cx.notify(view);
                true
            });
        },
    )
    .absolute()
    .inset_0()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::px;

    #[test]
    fn a_claimed_drag_can_leave_the_track_and_reverse_before_release() {
        let at = |x, y| point(px(x), px(y));
        for touch in [false, true] {
            let mut motion = Motion::new(0.5, Instant::now());
            motion.width = 200.;
            motion.begin(
                at(100., 20.),
                touch.then_some(TouchThresholds::TEST),
                0.5,
                50.,
                8.,
            );
            let first = motion.drag(at(132., 20.), 1., false, false);
            assert!(matches!(first, Action::Change(_)));
            let over = motion.drag(at(500., -800.), 1., false, false);
            assert_eq!(over, Action::Change(1.));
            assert!(motion.active(touch));
            let back = motion.drag(at(-200., 400.), 1., false, false);
            assert_eq!(back, Action::Change(0.));
            assert_eq!(motion.end(false), Action::Release(None));
            assert_eq!(motion.end(false), Action::Idle);
        }
    }

    #[test]
    fn continuous_end_stops_rearm_after_leaving_and_ignore_rollback() {
        let mut ends = EndStops::default();
        assert!(ends.reached(Action::Change(0.), false));
        assert!(!ends.reached(Action::Change(0.0005), true));
        assert!(!ends.reached(Action::Change(0.), true));
        assert!(!ends.reached(Action::Change(0.002), true));
        assert!(ends.reached(Action::Change(0.), true));
        assert!(ends.reached(Action::Change(1.), true));
        assert!(!ends.reached(Action::Change(0.9995), true));
        assert!(!ends.reached(Action::Change(1.), true));
        assert!(!ends.reached(Action::Cancel(0.), true));
        assert!(!ends.reached(Action::Release(None), true));
        assert!(!ends.reached(Action::Release(Some(0.)), false));
        assert!(ends.reached(Action::Release(Some(0.)), true));
    }

    #[test]
    fn haptic_ticks_require_a_discrete_touch_change_and_never_fire_on_rollback() {
        assert!(tick(true, Action::Change(0.75), 512.));
        assert!(tick(true, Action::Release(Some(0.25)), 1.));
        for action in [Action::Idle, Action::Cancel(512.), Action::Release(None)] {
            assert!(!tick(true, action, 512.));
        }
        for step in [0., -1., f32::NAN, f32::INFINITY] {
            assert!(!tick(true, Action::Change(0.75), step));
        }
        assert!(!tick(false, Action::Change(0.75), 512.));
    }

    #[test]
    fn steps_start_at_the_minimum_and_leave_continuous_values_alone() {
        assert_eq!(quantize(0.37, -10., 90., 5.), 25.);
        assert_eq!(quantize(0.37, -10., 90., 0.), 27.);
        assert_eq!(quantize(1.1, 20., 99., 10.), 99.);
        assert_eq!(quantize(1., 20., 94., 10.), 94.);
        assert_eq!(quantize(1., 20., 21., 10.), 21.);
        assert_eq!(quantize(-0.2, 20., 99., 10.), 20.);
    }
}
