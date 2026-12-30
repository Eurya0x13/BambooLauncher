// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// MochiSpringState with the closed-form response of Compose's FloatSpringSpec.
use crate::design_system::FollowSpring;
use std::{f32::consts::TAU, time::Instant};

#[derive(Clone, Copy, Debug)]
pub struct Spring {
    pub frame: FollowSpring,
    from: FollowSpring,
    target: f32,
    started: Option<Instant>,
}

impl Spring {
    pub fn rest(x: f32) -> Self {
        Self {
            frame: FollowSpring::rest(x),
            from: FollowSpring::rest(x),
            target: x,
            started: None,
        }
    }

    pub fn running(&self) -> bool {
        self.started.is_some()
    }

    pub fn advance(
        &mut self,
        now: Instant,
        target: f32,
        response: f32,
        damping: f32,
        threshold: f32,
    ) -> FollowSpring {
        // An interrupted animation inherits the last painted velocity. A fling
        // can also start at its own destination with a nonzero velocity.
        if self.target != target || !self.running() {
            if self.frame == FollowSpring::rest(target) {
                *self = Self::rest(target);
                return self.frame;
            }
            self.from = self.frame;
            self.target = target;
            self.started = Some(now);
        }

        let elapsed = now.saturating_duration_since(self.started.unwrap());
        let t = elapsed.as_millis() as f32 * 0.001;
        let omega = TAU / response;
        let decay = damping * omega;
        let a = self.from.position - target;
        let b = self.from.velocity + decay * a;
        let envelope = (-decay * t).exp();

        // Compose rounds the estimated duration down to whole milliseconds.
        let (offset, velocity, finished) = if damping == 1. {
            let x = (a + b * t) * envelope;
            let v = b * envelope - decay * x;
            let tail = (a + b * (t + 0.001)).abs() * envelope;
            let done = tail < threshold * (decay * 0.001).exp() && v.abs() <= threshold * omega;
            (x, v, done)
        } else {
            let frequency = omega * (1. - damping * damping).sqrt();
            let (sin, cos) = (frequency * t).sin_cos();
            let x = (a * cos + b / frequency * sin) * envelope;
            let v = (b * cos - a * frequency * sin) * envelope - decay * x;
            let amplitude = a.hypot(b / frequency);
            (
                x,
                v,
                amplitude * envelope < threshold * (decay * 0.001).exp(),
            )
        };

        if finished {
            *self = Self::rest(target);
        } else if !elapsed.is_zero() {
            self.frame = FollowSpring {
                position: target + offset,
                velocity,
            };
        }
        self.frame
    }
}
