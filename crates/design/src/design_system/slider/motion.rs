// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// M3Slider.kt. Adapted the gesture, spring and handle-speed calculations to GPUI frames.

use super::super::{FollowSpring, motion::response::Spring};
use crate::design_system::{AxisDrag, MotionPreset, gesture::TouchThresholds};
use gpui_kit::{Pixels, Point};
#[cfg(test)]
use std::time::Duration;
use std::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Action {
    Idle,
    Change(f32),
    Release(Option<f32>),
    Cancel(f32),
}

#[derive(Clone, Copy)]
enum Axis {
    Pending,
    Drag(f32),
}

#[derive(Clone, Copy)]
struct Contact {
    start: Point<Pixels>,
    touch: Option<TouchThresholds>,
    since: Instant,
    hit: bool,
    origin: f32,
    initial: f32,
    axis: Axis,
}

#[derive(Clone, Copy)]
pub(super) struct Motion {
    #[cfg(target_os = "android")]
    pub(super) ticks: crate::android::Detents,
    #[cfg(target_os = "android")]
    pub(super) ends: super::gesture::EndStops,
    pub width: f32,
    scale: f32,
    rtl: bool,
    steps: f32,
    position: Spring,
    press: Spring,
    jelly: FollowSpring,
    previous: f32,
    speed: f32,
    last: Instant,
    contact: Option<Contact>,
}

pub(super) struct Pose {
    pub position: f32,
    pub depth: f32,
    pub rate: f32,
    pub stretch: f32,
    pub offset: f32,
}

const PULL: f32 = 14.;

fn rubber_band(raw: f32, width: f32) -> f32 {
    let p = raw.clamp(0., 1.);
    let over = raw - p;
    let pull = (1. - 1. / (over.abs() * 0.55 + 1.)) * width;
    p + over.signum() * pull / (1. + pull / PULL) / width
}

impl Motion {
    pub fn new(position: f32, now: Instant) -> Self {
        Self {
            #[cfg(target_os = "android")]
            ticks: Default::default(),
            #[cfg(target_os = "android")]
            ends: Default::default(),
            width: 1.,
            scale: 1.,
            rtl: false,
            steps: 0.,
            position: Spring::rest(position),
            press: Spring::rest(0.),
            jelly: FollowSpring::rest(0.),
            previous: position,
            speed: 0.,
            last: now,
            contact: None,
        }
    }

    pub fn layout(&mut self, width: f32, scale: f32, rtl: bool, steps: f32) -> bool {
        let steps = if steps.is_finite() { steps } else { 0. };
        if self.width == width && self.scale == scale && self.rtl == rtl && self.steps == steps {
            return false;
        }
        self.width = width;
        self.scale = scale;
        self.rtl = rtl;
        self.steps = steps;
        self.previous = self.position.frame.position;
        self.speed = 0.;
        self.jelly = FollowSpring::rest(0.);

        // M3Slider restarts its pointer handler when the coordinate system changes.
        self.interrupt()
    }

    // A pending tap or preview must not emit Release after interruption.
    pub fn interrupt(&mut self) -> bool {
        self.contact.take().is_some()
    }

    // Live sliders keep their last written value. Delayed settings may only
    // differ from their committed value while an actual drag owns the preview.
    pub fn restore(self, committed: Option<f32>, current: f32) -> Option<f32> {
        let editing = self
            .contact
            .is_some_and(|c| matches!(c.axis, Axis::Drag(_)));
        committed.filter(|value| !editing && value.is_finite() && *value != current)
    }

    pub fn active(self, touch: bool) -> bool {
        self.contact.is_some_and(|c| c.touch.is_some() == touch)
    }

    pub fn begin(
        &mut self,
        start: Point<Pixels>,
        touch: Option<TouchThresholds>,
        origin: f32,
        initial: f32,
        hit_radius: f32,
    ) {
        let now = Instant::now();
        self.last = now;
        #[cfg(target_os = "android")]
        {
            self.ends = Default::default();
        }
        self.contact = Some(Contact {
            start,
            touch,
            since: now,
            hit: (origin - self.position.frame.position).abs() * self.width <= hit_radius,
            origin,
            initial,
            axis: Axis::Pending,
        });
    }

    pub fn drag(&mut self, at: Point<Pixels>, scale: f32, rtl: bool, reduce: bool) -> Action {
        let Some(c) = &mut self.contact else {
            return Action::Idle;
        };
        let dx = f32::from(at.x - c.start.x) / scale * if rtl { -1. } else { 1. };
        let dy = f32::from(at.y - c.start.y) / scale;
        let radius = c
            .touch
            .map_or_else(|| AxisDrag::mouse_slop(scale), |touch| touch.slop);
        let slop = AxisDrag::horizontal_threshold(dx, dy, f32::from(radius) / scale);
        let base = match c.axis {
            Axis::Drag(base) => base,
            Axis::Pending if dy.abs() > slop && dy.abs() > dx.abs() => {
                self.interrupt();
                return Action::Idle;
            }
            Axis::Pending if dx.abs() <= slop => return Action::Idle,
            Axis::Pending => {
                // Take up the slop once. A reversal must not introduce a second jump.
                let base = if c.hit {
                    self.position.frame.position - slop.copysign(dx) / self.width
                } else {
                    c.origin
                };
                c.axis = Axis::Drag(base);
                base
            }
        };
        let raw = base + dx / self.width;
        let value = raw.clamp(0., 1.);
        self.position = Spring::rest(if reduce {
            value
        } else {
            rubber_band(raw, self.width)
        });
        Action::Change(value)
    }

    pub fn end(&mut self, cancelled: bool) -> Action {
        let Some(c) = self.contact.take() else {
            return Action::Idle;
        };
        match c.axis {
            Axis::Drag(_) if cancelled => Action::Cancel(c.initial),
            Axis::Pending if cancelled => Action::Idle,
            Axis::Pending if !c.hit => Action::Release(Some(c.origin)),
            Axis::Pending | Axis::Drag(_) => Action::Release(None),
        }
    }

    pub fn advance(&mut self, value: f32, now: Instant, reduce: bool) -> bool {
        let dt = now
            .saturating_duration_since(self.last)
            .as_secs_f32()
            .clamp(0.0001, 0.05);
        self.last = now;
        let axis = self.contact.map(|c| c.axis);
        let dragging = matches!(axis, Some(Axis::Drag(_)));
        let waiting = self.contact.is_some_and(|c| {
            matches!(c.axis, Axis::Pending)
                && c.touch
                    .is_some_and(|touch| now.saturating_duration_since(c.since) < touch.tap_timeout)
        });
        let held = f32::from(!waiting && matches!(axis, Some(Axis::Pending | Axis::Drag(_))));
        if reduce {
            let p = if dragging {
                self.position.frame.position.clamp(0., 1.)
            } else {
                value
            };
            self.position = Spring::rest(p);
            self.previous = p;
            self.jelly = FollowSpring::rest(0.);
            self.press = Spring::rest(held);
            self.speed = 0.;
            return waiting;
        }

        // M3Slider uses Compose springs for slide and press. Only the track's jelly
        // follows a moving target with MochiElastic's substepped integrator.
        if !dragging {
            self.position.advance(now, value, 0.36, 0.52, 0.0005);
        }
        self.press.advance_with(now, held, MotionPreset::Settle);
        let p = self.position.frame.position;
        let speed = (p - self.previous).abs() * self.width / dt;
        self.previous = p;
        let tau = if speed >= self.speed { 0.022 } else { 0.010 };
        self.speed += (speed - self.speed) * (1. - (-dt / tau).exp());
        let over = ((p - p.clamp(0., 1.)) * self.width).abs().min(PULL);
        let stretch = over * over / (over + 0.3) * 0.7 / self.width;
        self.jelly.step(stretch, dt, 0.32, 0.38);
        if self.jelly.settled(stretch, 0.5) {
            self.jelly = FollowSpring::rest(stretch);
        }
        waiting
            || self.speed > 24.
            || self.press.running()
            || !self.jelly.settled(stretch, 0.5)
            || self.position.running()
    }

    pub fn pose(self, rtl: bool) -> Pose {
        let p = self.position.frame.position;
        let p = if rtl { 1. - p } else { p };
        let anchor = p.clamp(0., 1.);
        let over = ((p - anchor) * self.width).clamp(-PULL, PULL);
        let pull = over * over.abs() / (over.abs() + 0.3);
        let rate = ((self.speed - 24.) / (240. - 24.)).clamp(0., 1.);
        Pose {
            position: anchor + (over - pull) / self.width,
            depth: self.press.frame.position,
            rate: rate * rate * (3. - 2. * rate),
            stretch: self.jelly.position,
            offset: pull / self.width - anchor * self.jelly.position,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{point, px};

    fn at(x: f32, y: f32) -> Point<Pixels> {
        point(px(x), px(y))
    }

    fn contact(origin: f32) -> Motion {
        let mut motion = Motion::new(0.5, Instant::now());
        motion.width = 200.;
        motion.begin(at(100., 20.), Some(TouchThresholds::TEST), origin, 50., 8.);
        motion
    }

    #[test]
    fn mouse_drag_follows_the_first_pixel_after_axis_takeover() {
        for scale in [0.8, 1., 1.25] {
            let mut motion = Motion::new(0.5, Instant::now());
            motion.width = 200.;
            motion.begin(at(0., 20.), None, 0.5, 50., 8.);
            assert_eq!(
                motion.drag(at(5. * scale, 20.), scale, false, false),
                Action::Idle
            );
            assert_eq!(
                motion.drag(at(6. * scale, 20.), scale, false, false),
                Action::Change(0.505)
            );
            assert_eq!(motion.end(true), Action::Cancel(50.));
        }
    }

    #[test]
    fn diagonal_drag_keeps_its_axis_when_the_finger_turns() {
        let mut motion = contact(0.5);
        let Action::Change(value) = motion.drag(at(107., 25.), 1., false, true) else {
            panic!("expected the same threshold as the parent pan");
        };
        assert!(value > 0.5);
        assert!(matches!(
            motion.drag(at(107., 80.), 1., false, true),
            Action::Change(_)
        ));
        assert_eq!(motion.end(true), Action::Cancel(50.));
    }

    #[test]
    fn track_taps_wait_for_release_and_handle_taps_do_not_jump() {
        let mut track = contact(0.2);
        assert_eq!(track.pose(false).position, 0.5);
        assert_eq!(track.end(false), Action::Release(Some(0.2)));
        assert_eq!(track.end(false), Action::Idle);
        assert_eq!(contact(0.51).end(false), Action::Release(None));
        assert_eq!(contact(0.2).end(true), Action::Idle);
    }

    #[test]
    fn contact_uses_the_platform_delay_and_slop_without_layout_scaling() {
        let touch = TouchThresholds {
            slop: px(12.),
            tap_timeout: Duration::from_millis(64),
        };
        let mut motion = Motion::new(0.5, Instant::now());
        motion.width = 200.;
        motion.begin(at(100., 20.), Some(touch), 0.5, 50., 8.);
        let deadline = motion.last + touch.tap_timeout;
        assert!(motion.advance(0.5, deadline - Duration::from_millis(1), true));
        assert_eq!(motion.pose(false).depth, 0.);
        assert!(!motion.advance(0.5, deadline, true));
        assert_eq!(motion.pose(false).depth, 1.);
        assert_eq!(motion.drag(at(112., 20.), 0.8, false, true), Action::Idle);
        assert!(matches!(
            motion.drag(at(113., 20.), 0.8, false, true),
            Action::Change(_)
        ));
    }

    #[test]
    fn touch_slop_stays_in_window_pixels_at_non_default_density() {
        for scale in [0.8, 1.25] {
            let mut motion = contact(0.5);
            assert_eq!(
                motion.drag(at(107., 20.), scale, false, false),
                Action::Idle
            );
            assert!(matches!(
                motion.drag(at(109., 20.), scale, false, false),
                Action::Change(_)
            ));
            assert_eq!(motion.end(true), Action::Cancel(50.));
        }
    }

    #[test]
    fn a_cancelled_drag_restores_the_initial_value_without_committing() {
        let mut motion = contact(0.5);
        assert_eq!(motion.drag(at(108., 20.), 1., false, false), Action::Idle);
        assert_eq!(
            motion.drag(at(133., 20.), 1., false, false),
            Action::Change(0.625)
        );
        assert_eq!(motion.end(true), Action::Cancel(50.));
        assert_eq!(motion.end(false), Action::Idle);
    }

    #[test]
    fn native_pan_cancel_retires_the_pending_tap_without_changing_the_value() {
        let mut motion = contact(0.2);
        assert_eq!(motion.drag(at(103., 16.), 1., false, false), Action::Idle);
        assert_eq!(motion.end(true), Action::Idle);
        assert!(!motion.active(true));
        assert_eq!(motion.drag(at(180., 7.), 1., false, false), Action::Idle);
        assert_eq!(motion.end(false), Action::Idle);
        assert_eq!(motion.pose(false).position, 0.5);
    }

    #[test]
    fn discrete_values_do_not_pull_the_handle_back_during_a_drag() {
        let mut motion = contact(0.5);
        let start = Instant::now();
        motion.drag(at(133., 20.), 1., true, false);
        motion.advance(0.4, start + Duration::from_millis(17), false);
        assert_eq!(motion.pose(true).position, 0.625);
        assert_eq!(motion.end(false), Action::Release(None));
        assert!(motion.advance(0.4, start + Duration::from_millis(34), false));
        assert!(motion.pose(true).position > 0.6);
        for i in 3..120 {
            motion.advance(0.4, start + Duration::from_millis(i * 17), false);
        }
        assert_eq!(motion.pose(true).position, 0.6);
        assert_eq!(motion.pose(true).rate, 0.);
    }

    #[test]
    fn an_idle_frame_and_a_reversal_start_at_the_last_painted_position_and_velocity() {
        let start = Instant::now();
        let mut motion = Motion::new(0.25, start);
        motion.width = 200.;
        let now = start + Duration::from_secs(2);
        assert!(motion.advance(0.75, now, false));
        assert_eq!(motion.position.frame, FollowSpring::rest(0.25));

        motion.advance(0.75, now + Duration::from_millis(48), false);
        let painted = motion.position.frame;
        assert!(painted.velocity > 0.);
        motion.advance(0.1, now + Duration::from_millis(64), false);
        assert_eq!(motion.position.frame, painted);
        motion.advance(0.1, now + Duration::from_millis(160), false);
        assert!(motion.position.frame.velocity < 0.);
        assert!(!motion.advance(0.1, now + Duration::from_secs(2), true));
        assert_eq!(motion.position.frame, FollowSpring::rest(0.1));
    }

    #[test]
    fn grabbing_a_moving_handle_stops_the_slide_without_flinging_on_release() {
        let now = Instant::now();
        let mut motion = Motion::new(0.25, now);
        motion.width = 200.;
        motion.advance(0.75, now, false);
        motion.advance(0.75, now + Duration::from_millis(48), false);
        let painted = motion.pose(false).position;
        motion.begin(at(100., 20.), Some(TouchThresholds::TEST), painted, 75., 8.);
        motion.drag(at(133., 20.), 1., false, false);
        let dragged = motion.pose(false).position;
        assert!((dragged - painted - 0.125).abs() < 1e-6);
        assert_eq!(motion.end(false), Action::Release(None));
        motion.advance(dragged, now + Duration::from_millis(64), false);
        assert_eq!(motion.position.frame, FollowSpring::rest(dragged));
        assert!(!motion.position.running());
    }

    #[test]
    fn interrupted_previews_restore_only_release_bound_values() {
        for resize in [false, true] {
            let mut motion = contact(0.5);
            motion.drag(at(133., 20.), 1., false, false);
            assert_eq!(motion.restore(Some(50.), 65.), None);
            if resize {
                assert!(motion.layout(160., 1., false, 0.));
            } else {
                assert!(motion.interrupt());
            }
            assert_eq!(motion.end(false), Action::Idle);
            assert_eq!(motion.restore(None, 65.), None);
            assert_eq!(motion.restore(Some(50.), 65.), Some(50.));
            assert_eq!(motion.restore(Some(50.), 50.), None);
        }
    }

    #[test]
    fn remount_discards_an_orphaned_preview_and_keeps_a_real_release() {
        let mut drag = contact(0.5);
        drag.drag(at(133., 20.), 1., false, false);
        let fresh = Motion::new(0.625, Instant::now());
        assert_eq!(fresh.restore(Some(50.), 62.5), Some(50.));
        assert_eq!(drag.end(false), Action::Release(None));
        assert_eq!(drag.restore(Some(62.5), 62.5), None);
    }

    #[test]
    fn changing_the_track_interrupts_a_drag_and_ignores_a_retired_pan() {
        let mut motion = contact(0.5);
        motion.drag(at(133., 20.), 1., false, false);
        assert!(!motion.layout(200., 1., false, 0.));
        assert!(motion.layout(200., 1., true, 0.));
        assert_eq!(motion.end(false), Action::Idle);
        assert!(motion.advance(0.6, Instant::now(), false));

        let mut pan = contact(0.5);
        pan.drag(at(103., 9.), 1., false, false);
        assert!(!pan.layout(300., 1., false, 0.));
        assert_eq!(pan.end(false), Action::Idle);
    }

    #[test]
    fn touch_waits_before_pressing_and_release_inherits_the_press_velocity() {
        let mut motion = contact(0.5);
        let since = motion.last;
        assert!(motion.advance(0.5, since + Duration::from_millis(99), false));
        assert!(!motion.press.running());
        assert!(motion.advance(0.5, since + Duration::from_millis(100), false));
        assert!(motion.press.running());
        motion.advance(0.5, since + Duration::from_millis(140), false);
        let pressed = motion.press.frame;
        assert!(pressed.velocity > 0.);
        assert_eq!(motion.end(true), Action::Idle);
        motion.advance(0.5, since + Duration::from_millis(157), false);
        assert_eq!(motion.press.frame, pressed);
        assert!(!motion.advance(0.5, since + Duration::from_secs(2), false));
        assert_eq!(motion.pose(false).depth, 0.);
    }

    #[test]
    fn reduced_motion_clamps_an_overpull_and_stops_all_followers() {
        let mut motion = contact(0.5);
        motion.drag(at(400., 20.), 1., false, false);
        assert!(motion.pose(false).offset > 0.);
        assert!(!motion.advance(1., Instant::now(), true));
        let pose = motion.pose(false);
        assert_eq!(pose.position, 1.);
        assert_eq!(pose.offset, 0.);
        assert_eq!(pose.stretch, 0.);
        assert_eq!(pose.rate, 0.);
        assert!(!motion.advance(1., Instant::now(), false));
        assert_eq!(motion.pose(false).rate, 0.);
    }
}
