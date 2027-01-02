// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
//! MochiMotionTokens and MochiSpringState. A response is a natural period,
//! never a deadline. Interrupted motion continues from the last rendered sample.
use super::response::Spring;
use crate::design_system::{FollowSpring, tokens::*};
use std::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MotionPreset {
    Page,
    Present,
    Pop,
    Settle,
    SettlePx,
    Control,
    ControlPx,
    PressDown,
    PressRelease,
    Bounce,
}

impl MotionPreset {
    pub(crate) fn parameters(self) -> (f32, f32) {
        match self {
            Self::Page => SPRING_PAGE,
            Self::Present => SPRING_PRESENT,
            Self::Pop => SPRING_POP,
            Self::Control | Self::ControlPx => SPRING_CONTROL,
            Self::Settle | Self::SettlePx => SPRING_SETTLE,
            Self::PressDown => SPRING_PRESS_DOWN,
            Self::PressRelease => SPRING_PRESS_RELEASE,
            Self::Bounce => SPRING_BOUNCE,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct MotionSpring {
    track: Spring,
    preset: MotionPreset,
    target: f32,
}

impl MotionSpring {
    pub fn rest(value: f32) -> Self {
        Self {
            track: Spring::rest(value),
            preset: MotionPreset::Settle,
            target: value,
        }
    }

    pub fn running(&self) -> bool {
        self.track.running()
    }

    pub fn value(&self) -> f32 {
        self.track.frame.position
    }

    pub fn target(&self) -> f32 {
        self.target
    }

    pub fn velocity(&self) -> f32 {
        self.track.frame.velocity
    }

    pub fn aim(&mut self, target: f32, now: Instant, preset: MotionPreset, reduce: bool) {
        if self.target != target || self.preset != preset || reduce {
            self.fling(target, now, preset, self.velocity(), reduce);
        }
    }

    /// Velocity is expressed in units of the animated value per second.
    pub fn fling(
        &mut self,
        target: f32,
        now: Instant,
        preset: MotionPreset,
        velocity: f32,
        reduce: bool,
    ) {
        self.target = target;
        self.preset = preset;
        self.track = Spring::rest(self.value());
        self.track.frame.velocity = velocity;
        self.advance(now, reduce);
    }

    fn advance(&mut self, now: Instant, reduce: bool) {
        if reduce {
            self.track = Spring::rest(self.target);
            return;
        }
        self.track.advance_with(now, self.target, self.preset);
    }

    pub fn sample(&mut self, now: Instant, reduce: bool) -> f32 {
        if self.running() {
            self.advance(now, reduce);
        }
        self.value()
    }
}

impl Spring {
    pub(in crate::design_system) fn advance_with(
        &mut self,
        now: Instant,
        target: f32,
        preset: MotionPreset,
    ) -> FollowSpring {
        let (response, damping) = preset.parameters();
        let threshold = if matches!(preset, MotionPreset::ControlPx | MotionPreset::SettlePx) {
            0.5
        } else {
            0.0005
        };
        self.advance(now, target, response, damping, threshold)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn interrupted_pop_keeps_velocity_and_repeated_targets_do_not_restart() {
        let start = Instant::now();
        let mid = start + Duration::from_millis(62);
        let mut value = MotionSpring::rest(0.);
        value.aim(1., start, MotionPreset::Pop, false);
        value.sample(mid, false);
        let before = (value.value(), value.velocity());
        assert!(before.1 > 0.);
        value.aim(0., mid, MotionPreset::Settle, false);
        assert_eq!((value.value(), value.velocity()), before);
        for ms in 1..80 {
            let t = mid + Duration::from_millis(ms * 12);
            value.aim(0., t, MotionPreset::Settle, false);
            value.sample(t, false);
        }
        assert!(!value.running());
        assert_eq!(value.value(), 0.);
    }

    #[test]
    fn explicit_fling_can_leave_rest_and_reduced_motion_clears_momentum() {
        let start = Instant::now();
        let mut pan = MotionSpring::rest(0.);
        pan.fling(0., start, MotionPreset::ControlPx, 730., false);
        assert!(pan.sample(start + Duration::from_millis(24), false) > 1.);
        assert_eq!(pan.sample(start + Duration::from_millis(35), true), 0.);
        assert_eq!(pan.velocity(), 0.);
        assert!(!pan.running());
        assert_eq!(pan.sample(start + Duration::from_millis(40), false), 0.);
    }

    #[test]
    fn pop_keeps_overshoot_and_clock_time_agrees_at_different_refresh_rates() {
        let start = Instant::now();
        let mut value = MotionSpring::rest(0.);
        value.aim(1., start, MotionPreset::Pop, false);
        let mut skipped = value;
        for ms in (0..280).step_by(8) {
            value.sample(start + Duration::from_millis(ms), false);
        }
        let peak = start + Duration::from_millis(280);
        let p = value.sample(peak, false);
        assert!(p > 1.);
        assert_eq!(p, skipped.sample(peak, false));
    }
}
