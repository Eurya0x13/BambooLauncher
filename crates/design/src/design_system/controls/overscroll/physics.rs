// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// MochiOverscroll.kt and OffsetOverscrollEffect.kt (Nevodev/Cresto, Kyant & Nevoit).
// Distances are logical pixels in GPUI's scroll coordinates, positive at the top.
#[path = "stretch.rs"]
mod stretch;

use std::time::{Duration, Instant};
use stretch::Stretch;

pub(super) const RESIDUE: f32 = 0.01;
const RUBBER: f32 = 0.65;
const STIFFNESS: f32 = 150.;
const WHEEL_IDLE: Duration = Duration::from_millis(120);

fn visible(raw: f32, height: f32) -> f32 {
    if height <= 0. || !height.is_finite() {
        return 0.;
    }
    -raw.signum() * height * (-raw.abs() * RUBBER / height).exp_m1()
}

fn inverse(offset: f32, height: f32) -> f32 {
    let ratio = (offset.abs() / height).min(0.999);
    -offset.signum() * height / RUBBER * (-ratio).ln_1p()
}

// Mochi's WheelSmoothingAccumulator.kt, in logical pixels. Only the first
// notch takes an immediate step. Further notches add to the moving remainder.
const TAU: f32 = 0.034;

struct Wheel {
    remaining: f32,
    expected: Option<f32>,
    threshold: f32,
    last: Instant,
    idle: Instant,
}

impl Wheel {
    fn consume(&mut self, dt: f32) -> f32 {
        let step = self.remaining * (-(-dt / TAU).exp_m1()).clamp(0.05, 1.);
        if self.remaining.abs() <= self.threshold
            || (self.remaining - step).abs() <= self.threshold * 0.5
        {
            return std::mem::take(&mut self.remaining);
        }
        self.remaining -= step;
        step
    }
}

struct Return {
    start: Instant,
    raw: f32,
    velocity: f32,
}

#[derive(Default)]
pub(super) struct Motion {
    stretch: Option<Stretch>,
    raw: f32,
    wheel: Option<Wheel>,
    spring: Option<Return>,
    last: Option<Instant>,
    speed: f32,
    wheel_end: Option<Instant>,
}

impl Motion {
    pub(super) fn android_touch(&mut self, height: f32, max_speed: f32, density: f32) {
        self.stretch = Some(Stretch::new(height, max_speed, density));
        self.raw = self.raw.clamp(-height.max(1.), height.max(1.));
    }

    /// Convert only the part of the elapsed interval spent beyond the edge
    /// into spring travel. The rest was consumed by ordinary scrolling.
    pub(super) fn impact(&mut self, now: Instant, elapsed: Duration, step: f32, excess: f32) {
        if !step.is_finite() || !excess.is_finite() || step * excess <= 0. {
            return;
        }
        let dt = elapsed.as_secs_f32().clamp(1. / 240., 0.05);
        let speed = step / dt;
        if let Some(stretch) = self.stretch {
            let fraction = (excess / step).clamp(0., 1.);
            let edge_time = now
                .checked_sub(Duration::from_secs_f32(dt * fraction))
                .unwrap_or(now);
            self.launch(edge_time, stretch.absorb(speed));
        } else {
            self.launch(now, speed.clamp(-8000., 8000.));
        }
    }

    pub(super) fn catching(&self) -> bool {
        self.displaced() || (self.stretch.is_some() && self.spring.is_some())
    }

    pub(super) fn active(&self) -> bool {
        self.wheel.is_some() || self.spring.is_some() || self.wheel_end.is_some()
    }

    pub(super) fn displaced(&self) -> bool {
        self.raw != 0.
    }

    pub(super) fn hold(&mut self, now: Instant) {
        self.sample(now);
        self.wheel = None;
        self.spring = None;
        self.wheel_end = None;
        self.last = Some(now);
        self.speed = 0.;
    }

    pub(super) fn release(&mut self, now: Instant, cancelled: bool) {
        let speed = if !self.displaced()
            || cancelled
            || self
                .last
                .is_none_or(|t| now.duration_since(t).as_secs_f32() > 0.08)
        {
            0.
        } else {
            self.speed
        };
        self.launch(now, speed);
    }

    pub(super) fn launch(&mut self, now: Instant, velocity: f32) {
        self.wheel_end = None;
        self.last = None;
        self.spring = (self.displaced() || velocity != 0.).then_some(Return {
            start: now,
            raw: self.raw,
            velocity,
        });
    }

    pub(super) fn interrupt_wheel(&mut self) {
        self.wheel = None;
    }

    pub(super) fn notch(&mut self, dy: f32, line: f32, now: Instant, refresh: Duration) -> f32 {
        if let Some(wheel) = &mut self.wheel
            && wheel.remaining * dy > 0.
        {
            wheel.remaining += dy;
            wheel.idle = now + WHEEL_IDLE;
            return 0.;
        }
        self.hold(now);
        let mut wheel = Wheel {
            remaining: dy,
            expected: None,
            threshold: line * 0.006,
            last: now,
            idle: now + WHEEL_IDLE,
        };
        let dt = refresh.as_millis().clamp(14, 16) as f32 * 0.001;
        let first = wheel.consume(dt);
        self.wheel = (wheel.remaining != 0.).then_some(wheel);
        first
    }

    pub(super) fn advancing(&self) -> bool {
        self.wheel.is_some()
    }

    pub(super) fn advance_wheel(
        &mut self,
        offset: f32,
        limit: f32,
        height: f32,
        now: Instant,
    ) -> f32 {
        let Some(mut wheel) = self.wheel.take() else {
            return offset;
        };
        // A scrollbar drag, focused field or deferred scroll_to_item wins over
        // any remaining travel from the previous view of the content.
        if wheel.expected.is_some_and(|y| (y - offset).abs() > RESIDUE) {
            *self = Self::default();
            return offset;
        }
        let dt = now.saturating_duration_since(wheel.last).as_secs_f32();
        wheel.last = now;
        let step = wheel.consume(dt.clamp(0.002, 0.048));
        let next = self.pan(offset, limit, height, step, now, true);
        if self.displaced() && now >= wheel.idle && self.raw * step > 0. {
            // Hand the outward velocity to the spring without another idle wait.
            self.launch(now, wheel.remaining / TAU);
        } else if wheel.remaining != 0. {
            wheel.expected = Some(next);
            self.wheel = Some(wheel);
        } else if self.displaced() {
            self.wheel_end = Some(wheel.idle);
        }
        next
    }

    /// Consume reverse travel before any descendant can move. A fresh
    /// reversal must not reuse the prior outward release velocity.
    pub(super) fn unwind(&mut self, height: f32, mut dy: f32) -> f32 {
        if self.raw * dy < 0. {
            if self.speed * dy < 0. {
                self.speed = 0.;
            }
            // EdgeEffect consumes pull distance, not the much smaller
            // damped displacement painted at the edge.
            let remaining = if self.stretch.is_some() {
                self.raw + dy
            } else {
                visible(self.raw, height) + dy
            };
            if self.raw * remaining > 0. {
                self.raw = if self.stretch.is_some() {
                    remaining
                } else {
                    inverse(remaining, height)
                };
                dy = 0.;
            } else {
                self.raw = 0.;
                dy = remaining;
            }
        }
        dy
    }

    /// Consume the visible stretch before handing the remainder back to normal scrolling.
    pub(super) fn pan(
        &mut self,
        offset: f32,
        limit: f32,
        height: f32,
        dy: f32,
        now: Instant,
        wheel: bool,
    ) -> f32 {
        let mut dy = dy;
        if !dy.is_finite() || !height.is_finite() || height <= 0. || dy == 0. {
            return offset;
        }
        if self.spring.is_some() || self.wheel_end.is_some_and(|end| now >= end) {
            self.hold(now);
        }
        if let Some(last) = self.last {
            let dt = now.saturating_duration_since(last).as_secs_f32();
            if dt >= 0.001 {
                let limit = self.stretch.map_or(8000., |s| s.max_speed);
                self.speed = (dy / dt).clamp(-limit, limit);
            }
        }
        self.last = Some(now);
        dy = self.unwind(height, dy);
        let target = offset + dy;
        let next = target.clamp(-limit, 0.);
        let excess = target - next;
        if excess.is_finite() && excess.abs() >= RESIDUE {
            self.raw += excess;
            if self.stretch.is_some() {
                self.raw = self.raw.clamp(-height, height);
            }
        }
        self.wheel_end = (wheel && self.displaced()).then_some(now + WHEEL_IDLE);
        if let Some(wheel) = &mut self.wheel {
            wheel.expected = Some(next);
        }
        next
    }

    fn sample(&mut self, now: Instant) {
        if let Some(end) = self.wheel_end
            && now >= end
        {
            self.launch(end, 0.);
        }
        let Some(returning) = &mut self.spring else {
            return;
        };
        if let Some(stretch) = self.stretch {
            if let Some(raw) = stretch.sample(returning, now) {
                self.raw = raw;
            } else {
                self.raw = 0.;
                self.spring = None;
            }
            return;
        }
        // Analytic critically damped spring. Sample in raw space, then apply resistance.
        let t = now.saturating_duration_since(returning.start).as_secs_f32();
        let omega = STIFFNESS.sqrt();
        let b = returning.velocity + omega * returning.raw;
        let decay = (-omega * t).exp();
        self.raw = (returning.raw + b * t) * decay;
        let speed = b * decay - omega * self.raw;
        if self.raw * returning.raw < 0. || (self.raw.abs() < 0.5 && speed.abs() < 5.) {
            self.spring = None;
            self.raw = 0.;
        }
    }

    pub(super) fn frame(&mut self, now: Instant, height: f32, reduced: bool) -> f32 {
        if reduced || !height.is_finite() || height <= 0. {
            *self = Self::default();
            return 0.;
        }
        if let Some(stretch) = &mut self.stretch {
            stretch.height = height;
            self.raw = self.raw.clamp(-height, height);
        }
        self.sample(now);
        let y = self
            .stretch
            .map_or_else(|| visible(self.raw, height), |s| s.visible(self.raw));
        if y.abs() < 0.05 { 0. } else { y }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(actual: f32, expected: f32) {
        assert!((actual - expected).abs() < 0.001, "{actual} != {expected}");
    }

    #[test]
    fn resistance_matches_the_viewport_and_is_symmetric() {
        near(visible(400., 400.), 191.18169);
        near(visible(-400., 400.), -191.18169);
        near(visible(800., 800.), 2. * visible(400., 400.));
        near(visible(0.01, 400.), 0.0065);
        assert!(visible(1200., 400.) < 400.);
        assert!(visible(200., 400.) < 2. * visible(100., 400.));
    }

    #[test]
    fn only_overflow_pulls_and_reversing_returns_visible_pixels_first() {
        let mut m = Motion::default();
        let now = Instant::now();
        near(m.pan(-30., 100., 400., 80., now, false), 0.);
        let shown = m.frame(now, 400., false);
        near(shown, visible(50., 400.));
        near(m.pan(0., 100., 400., -10., now, false), 0.);
        near(m.frame(now, 400., false), shown - 10.);
        near(m.pan(0., 100., 400., -shown, now, false), -10.);
        assert!(!m.displaced());
        near(m.pan(-10., 100., 400., -120., now, false), -100.);
        near(m.frame(now, 400., false), visible(-30., 400.));
    }

    #[test]
    fn ordinary_scroll_and_roundoff_never_bounce() {
        let mut m = Motion::default();
        let now = Instant::now();
        m.hold(now);
        let next = now + Duration::from_millis(16);
        near(m.pan(-60., 200., 400., 30., next, false), -30.);
        m.release(next, false);
        assert!(!m.active());
        near(m.pan(-30., 200., 400., 30.005, next, false), 0.);
        assert!(!m.displaced());
        near(m.pan(-30., 200., 400., f32::NAN, next, false), -30.);
    }

    #[test]
    fn cancelling_returns_monotonically_and_repress_catches_the_current_frame() {
        let mut m = Motion::default();
        let now = Instant::now();
        m.pan(0., 0., 400., 160., now, false);
        m.release(now, true);
        let t = now + Duration::from_millis(90);
        let shown = m.frame(t, 400., false);
        let w = STIFFNESS.sqrt() * 0.09;
        near(shown, visible(160. * (1. + w) * (-w).exp(), 400.));
        m.hold(t);
        assert!(!m.active());
        let later = t + Duration::from_secs(1);
        near(m.frame(later, 400., false), shown);
        m.pan(0., 0., 400., -14., later, false);
        near(m.frame(later, 400., false), shown - 14.);
        m.release(later, true);
        let mut last = shown;
        for i in 1..=80 {
            let y = m.frame(later + Duration::from_millis(i * 16), 400., false);
            assert!(y >= 0. && y <= last);
            last = y;
        }
        assert!(!m.active());
        assert!(!m.displaced());
    }

    #[test]
    fn release_carries_speed_and_reduced_motion_resets_it() {
        let mut m = Motion::default();
        let t = Instant::now();
        m.hold(t);
        let now = t + Duration::from_millis(20);
        m.pan(0., 0., 400., 40., now, false);
        m.release(now, false);
        let later = now + Duration::from_millis(16);
        assert!(m.frame(later, 400., false) > visible(40., 400.));
        near(m.frame(later, 400., true), 0.);
        assert!(!m.active());
        near(m.frame(later, 400., false), 0.);
    }

    #[test]
    fn wheel_notches_preserve_native_steps_and_stretch_only_the_remainder() {
        let now = Instant::now();
        for step in [20., 27.5, 60.] {
            let mut m = Motion::default();
            near(m.pan(-100., 200., 400., step, now, true), -100. + step);
            assert!(!m.active());

            near(m.pan(-8., 200., 400., step, now, true), 0.);
            let top = visible(step - 8., 400.);
            near(m.frame(now, 400., false), top);
            near(m.pan(0., 200., 400., -step, now, true), top - step);
            assert!(!m.active());

            near(m.pan(-192., 200., 400., -step, now, true), -200.);
            near(m.frame(now, 400., false), -top);
        }
    }

    #[test]
    fn wheel_burst_restarts_idle_and_interrupts_the_return_at_its_current_position() {
        let mut m = Motion::default();
        let now = Instant::now();
        m.pan(0., 100., 400., 40., now, true);
        let next = now + WHEEL_IDLE / 2;
        m.pan(0., 100., 400., 40., next, true);
        let end = next + WHEEL_IDLE;
        near(m.frame(end, 400., false), visible(80., 400.));

        // No frame is required between the idle deadline and the next notch.
        let later = end + Duration::from_millis(100);
        let w = STIFFNESS.sqrt() * 0.1;
        let raw = 80. * (1. + w) * (-w).exp();
        m.pan(0., 100., 400., 20., later, true);
        near(m.frame(later, 400., false), visible(raw + 20., 400.));
        near(m.frame(later + Duration::from_secs(1), 400., false), 0.);
        assert!(!m.active());
    }

    #[test]
    fn notches_accumulate_without_a_second_kick_and_reverse_immediately() {
        let mut m = Motion::default();
        let now = Instant::now();
        let frame = Duration::from_millis(8);
        let first = m.notch(-60., 20., now, frame);
        near(first, -60. * (1. - (-14_f32 / 34.).exp()));
        near(m.notch(-60., 20., now, frame), 0.);
        let y = m.advance_wheel(first, 500., 400., now + frame);
        near(y, -120. + (120. + first) * (-8_f32 / 34.).exp());
        near(m.notch(60., 20., now + frame, frame), -first);
    }

    #[test]
    fn programmatic_reposition_interrupts_pending_wheel_travel() {
        let mut m = Motion::default();
        let now = Instant::now();
        let frame = Duration::from_millis(16);
        let first = m.notch(-60., 20., now, frame);
        assert!(m.pan(-50., 200., 400., first, now, true) < -50.);
        near(m.advance_wheel(0., 200., 400., now + frame), 0.);
        assert!(!m.active());
    }

    #[test]
    fn line_wheel_conserves_travel_and_hands_only_overflow_to_the_spring() {
        let now = Instant::now();
        let frame = Duration::from_millis(16);
        for limit in [100., 300.] {
            let mut m = Motion::default();
            let first = m.notch(-60., 20., now, frame);
            let mut y = m.pan(0., limit, 400., first, now, true);
            near(m.notch(-60., 20., now, frame), 0.);
            for i in 1..=20 {
                let t = now + frame * i;
                let next = m.advance_wheel(y, limit, 400., t);
                assert!(next <= y && next >= -limit);
                y = next;
                let shown = m.frame(t, 400., false);
                if y > -limit {
                    near(shown, 0.);
                }
                if i == 8 && limit == 100. {
                    assert!(shown < 0. && m.spring.is_some());
                }
            }
            near(y, -limit.min(120.));
            near(m.frame(now + Duration::from_secs(2), 400., false), 0.);
            assert!(!m.active());
        }
    }

    #[test]
    fn continuous_wheel_waits_for_idle_and_fling_can_bounce_from_zero() {
        let mut m = Motion::default();
        let now = Instant::now();
        m.pan(0., 0., 400., 40., now, true);
        let end = now + WHEEL_IDLE;
        near(m.frame(end, 400., false), visible(40., 400.));
        assert!(m.frame(end + Duration::from_millis(60), 400., false) < visible(40., 400.));
        let t = end + Duration::from_secs(1);
        near(m.frame(t, 400., false), 0.);
        m.launch(t, -800.);
        assert!(m.frame(t + Duration::from_millis(60), 400., false) < 0.);
        near(m.frame(t + Duration::from_secs(1), 400., false), 0.);
    }
}

#[cfg(test)]
mod android_tests {
    use super::*;

    fn motion() -> Motion {
        let mut m = Motion::default();
        m.android_touch(400., 6000., 3.);
        m
    }

    #[test]
    fn stretch_is_symmetric_bounded_and_releases_pull_before_displacing_the_list() {
        for sign in [-1., 1.] {
            let mut m = motion();
            let now = Instant::now();
            let edge = if sign > 0. { 0. } else { -800. };
            let mut last = 0.;
            let mut gain = f32::MAX;
            for _ in 0..10 {
                assert_eq!(m.pan(edge, 800., 400., sign * 40., now, false), edge);
                let distance = m.frame(now, 400., false) * sign;
                assert!(distance > last && distance - last < gain);
                gain = distance - last;
                last = distance;
            }
            assert!(last < 400. * 0.032);
            m.pan(edge, 800., 400., sign * 300., now, false);
            assert_eq!(m.frame(now, 400., false) * sign, last);
            assert!(!m.active());
            assert_eq!(m.pan(edge, 800., 400., -sign * 300., now, false), edge);
            let offset = m.pan(edge, 800., 400., -sign * 140., now, false);
            assert_eq!(offset, edge - sign * 40.);
            assert!(!m.displaced());
        }
    }

    #[test]
    fn collision_absorbs_only_the_elapsed_fraction_outside_the_range() {
        let t = Instant::now();
        let dt = Duration::from_millis(16);
        let mut full = motion();
        let mut late = motion();
        full.impact(t, dt, -12., -12.);
        late.impact(t, dt, -12., -3.);
        let actual = late.frame(t, 400., false);
        let expected = full.frame(t - Duration::from_millis(12), 400., false);
        assert!((actual - expected).abs() < 0.001 && actual < 0.);
        let mut none = motion();
        for (step, excess) in [(0., 0.), (30., 0.), (30., -1.), (f32::NAN, 1.)] {
            none.impact(t, dt, step, excess);
            assert!(!none.active());
        }
    }

    #[test]
    fn impact_velocity_is_capped_and_the_next_finger_catches_without_teleporting() {
        let t = Instant::now();
        let dt = Duration::from_millis(10);
        let mut m = motion();
        let mut capped = motion();
        m.impact(t, dt, 180., 180.);
        capped.impact(t, dt, 60., 60.);
        assert!(m.catching());
        let before = m.frame(t, 400., false);
        assert_eq!(before, capped.frame(t, 400., false));
        m.hold(t);
        assert!(!m.active());
        assert_eq!(m.frame(t + dt, 400., false), before);
        m.release(t + dt, true);
        let mut last = before;
        for i in 1..=50 {
            let y = m.frame(t + dt * (i + 1), 400., false);
            assert!(y >= 0. && y <= last);
            last = y;
        }
        assert!(!m.active() && !m.catching());
    }

    #[test]
    fn dropped_frames_keep_the_same_curve_and_reduce_motion_clears_it() {
        let t = Instant::now();
        let mut a = motion();
        let mut b = motion();
        for m in [&mut a, &mut b] {
            m.impact(t, Duration::from_millis(8), 48., 48.);
        }
        let end = t + Duration::from_millis(96);
        for i in 1..12 {
            a.frame(t + Duration::from_millis(i * 8), 400., false);
        }
        let dense = a.frame(end, 400., false);
        let sparse = b.frame(end, 400., false);
        assert!((dense - sparse).abs() < 0.001);
        assert_eq!(a.frame(end, 400., true), 0.);
        assert_eq!(b.frame(t + Duration::from_secs(5), 400., false), 0.);
        assert!(!a.active() && !b.active());
    }
}
