// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
use super::*;
use crate::design_system::tokens::SPRING_SETTLE;
use bamboo_design::pointer::{Transform2d, transform_2d};
use gpui_kit::{HitboxBehavior, PinchEvent, Size, TouchPhase, canvas};

const DOUBLE_TAP_ZOOM: f32 = 2.2;
const DISMISS_SPEED: f32 = 880.;

#[derive(Clone, Copy)]
struct Drag {
    start: Point<Pixels>,
    last: Point<Pixels>,
    moved: bool,
    caught_rebound: bool,
    double: bool,
    pan: bool,
}

pub(super) struct Motion {
    x: MotionSpring,
    y: MotionSpring,
    pan_x: MotionSpring,
    pan_y: MotionSpring,
    zoom: MotionSpring,
    drag: Option<Drag>,
    pinch: Option<Point<Pixels>>,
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
            pinch: None,
            tap: None,
        }
    }
}

fn closes(y: f32, speed: f32, threshold: f32) -> bool {
    y.abs() >= threshold || speed.abs() >= DISMISS_SPEED
}

#[cfg(any(test, target_os = "android"))]
fn crossed_threshold(event: &Contact, before: f32, after: f32) -> bool {
    let limit = f32::from(event.threshold);
    event.touch
        && event.phase == TouchPhase::Moved
        && (before.abs() >= limit) != (after.abs() >= limit)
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
        self.pinch = None;
        self.tap = None;
        self.stop_coast();
        if let Some(drag) = self.drag.take()
            && !drag.pan
            && (drag.moved || drag.caught_rebound)
        {
            // A cancellation (including a second finger) has no release velocity.
            self.rebound(Point::default(), now, reduce);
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
        self.pinch = None;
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

    fn pinch(&mut self, e: &PinchEvent, view: Size<Pixels>, fit: Size<Pixels>) {
        match e.phase {
            TouchPhase::Started => {
                self.tap = None;
                self.drag = None;
                self.pinch = Some(e.position);
                self.zoom = MotionSpring::rest(self.zoom.value().max(1.));
                self.pan_x = MotionSpring::rest(self.pan_x.value());
                self.pan_y = MotionSpring::rest(self.pan_y.value());
            }
            TouchPhase::Moved => {
                let Some(previous) = self.pinch else { return };
                let old = self.zoom.value();
                let next = (old * (1. + e.delta)).clamp(1., DOUBLE_TAP_ZOOM * 2.);
                let center = point(view.width, view.height) * 0.5;
                let pan = point(px(self.pan_x.value()), px(self.pan_y.value()));
                // Keep the image point below the old centroid under the new
                // centroid, including a pure two-finger translation.
                let offset = e.position - center + (center + pan - previous) * (next / old);
                self.zoom = MotionSpring::rest(next);
                self.pan_x = MotionSpring::rest(0.);
                self.pan_y = MotionSpring::rest(0.);
                self.pan(offset, fit);
                self.pinch = Some(e.position);
            }
            TouchPhase::Ended | TouchPhase::Cancelled => self.pinch = None,
        }
    }

    fn stop_coast(&mut self) {
        if !self.zoom.running() {
            self.pan_x = MotionSpring::rest(self.pan_x.value());
            self.pan_y = MotionSpring::rest(self.pan_y.value());
        }
    }

    fn coast(&mut self, event: &Contact, now: Instant, reduced: bool) {
        if reduced || !self.zoomed() {
            return;
        }
        let room = (self.zoom.value() - 1.) * 0.5;
        // Project by one time constant of the existing critical spring.
        // A bounded launch may reach the edge, but never shoot past it.
        let omega = std::f32::consts::TAU / SPRING_SETTLE.0;
        let coast = |axis: &mut MotionSpring, span: Pixels, speed: f32| {
            if speed.abs() < event.tuning.min_fling_velocity {
                return;
            }
            let bound = f32::from(span * room);
            let release = axis.value();
            let target = (release + speed / omega).clamp(-bound, bound);
            if target != release {
                let launch = (target - release) * omega;
                axis.fling(target, now, MotionPreset::SettlePx, launch, false);
            }
        };
        coast(&mut self.pan_x, event.fit.width, event.velocity.x);
        coast(&mut self.pan_y, event.fit.height, event.velocity.y);
    }

    fn step(&mut self, event: &Contact, now: Instant, reduced: bool) -> Option<Action> {
        let position = event.position;
        let tuning = &event.tuning;
        if event.phase == TouchPhase::Started {
            self.stop_coast();
            let double = !event.resumed
                && self.tap.take().is_some_and(|(time, at)| {
                    event.touch
                        && now.saturating_duration_since(time) <= tuning.multi_tap_interval
                        && (position - at).magnitude() <= f64::from(tuning.multi_tap_slop)
                });
            let pan = event.resumed || self.zoomed() || self.zoom.value() > 1.02;
            let caught_rebound = !pan && (self.x.running() || self.y.running());
            if caught_rebound {
                // Hold the last painted offset until this contact moves or ends.
                self.x = MotionSpring::rest(self.x.value());
                self.y = MotionSpring::rest(self.y.value());
            }
            self.drag = Some(Drag {
                caught_rebound,
                start: position,
                last: position,
                moved: event.resumed,
                double: !event.resumed && (event.double || double),
                pan,
            });
            return None;
        }

        if event.phase == TouchPhase::Cancelled {
            self.cancel(now, reduced);
            return None;
        }
        let mut drag = self.drag.take()?;
        let distance = position - drag.start;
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
            if drag.caught_rebound {
                self.rebound(Point::default(), now, reduced);
                return None;
            }
            if drag.double {
                return Some(Action::Zoom(Some(position)));
            }
            if !drag.pan && !event.rect.contains(&position) {
                return Some(Action::Close(None));
            }
            if event.touch {
                self.tap = Some((now, position));
            }
        } else if !drag.pan {
            let speed = event.velocity;
            if closes(
                self.y.value(),
                speed.y / event.scale,
                event.threshold.into(),
            ) {
                return Some(Action::Close(closing_speed(speed.y, event.height)));
            }
            self.rebound(speed, now, reduced);
        } else {
            self.coast(event, now, reduced);
        }
        None
    }
}

struct Contact {
    tuning: gpui_kit::GestureTuning,
    resumed: bool,
    velocity: Point<f32>,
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
        move |_, hit, window, cx| {
            transform_2d(
                "lightbox-transform",
                &hit,
                false,
                window,
                cx,
                move |step, window, cx| {
                    let _ = viewer.update(cx, |v, cx| {
                        if v.open.target() == 0. {
                            return;
                        }
                        let view = window.viewport_size();
                        match step {
                            Transform2d::Pinch(e) => v.motion.pinch(&e, view, fit),
                            Transform2d::Drag {
                                phase,
                                position,
                                touch,
                                double,
                                resumed,
                                time,
                                velocity,
                                ..
                            } => {
                                let event = Contact {
                                    tuning: bamboo_design::design_system::gesture_tuning(window),
                                    resumed,
                                    velocity,
                                    touch,
                                    double,
                                    phase,
                                    position,
                                    threshold,
                                    rect,
                                    fit,
                                    height: view.height,
                                    scale: f32::from(window.rem_size()) / 16.,
                                };
                                #[cfg(target_os = "android")]
                                let before = v.motion.y.value();
                                let action = v.motion.step(&event, time, cx.reduce_motion());
                                #[cfg(target_os = "android")]
                                if crossed_threshold(&event, before, v.motion.y.value()) {
                                    use bamboo_design::android::{Haptic, feedback};
                                    feedback(cx, Haptic::GestureThreshold);
                                }
                                if let Some(action) = action {
                                    v.act(action, window, cx);
                                }
                            }
                        }
                        cx.notify();
                    });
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
            resumed: false,
            velocity: Point::default(),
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
    fn dismissal_feedback_only_crosses_the_distance_boundary_during_touch_moves() {
        let mut e = contact();
        e.phase = TouchPhase::Moved;
        assert!(crossed_threshold(&e, 103., 104.));
        assert!(crossed_threshold(&e, -104., -103.));
        assert!(!crossed_threshold(&e, 104., 150.));
        e.touch = false;
        assert!(!crossed_threshold(&e, 103., 104.));
        e.touch = true;
        e.phase = TouchPhase::Cancelled;
        assert!(!crossed_threshold(&e, 150., 0.));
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
    fn fling_uses_the_canvas_velocity_and_is_limited_to_four_screens_per_second() {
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
            if i == 4 {
                event.velocity = point(0., -1000.);
            }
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
    fn only_a_normal_release_hands_both_velocity_axes_to_the_rebound() {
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
                if i == 4 {
                    event.velocity = point(-250., 500.);
                }
                assert!(
                    state
                        .step(&event, start + Duration::from_millis(16 * i), false)
                        .is_none()
                );
            }
            if phase == TouchPhase::Cancelled {
                assert_eq!(state.x.velocity(), 0.);
                assert_eq!(state.y.velocity(), 0.);
            } else {
                assert!((state.x.velocity() + 250.).abs() < 0.01);
                assert!((state.y.velocity() - 500.).abs() < 0.01);
            }
            assert!(!state.sample(start + Duration::from_millis(80), true));
            assert_eq!(state.y.value(), 0.);
            assert_eq!(state.y.velocity(), 0.);
            assert!(!state.sample(start + Duration::from_millis(96), false));
        }
    }

    #[test]
    fn catching_a_rebound_holds_the_visible_position_and_never_becomes_a_tap() {
        use TouchPhase::*;
        for finish in [Ended, Cancelled, Moved] {
            let start = Instant::now();
            let at = |ms| start + Duration::from_millis(ms);
            let mut state = Motion::default();
            let mut e = contact();
            state.step(&e, start, false);
            e.phase = Ended;
            e.position += point(px(30.), px(60.));
            assert!(state.step(&e, at(80), false).is_none());
            assert!(state.sample(at(112), false));
            let held = point(state.x.value(), state.y.value());
            assert!(held.x > 0. && held.y > 0.);

            e.phase = Started;
            state.step(&e, at(112), false);
            assert!(!state.sample(at(200), false));
            assert_eq!(point(state.x.value(), state.y.value()), held);

            e.phase = finish;
            if finish == Moved {
                e.position += point(px(12.), px(-24.));
                state.step(&e, at(220), false);
                assert_eq!(
                    point(state.x.value(), state.y.value()),
                    held + point(12., -24.)
                );
                e.phase = Ended;
            }
            assert!(state.step(&e, at(240), false).is_none());
            assert!(state.tap.is_none());
            assert!(state.x.running() && state.y.running());
            assert!(!state.sample(at(2500), false));
            assert_eq!(point(state.x.value(), state.y.value()), Point::default());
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

    #[test]
    fn pinch_anchors_the_image_and_the_survivor_cannot_dismiss_or_double_tap() {
        let mut motion = Motion::default();
        let mut e = contact();
        let now = Instant::now();
        assert!(motion.step(&e, now, false).is_none());
        let mut pinch = PinchEvent {
            phase: TouchPhase::Started,
            position: point(px(300.), px(200.)),
            ..Default::default()
        };
        motion.pinch(&pinch, e.fit, e.fit);
        pinch.phase = TouchPhase::Moved;
        pinch.position.x += px(20.);
        pinch.delta = 1.;
        motion.pinch(&pinch, e.fit, e.fit);
        assert_eq!(motion.zoom.value(), 2.);
        assert_eq!(motion.pan_x.value(), 120.);
        pinch.position.y += px(12.);
        pinch.delta = 0.;
        motion.pinch(&pinch, e.fit, e.fit);
        assert_eq!(motion.pan_y.value(), 12.);
        pinch.phase = TouchPhase::Ended;
        motion.pinch(&pinch, e.fit, e.fit);

        e.resumed = true;
        e.double = true;
        assert!(motion.step(&e, now, false).is_none());
        e.phase = TouchPhase::Moved;
        e.position.x += px(5.);
        assert!(motion.step(&e, now, false).is_none());
        assert_eq!(motion.pan_x.value(), 125.);
        e.phase = TouchPhase::Ended;
        e.velocity = point(500., 0.);
        assert!(motion.step(&e, now, false).is_none());
        assert!(motion.pan_x.target() > 125.);
        assert!(motion.tap.is_none());
        e.phase = TouchPhase::Started;
        e.resumed = false;
        assert!(motion.step(&e, now, false).is_none());
        assert!(!motion.pan_x.running());
        assert_eq!(motion.pan_x.value(), 125.);
    }
}
