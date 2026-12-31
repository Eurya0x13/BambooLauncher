// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// MochiElastic.kt, MochiFollowSpring. GPUI supplies elapsed frame time in seconds.

use std::f32::consts::TAU;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FollowSpring {
    pub position: f32,
    pub velocity: f32,
}

impl FollowSpring {
    pub fn rest(x: f32) -> Self {
        Self {
            position: x,
            velocity: 0.,
        }
    }

    /// MenuList's contact-follow response for a live finger or mouse.
    /// Release and scale use the respective component's own springs.
    pub fn follow_pointer(&mut self, target: f32, dt: f32) -> f32 {
        self.step(target, dt, 0.16, 0.8)
    }

    pub fn step(&mut self, target: f32, dt: f32, response: f32, damping: f32) -> f32 {
        let dt = dt.clamp(0., 1. / 20.);
        let omega = TAU / response;
        let steps = ((dt * 240.) as usize).max(1);
        let h = dt / steps as f32;
        for _ in 0..steps {
            let acceleration =
                (target - self.position) * omega * omega - self.velocity * 2. * damping * omega;
            self.velocity += h * acceleration;
            self.position += h * self.velocity;
        }
        self.position
    }

    pub(crate) fn settled(self, target: f32, unit: f32) -> bool {
        (self.position - target).abs() < 0.001 * unit && self.velocity.abs() < 0.01 * unit
    }
}
