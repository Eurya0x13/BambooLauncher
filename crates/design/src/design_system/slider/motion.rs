// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// M3Slider.kt. Adapted the gesture, spring and handle-speed calculations to GPUI frames.

use super::super::FollowSpring;
use gpui_kit::{Pixels, Point, TouchPhase};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Action {
    Idle,
    Change(f32),
    Release(Option<f32>),
    Cancel(f32),
    Scroll(TouchPhase, Pixels),
}

#[derive(Clone, Copy)]
enum Axis {
    Pending,
    Drag(f32),
    Scroll(Pixels),
}

#[derive(Clone, Copy)]
struct Contact {
    start: Point<Pixels>,
    touch: bool,
    since: Instant,
    hit: bool,
    origin: f32,
    initial: f32,
    axis: Axis,
}

#[derive(Clone, Copy)]
pub(super) struct Motion {
    pub width: f32,
    position: FollowSpring,
    press: FollowSpring,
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
            width: 1.,
            position: FollowSpring::rest(position),
            press: FollowSpring::rest(0.),
            jelly: FollowSpring::rest(0.),
            previous: position,
            speed: 0.,
            last: now,
            contact: None,
        }
    }

    pub fn start(self) -> Point<Pixels> {
        self.contact.map(|c| c.start).unwrap_or_default()
    }

    pub fn active(self, touch: bool) -> bool {
        self.contact.is_some_and(|c| c.touch == touch)
    }

    pub fn begin(
        &mut self,
        start: Point<Pixels>,
        touch: bool,
        origin: f32,
        initial: f32,
        hit_radius: f32,
    ) {
        let now = Instant::now();
        self.last = now;
        self.contact = Some(Contact {
            start,
            touch,
            since: now,
            hit: (origin - self.position.position).abs() * self.width <= hit_radius,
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
        let slop = if c.touch { 8. } else { 18. };
        let base = match c.axis {
            Axis::Scroll(y) => {
                c.axis = Axis::Scroll(at.y);
                return Action::Scroll(TouchPhase::Moved, at.y - y);
            }
            Axis::Drag(base) => base,
            Axis::Pending if dy.abs() > slop && dy.abs() > dx.abs() => {
                c.axis = Axis::Scroll(at.y);
                return Action::Scroll(TouchPhase::Started, at.y - c.start.y);
            }
            Axis::Pending if dx.abs() <= slop => return Action::Idle,
            Axis::Pending => {
                // Take up the slop once. A reversal must not introduce a second jump.
                let base = if c.hit {
                    self.position.position - slop.copysign(dx) / self.width
                } else {
                    c.origin
                };
                c.axis = Axis::Drag(base);
                base
            }
        };
        let raw = base + dx / self.width;
        let value = raw.clamp(0., 1.);
        self.position = FollowSpring::rest(if reduce {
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
            Axis::Scroll(_) => {
                let phase = if cancelled {
                    TouchPhase::Cancelled
                } else {
                    TouchPhase::Ended
                };
                Action::Scroll(phase, Pixels::ZERO)
            }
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
            c.touch
                && matches!(c.axis, Axis::Pending)
                && now.saturating_duration_since(c.since) < Duration::from_millis(100)
        });
        let held = f32::from(!waiting && matches!(axis, Some(Axis::Pending | Axis::Drag(_))));
        if !dragging {
            self.position.step(value, dt, 0.36, 0.52);
            if reduce || self.position.settled(value, 0.5) {
                self.position = FollowSpring::rest(value);
            }
        }
        let p = self.position.position;
        let speed = (p - self.previous).abs() * self.width / dt;
        self.previous = p;
        let tau = if speed >= self.speed { 0.022 } else { 0.010 };
        self.speed += (speed - self.speed) * (1. - (-dt / tau).exp());
        let over = ((p - p.clamp(0., 1.)) * self.width).abs().min(PULL);
        let stretch = over * over / (over + 0.3) * 0.7 / self.width;
        if reduce {
            self.position = FollowSpring::rest(p.clamp(0., 1.));
            self.jelly = FollowSpring::rest(0.);
            self.press = FollowSpring::rest(held);
            self.speed = 0.;
            return waiting;
        }
        self.press.step(held, dt, 0.28, 1.);
        self.jelly.step(stretch, dt, 0.32, 0.38);
        if self.press.settled(held, 1.) {
            self.press = FollowSpring::rest(held);
        }
        if self.jelly.settled(stretch, 0.5) {
            self.jelly = FollowSpring::rest(stretch);
        }
        waiting
            || self.speed > 24.
            || !self.press.settled(held, 1.)
            || !self.jelly.settled(stretch, 0.5)
            || (!dragging && !self.position.settled(value, 0.5))
    }

    pub fn pose(self, rtl: bool) -> Pose {
        let p = self.position.position;
        let p = if rtl { 1. - p } else { p };
        let anchor = p.clamp(0., 1.);
        let over = ((p - anchor) * self.width).clamp(-PULL, PULL);
        let pull = over * over.abs() / (over.abs() + 0.3);
        let rate = ((self.speed - 24.) / (240. - 24.)).clamp(0., 1.);
        Pose {
            position: anchor + (over - pull) / self.width,
            depth: self.press.position,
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
        motion.begin(at(100., 20.), true, origin, 50., 8.);
        motion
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
    fn a_vertical_pan_forwards_each_increment_and_never_changes_the_value() {
        let mut motion = contact(0.2);
        assert_eq!(
            motion.drag(at(103., 9.), 1., false, false),
            Action::Scroll(TouchPhase::Started, px(-11.))
        );
        assert_eq!(
            motion.drag(at(180., 7.), 1., false, false),
            Action::Scroll(TouchPhase::Moved, px(-2.))
        );
        assert_eq!(
            motion.end(true),
            Action::Scroll(TouchPhase::Cancelled, px(0.))
        );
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
    }
}
