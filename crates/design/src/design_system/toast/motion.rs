// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
//! MochiToastHost and dragTopBanner in MochiNotification.kt, in logical pixels.
use std::time::Instant;

use crate::design_system::{
    cubic_bezier,
    motion::response::Spring,
    tokens::{MOTION_TOAST_EXIT, logical::*},
};

pub(super) struct Motion {
    presence: Spring,
    press: Spring,
    drag: Spring,
    settled: bool,
    closing: Option<(Instant, f32)>,
    contact: Option<Contact>,
    away: f32,
}

impl Default for Motion {
    fn default() -> Self {
        Self {
            presence: Spring::rest(0.),
            press: Spring::rest(1.),
            drag: Spring::rest(0.),
            settled: false,
            closing: None,
            contact: None,
            away: 0.,
        }
    }
}

struct Contact {
    start: f32,
    offset: f32,
    last: (Instant, f32),
    sample: (Instant, f32),
    moved: bool,
}

pub(super) struct Frame {
    pub x: f32,
    pub y: f32,
    pub top: f32,
    pub opacity: f32,
    pub running: bool,
    pub ready: bool,
}

impl Motion {
    pub fn held(&self) -> bool {
        self.contact.is_some()
    }

    pub fn closing(&self) -> bool {
        self.closing.is_some()
    }

    pub fn replace(&mut self) {
        self.settled = false;
        self.closing = None;
        self.contact = None;
        self.away = 0.;
    }

    pub fn exit(&mut self, now: Instant) {
        self.contact = None;
        self.closing = Some((now, self.presence.frame.position));
    }

    pub fn press(&mut self, y: f32, now: Instant) {
        let offset = self.drag.frame.position;
        self.drag = Spring::rest(offset);
        self.contact = Some(Contact {
            start: y,
            offset,
            last: (now, y),
            sample: (now, y),
            moved: false,
        });
    }

    pub fn track(&mut self, y: f32, now: Instant, dragging: bool, height: f32, reduce: bool) {
        let Some(p) = &mut self.contact else { return };
        let dy = y - p.start;
        p.moved |= dragging;
        if now.duration_since(p.sample.0).as_millis() >= 90 {
            p.sample = p.last;
        }
        p.last = (now, y);

        let limit = (METRIC_TOAST_PULL_LIMIT - p.offset).max(0.);
        let stretch = if dy < 0. {
            dy
        } else if reduce || limit <= 0. {
            0.
        } else {
            let length = height.max(1.) * 3.;
            let pull = (1. - 1. / (dy * 0.55 / length + 1.)) * length;
            pull / (1. + pull / limit)
        };
        self.drag = Spring::rest(p.offset + stretch);
    }

    pub fn release(&mut self, cancelled: bool, height: f32) -> bool {
        let Some(p) = self.contact.take() else {
            return false;
        };
        if cancelled {
            return false;
        }
        if !p.moved {
            return true;
        }
        let dt = p.last.0.duration_since(p.sample.0).as_secs_f32();
        let velocity = if (0.001..=0.12).contains(&dt) {
            (p.last.1 - p.sample.1) / dt
        } else {
            0.
        };
        let dismiss = p.last.1 - p.start < -SPACE_S6 || velocity < -600.;
        if dismiss {
            self.away = self.drag.frame.position - height * 1.5;
            self.drag.frame.velocity = velocity.min(0.);
        } else {
            self.drag.frame.velocity = velocity;
        }
        dismiss
    }

    pub fn frame(&mut self, now: Instant, height: f32, reduce: bool) -> Frame {
        let held = self.held();
        if reduce {
            self.presence = Spring::rest(if self.closing() { 0. } else { 1. });
            self.press = Spring::rest(1.);
            if !held {
                self.drag = Spring::rest(0.);
            }
        } else {
            if let Some((start, from)) = self.closing {
                let t = now.duration_since(start).as_secs_f32() / MOTION_TOAST_EXIT.as_secs_f32();
                let eased = cubic_bezier(t.min(1.), [0.4, 0., 0.6, 1.]);
                self.presence = Spring::rest(from * (1. - eased));
            } else {
                self.presence.advance(now, 1., 0.57, 0.64, 0.001);
            }
            let (target, response) = if held { (1.04, 0.22) } else { (1., 0.38) };
            self.press.advance(now, target, response, 0.62, 0.001);
            if !held {
                let (response, damping) = if self.away != 0. {
                    (0.28, 1.)
                } else {
                    (0.34, 0.86)
                };
                self.drag.advance(now, self.away, response, damping, 0.5);
            }
        }

        let p = self.presence.frame.position;
        let alpha = (p / 0.3).clamp(0., 1.);
        let entering = self.presence.running();
        let leaving = !reduce
            && self
                .closing
                .is_some_and(|(start, _)| now.duration_since(start) < MOTION_TOAST_EXIT);
        // MochiToastHost starts a new message's clock after both entry springs.
        // Once started, a hold only pauses that clock until release. A subsequent
        // bounce on the same message must not grant another settling interval.
        if !self.closing() && !held && !entering && !self.drag.running() {
            self.settled = true;
        }
        let zoom = self.press.frame.position;
        let shift = if reduce {
            0.
        } else {
            -(SPACE_S2 + 1.41 * height) * (1. - p)
        };
        Frame {
            x: ((0.42 + 0.58 * p) * zoom).max(0.2),
            y: ((1.82 - 0.82 * p) * zoom).max(0.2),
            top: SPACE_S2 + self.drag.frame.position + shift,
            opacity: alpha * alpha * (3. - 2. * alpha),
            running: entering || leaving || self.press.running() || self.drag.running(),
            ready: if self.closing() {
                !leaving
            } else {
                self.settled
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn toast_uses_the_top_banner_spring_and_symmetric_exit() {
        let now = Instant::now();
        let mut motion = Motion::default();
        let start = motion.frame(now, 48., false);
        assert_eq!((start.x, start.y, start.opacity), (0.42, 1.82, 0.));
        let now = now + Duration::from_secs(2);
        assert!(motion.frame(now, 48., false).ready);
        motion.exit(now);
        let half = motion.frame(now + MOTION_TOAST_EXIT / 2, 48., false);
        assert!((half.x - 0.71).abs() < 0.001);
        let end = motion.frame(now + MOTION_TOAST_EXIT, 48., false);
        assert!(end.ready && end.opacity < 0.001);
        assert_eq!(motion.frame(now, 48., true).opacity, 0.);
    }

    #[test]
    fn a_tiny_preview_reverses_immediately_and_cancellation_never_dismisses() {
        let now = Instant::now();
        let mut motion = Motion::default();
        motion.press(20., now);
        motion.track(22., now, false, 48., false);
        assert!(motion.drag.frame.position > 0.);
        motion.track(18., now, false, 48., false);
        assert_eq!(motion.drag.frame.position, -2.);
        assert!(!motion.contact.as_ref().unwrap().moved);
        assert!(!motion.release(true, 48.));
    }

    #[test]
    fn drag_direction_tap_cancel_and_flick_are_distinct() {
        for (y, ms, cancel, close) in [
            (1., 50, false, true),
            (32., 80, false, false),
            (-16., 90, false, false),
            (-16., 18, false, true),
            (-26., 150, false, true),
            (-26., 40, true, false),
        ] {
            let now = Instant::now();
            let mut motion = Motion::default();
            motion.press(0., now);
            motion.track(y, now + Duration::from_millis(ms), y.abs() > 8., 48., false);
            assert!(motion.drag.frame.position <= METRIC_TOAST_PULL_LIMIT);
            assert_eq!(motion.release(cancel, 48.), close);
        }
    }

    #[test]
    fn next_message_waits_for_inherited_drag_but_a_paused_clock_resumes_on_release() {
        let start = Instant::now();
        let mut motion = Motion::default();
        motion.frame(start, 48., false);
        let now = start + Duration::from_secs(2);
        assert!(motion.frame(now, 48., false).ready);

        motion.press(40., now);
        let up = now + Duration::from_millis(60);
        motion.track(8., up, false, 48., false);
        assert!(motion.release(false, 48.));
        motion.replace();
        let inherited = motion.frame(up, 48., false);
        assert!(inherited.running && !inherited.ready);
        assert!(inherited.top < 0.);
        assert!(
            !motion
                .frame(up + Duration::from_millis(100), 48., false)
                .ready
        );
        let rest = up + Duration::from_secs(1);
        let still = motion.frame(rest, 48., false);
        assert!(still.ready && !still.running);

        motion.press(20., rest);
        let release = rest + Duration::from_millis(100);
        motion.track(50., release, true, 48., false);
        assert!(!motion.release(false, 48.));
        let resumed = motion.frame(release, 48., false);
        assert!(resumed.ready && resumed.running);
    }

    #[test]
    fn replacing_a_cancelled_drag_can_snap_or_exit_without_waiting_for_rebound() {
        for reduce in [false, true] {
            let now = Instant::now();
            let mut motion = Motion::default();
            motion.frame(now, 48., true);
            motion.press(40., now);
            motion.track(8., now, false, 48., false);
            assert!(!motion.release(true, 48.));
            motion.replace();
            let frame = motion.frame(now, 48., reduce);
            assert_eq!((frame.ready, frame.running), (reduce, !reduce));
            motion.exit(now);
            let end = motion.frame(now + MOTION_TOAST_EXIT, 48., reduce);
            assert!(end.ready && end.opacity == 0.);
        }
    }
}
