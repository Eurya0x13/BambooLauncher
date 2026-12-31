// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
use super::*;
use crate::design_system::VelocityTracker;
use gpui_kit::{
    GestureTuning, HitboxBehavior, MouseButton, MouseDownEvent, MouseExitEvent, MouseMoveEvent,
    MouseUpEvent, Size, TouchDragEvent, TouchPhase, canvas,
};

const DOUBLE_TAP_ZOOM: f32 = 2.2;
const DISMISS_SPEED: f32 = 880.;

#[derive(Clone, Copy)]
struct Drag {
    touch: bool,
    start: Point<Pixels>,
    last: Point<Pixels>,
    tracker: [VelocityTracker; 2],
    moved: bool,
    double: bool,
    pan: bool,
}

impl Drag {
    fn velocity(&self) -> Point<f32> {
        point(self.tracker[0].velocity(), self.tracker[1].velocity())
    }
}

pub(super) struct Motion {
    x: MotionSpring,
    y: MotionSpring,
    pan_x: MotionSpring,
    pan_y: MotionSpring,
    zoom: MotionSpring,
    drag: Option<Drag>,
    tap: Option<(Instant, Point<Pixels>)>,
}

impl Default for Motion {
    fn default() -> Self {
        Self {
            x: MotionSpring::rest(0.),
            y: MotionSpring::rest(0.),
            pan_x: MotionSpring::rest(0.),
            pan_y: MotionSpring::rest(0.),
            zoom: MotionSpring::rest(1.),
            drag: None,
            tap: None,
        }
    }
}

fn closes(y: f32, speed: f32, threshold: f32) -> bool {
    y.abs() >= threshold || speed.abs() >= DISMISS_SPEED
}

fn closing_speed(speed: f32, height: Pixels) -> Option<f32> {
    (height > px(1.)).then(|| -(speed.abs() / f32::from(height)).min(4.))
}

impl Motion {
    pub(super) fn zoomed(&self) -> bool {
        self.zoom.target() > 1.02
    }

    pub(super) fn sample(&mut self, now: Instant, reduce: bool) -> bool {
        let mut moving = false;
        for spring in [
            &mut self.x,
            &mut self.y,
            &mut self.zoom,
            &mut self.pan_x,
            &mut self.pan_y,
        ] {
            spring.sample(now, reduce);
            moving |= spring.running();
        }
        moving
    }

    pub(super) fn cancel(&mut self, now: Instant, reduce: bool) {
        self.tap = None;
        if let Some(drag) = self.drag.take()
            && drag.moved
            && !drag.pan
        {
            self.rebound(drag.velocity(), now, reduce);
        }
    }

    fn rebound(&mut self, speed: Point<f32>, now: Instant, reduce: bool) {
        self.x
            .fling(0., now, MotionPreset::ControlPx, speed.x, reduce);
        self.y
            .fling(0., now, MotionPreset::ControlPx, speed.y, reduce);
    }

    pub(super) fn close(&mut self, now: Instant, reduce: bool) {
        self.drag = None;
        self.tap = None;
        // Keep the last dismiss offset throughout the shared image transition.
        self.zoom.aim(1., now, MotionPreset::Settle, reduce);
        self.pan_x.aim(0., now, MotionPreset::ControlPx, reduce);
        self.pan_y.aim(0., now, MotionPreset::ControlPx, reduce);
    }

    pub(super) fn zoom(&mut self, at: Option<Point<Pixels>>, view: Size<Pixels>, reduce: bool) {
        let now = Instant::now();
        self.cancel(now, reduce);
        let center = point(view.width, view.height) * 0.5;
        let (target, preset) = if self.zoomed() {
            (1., MotionPreset::Control)
        } else {
            (DOUBLE_TAP_ZOOM, MotionPreset::Pop)
        };
        let offset = (center - at.unwrap_or(center)) * (target - 1.);
        let x = offset.x.clamp(-center.x * 0.8, center.x * 0.8);
        let y = offset.y.clamp(-center.y * 0.6, center.y * 0.6);
        self.zoom.aim(target, now, preset, reduce);
        self.pan_x
            .aim(x.into(), now, MotionPreset::ControlPx, reduce);
        self.pan_y
            .aim(y.into(), now, MotionPreset::ControlPx, reduce);
    }

    pub(super) fn frame(
        &self,
        source: Bounds<Pixels>,
        view: Size<Pixels>,
        fit: Size<Pixels>,
        threshold: Pixels,
        open: f32,
    ) -> (Bounds<Pixels>, f32) {
        let offset = point(px(self.x.value()), px(self.y.value()));
        let span = (view.height * 0.36).max(threshold * 2.);
        let pull = (offset.y.abs() / span).min(0.88);
        let scale = (1. - pull * 0.34) * self.zoom.value();
        let w = fit.width * scale;
        let h = fit.height * scale;
        let pan = point(px(self.pan_x.value()), px(self.pan_y.value()));
        let origin = point((view.width - w) * 0.5, (view.height - h) * 0.5) + offset + pan;
        let top_left = source.origin + (origin - source.origin) * open;
        let extent = size(
            source.size.width + (w - source.size.width) * open,
            source.size.height + (h - source.size.height) * open,
        );
        (
            Bounds::new(top_left, extent),
            open.clamp(0., 1.) * (1. - pull),
        )
    }

    fn pan(&mut self, delta: Point<Pixels>, fit: Size<Pixels>) {
        // Grabbing a shrinking image interrupts it at the last visible zoom.
        if !self.zoomed() && self.zoom.value() > 1.02 {
            self.zoom = MotionSpring::rest(self.zoom.value());
        }
        let room = (self.zoom.value() - 1.).max(0.) * 0.5;
        let shift = |axis: MotionSpring, delta: Pixels, span: Pixels| {
            let limit = f32::from(span * room).max(axis.value().abs());
            MotionSpring::rest((axis.value() + f32::from(delta)).clamp(-limit, limit))
        };
        self.pan_x = shift(self.pan_x, delta.x, fit.width);
        self.pan_y = shift(self.pan_y, delta.y, fit.height);
    }

    fn step(&mut self, event: &Contact, now: Instant, reduced: bool) -> Option<Action> {
        let position = event.position;
        let tuning = &event.tuning;
        if event.phase == TouchPhase::Started {
            let double = self.tap.take().is_some_and(|(time, at)| {
                event.touch
                    && now.saturating_duration_since(time) <= tuning.multi_tap_interval
                    && (position - at).magnitude() <= f64::from(tuning.multi_tap_slop)
            });
            self.drag = Some(Drag {
                touch: event.touch,
                start: position,
                last: position,
                tracker: [VelocityTracker::new(now); 2],
                moved: false,
                double: event.double || double,
                pan: self.zoomed() || self.zoom.value() > 1.02,
            });
            return None;
        }

        if event.phase == TouchPhase::Cancelled {
            self.cancel(now, reduced);
            return None;
        }
        let mut drag = self.drag.take()?;
        let distance = position - drag.start;
        drag.tracker[0].push(now, distance.x.into());
        drag.tracker[1].push(now, distance.y.into());
        drag.moved |= distance.magnitude() > f64::from(tuning.touch_slop);
        if drag.moved {
            let delta = position - drag.last;
            if drag.pan {
                self.pan(delta, event.fit);
            } else {
                self.x = MotionSpring::rest(self.x.value() + f32::from(delta.x));
                self.y = MotionSpring::rest(self.y.value() + f32::from(delta.y));
            }
            drag.last = position;
        }
        if event.phase == TouchPhase::Moved {
            self.drag = Some(drag);
            return None;
        }
        if !drag.moved {
            if drag.double {
                return Some(Action::Zoom(Some(position)));
            }
            if !drag.pan && !event.rect.contains(&position) {
                return Some(Action::Close(None));
            }
            if drag.touch {
                self.tap = Some((now, position));
            }
        } else if !drag.pan {
            let speed = drag.velocity();
            if closes(
                self.y.value(),
                speed.y / event.scale,
                event.threshold.into(),
            ) {
                return Some(Action::Close(closing_speed(speed.y, event.height)));
            }
            self.rebound(speed, now, reduced);
        }
        None
    }
}

struct Contact {
    tuning: GestureTuning,
    touch: bool,
    double: bool,
    phase: TouchPhase,
    position: Point<Pixels>,
    threshold: Pixels,
    rect: Bounds<Pixels>,
    fit: Size<Pixels>,
    height: Pixels,
    scale: f32,
}

pub(super) fn surface(
    rect: Bounds<Pixels>,
    fit: Size<Pixels>,
    threshold: Pixels,
    cx: &Context<Viewer>,
) -> impl IntoElement + use<> {
    let viewer = cx.weak_entity();
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |_, hit, window, _| {
            let dispatch = Rc::new(
                move |touch, phase, position, double, window: &mut Window, cx: &mut App| {
                    let _ = viewer.update(cx, |v, cx| {
                        if v.open.target() == 0.
                            || !window.is_window_active()
                            || (phase == TouchPhase::Started && v.motion.drag.is_some())
                            || (phase != TouchPhase::Started
                                && !v.motion.drag.is_some_and(|d| d.touch == touch))
                        {
                            return;
                        }
                        let event = Contact {
                            tuning: bamboo_design::design_system::gesture_tuning(window),
                            touch,
                            double,
                            phase,
                            position,
                            threshold,
                            rect,
                            fit,
                            height: window.viewport_size().height,
                            scale: f32::from(window.rem_size()) / 16.,
                        };
                        if let Some(action) =
                            v.motion.step(&event, Instant::now(), cx.reduce_motion())
                        {
                            v.act(action, window, cx);
                        }
                        if touch {
                            window.prevent_default();
                        }
                        cx.notify();
                        cx.stop_propagation();
                    });
                },
            );
            let down = dispatch.clone();
            let mouse = hit.clone();
            window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
                if phase.bubble() && mouse.is_hovered(window) && e.button == MouseButton::Left {
                    down(
                        false,
                        TouchPhase::Started,
                        e.position,
                        e.click_count == 2,
                        window,
                        cx,
                    );
                }
            });
            let drag = dispatch.clone();
            window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                if phase.capture() {
                    let step = if e.pressed_button == Some(MouseButton::Left) {
                        TouchPhase::Moved
                    } else {
                        TouchPhase::Cancelled
                    };
                    drag(false, step, e.position, false, window, cx);
                }
            });
            let up = dispatch.clone();
            window.on_mouse_event(move |e: &MouseUpEvent, phase, window, cx| {
                if phase.capture() && e.button == MouseButton::Left {
                    up(false, TouchPhase::Ended, e.position, false, window, cx);
                }
            });
            let exit = dispatch.clone();
            window.on_mouse_event(move |e: &MouseExitEvent, phase, window, cx| {
                if phase.capture() && e.pressed_button != Some(MouseButton::Left) {
                    exit(false, TouchPhase::Cancelled, e.position, false, window, cx);
                }
            });
            window.on_mouse_event(move |e: &TouchDragEvent, phase, window, cx| {
                if phase.bubble()
                    && (e.phase != TouchPhase::Started
                        || (!window.default_prevented() && hit.is_hovered(window)))
                {
                    dispatch(true, e.phase, e.position, false, window, cx);
                }
            });
        },
    )
    .absolute()
    .inset_0()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn vertical_distance_or_fling_dismisses() {
        assert!(!closes(-103., 879., 104.));
        assert!(closes(104., 0., 104.));
        assert!(closes(9., -880., 104.));
    }

    fn contact() -> Contact {
        let view = size(px(800.), px(400.));
        Contact {
            tuning: Default::default(),
            touch: true,
            double: false,
            phase: TouchPhase::Started,
            position: point(px(100.), px(100.)),
            threshold: px(104.),
            rect: Bounds::new(Point::default(), view),
            fit: view,
            height: view.height,
            scale: 1.,
        }
    }

    #[test]
    fn cancellation_and_zoomed_drag_do_not_dismiss_the_viewer() {
        let mut state = Motion::default();
        let mut contact = contact();
        let view = contact.fit;
        for zoom in [false, true] {
            if zoom {
                state.zoom(None, view, true);
            }
            contact.phase = TouchPhase::Started;
            contact.position.y = px(100.);
            assert!(state.step(&contact, Instant::now(), true).is_none());
            contact.phase = TouchPhase::Moved;
            contact.position.y = px(390.);
            assert!(state.step(&contact, Instant::now(), true).is_none());
            contact.phase = if zoom {
                TouchPhase::Ended
            } else {
                TouchPhase::Cancelled
            };
            assert!(state.step(&contact, Instant::now(), true).is_none());
            assert_eq!(state.y.target(), 0.);
            if zoom {
                assert!((state.pan_y.target() - 240.).abs() < 0.001);
            }
        }
    }

    #[test]
    fn double_tap_zoom_tracks_tap_and_returns_to_center() {
        let mut state = Motion::default();
        let view = size(px(800.), px(400.));
        state.zoom(Some(point(px(300.), px(0.))), view, true);
        assert!(state.zoomed());
        assert!((state.pan_x.target() - 120.).abs() < 0.01);
        assert!((state.pan_y.target() - 120.).abs() < 0.01);
        state.zoom(None, view, true);
        assert_eq!(state.pan_x.target(), 0.);
        assert_eq!(state.pan_y.target(), 0.);
    }

    #[test]
    fn fling_uses_recent_samples_and_is_limited_to_four_screens_per_second() {
        let start = Instant::now();
        let mut event = contact();
        let mut state = Motion::default();
        assert!(state.step(&event, start, false).is_none());
        event.phase = TouchPhase::Ended;
        event.position.y += px(20.);
        assert!(
            state
                .step(&event, start + Duration::from_millis(2), false)
                .is_none()
        );
        assert_eq!(state.y.velocity(), 0.);

        let mut state = Motion::default();
        for i in 0..=4 {
            event.phase = match i {
                0 => TouchPhase::Started,
                4 => TouchPhase::Ended,
                _ => TouchPhase::Moved,
            };
            event.position.y = px(100. - 16. * i as f32);
            let action = state.step(&event, start + Duration::from_millis(i * 16), false);
            if i == 4 {
                assert!(matches!(action, Some(Action::Close(Some(v))) if (v + 2.5).abs() < 0.01));
                assert_eq!(state.y.value(), -64.);
            } else {
                assert!(action.is_none());
            }
        }
        assert_eq!(closing_speed(8000., event.height), Some(-4.));
        assert_eq!(closing_speed(8000., px(0.)), None);
    }

    #[test]
    fn rebound_inherits_both_axes_and_reduced_motion_clears_velocity() {
        for phase in [TouchPhase::Cancelled, TouchPhase::Ended] {
            let start = Instant::now();
            let mut event = contact();
            let mut state = Motion::default();
            for i in 0..=4 {
                event.phase = match i {
                    0 => TouchPhase::Started,
                    4 => phase,
                    _ => TouchPhase::Moved,
                };
                event.position = point(px(100. - 4. * i as f32), px(100. + 8. * i as f32));
                assert!(
                    state
                        .step(&event, start + Duration::from_millis(16 * i), false)
                        .is_none()
                );
            }
            assert!((state.x.velocity() + 250.).abs() < 0.01);
            assert!((state.y.velocity() - 500.).abs() < 0.01);
            assert!(!state.sample(start + Duration::from_millis(80), true));
            assert_eq!(state.y.value(), 0.);
            assert_eq!(state.y.velocity(), 0.);
            assert!(!state.sample(start + Duration::from_millis(96), false));
        }
    }

    #[test]
    fn a_drag_during_zoom_out_takes_over_the_visible_scale_and_pan() {
        let mut state = Motion::default();
        let mut event = contact();
        state.zoom(Some(event.position), event.fit, true);
        state.zoom(None, event.fit, false);
        let now = Instant::now() + Duration::from_millis(48);
        assert!(state.sample(now, false));
        let scale = state.zoom.value();
        let x = state.pan_x.value();
        assert!(scale > 1.02);
        assert!(state.step(&event, now, false).is_none());
        event.phase = TouchPhase::Moved;
        event.position.x -= px(10.);
        assert!(state.step(&event, now, false).is_none());
        assert_eq!(state.zoom.target(), scale);
        assert_eq!(state.pan_x.value(), x - 10.);
        event.phase = TouchPhase::Ended;
        event.position.y += px(160.);
        assert!(state.step(&event, now, false).is_none());
        assert_eq!(state.y.value(), 0.);
    }

    #[test]
    fn window_slop_and_tap_interval_control_touch_zoom() {
        for (interval, zooms) in [(90, false), (110, true)] {
            let mut state = Motion::default();
            let mut event = contact();
            event.tuning.touch_slop = px(14.);
            event.tuning.multi_tap_interval = Duration::from_millis(interval);
            let now = Instant::now();
            assert!(state.step(&event, now, false).is_none());
            event.phase = TouchPhase::Ended;
            event.position.x += px(12.);
            assert!(state.step(&event, now, false).is_none());
            assert!(state.tap.is_some());

            let second = now + Duration::from_millis(100);
            event.phase = TouchPhase::Started;
            assert!(state.step(&event, second, false).is_none());
            event.phase = TouchPhase::Ended;
            let action = state.step(&event, second, false);
            assert_eq!(matches!(action, Some(Action::Zoom(Some(_)))), zooms);
        }
    }

    #[test]
    fn claimed_touch_recognizes_a_double_tap_but_not_after_cancellation() {
        for interrupted in [false, true] {
            let mut state = Motion::default();
            let mut event = contact();
            let now = Instant::now();
            assert!(state.step(&event, now, false).is_none());
            event.phase = TouchPhase::Ended;
            assert!(state.step(&event, now, false).is_none());
            if interrupted {
                state.cancel(now, false);
            }
            event.phase = TouchPhase::Started;
            assert!(state.step(&event, now, false).is_none());
            event.phase = TouchPhase::Ended;
            let action = state.step(&event, now, false);
            assert_eq!(matches!(action, Some(Action::Zoom(Some(_)))), !interrupted);
        }
    }
}
