// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// M3Slider.kt, adapted to GPUI's separate mouse, touch and accessibility event streams.

use super::motion::{Action, Motion};
use super::*;
use crate::design_system::{gesture::TouchThresholds, motion::lost_mouse_press};
use gpui_kit::base::slider::{SliderEvent, SliderValue};
use gpui_kit::{
    HitboxBehavior, MouseButton, MouseDownEvent, MouseExitEvent, MouseMoveEvent, MouseUpEvent,
    Point, TouchPhase,
};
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
            if old != value {
                #[cfg(target_os = "android")]
                if tick(touch, action, state.step_value()) {
                    crate::android::feedback(cx, crate::android::Haptic::SegmentTick);
                }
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
            let gesture = Rc::new(Gesture {
                state,
                motion,
                bounds,
                scale,
                rtl,
                reduce,
            });
            let down = gesture.clone();
            let area = hit.clone();
            window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
                if phase.bubble() && e.button == MouseButton::Left && area.is_hovered(window) {
                    focus.focus(window, cx);
                    down.begin(e.position, None, cx);
                    cx.stop_propagation();
                    cx.notify(view);
                }
            });
            let moving = gesture.clone();
            window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                if phase.capture() && moving.motion.get().active(false) {
                    let action = if e.pressed_button == Some(MouseButton::Left) {
                        TouchPhase::Moved
                    } else {
                        TouchPhase::Cancelled
                    };
                    moving.update(e.position, action, window, cx);
                    cx.notify(view);
                }
            });
            let up = gesture.clone();
            window.on_mouse_event(move |e: &MouseUpEvent, phase, window, cx| {
                if phase.capture() && e.button == MouseButton::Left && up.motion.get().active(false)
                {
                    up.update(e.position, TouchPhase::Ended, window, cx);
                    cx.notify(view);
                }
            });
            let exit = gesture.clone();
            window.on_mouse_event(move |e: &MouseExitEvent, phase, window, cx| {
                if phase.capture() && lost_mouse_press(e) && exit.motion.get().active(false) {
                    exit.update(bounds.origin, TouchPhase::Cancelled, window, cx);
                    cx.notify(view);
                }
            });
            crate::design_system::AxisDrag::Horizontal.observe(
                hit,
                window,
                move |e, window, cx| {
                    if e.phase == TouchPhase::Started {
                        gesture.begin(e.start_position, Some(TouchThresholds::new(window)), cx);
                    } else if !gesture.motion.get().active(true) {
                        return false;
                    }
                    gesture.update(e.position, e.phase, window, cx);
                    cx.notify(view);
                    true
                },
            );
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
