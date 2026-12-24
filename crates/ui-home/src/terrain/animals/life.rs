//! Local, allocation-free animation signals. Positions and velocities use seconds.

use super::{across, ease_walk};

pub(super) const SACCADE: (f32, f32) = (24., 0.86);
pub(super) const TAIL_LAG: (f32, f32) = (12., 0.72);
pub(super) const SQUASH: (f32, f32) = (28., 0.65);

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Spring1D {
    pub pos: f32,
    pub vel: f32,
}

impl Spring1D {
    // Exact solution for a constant target. No dependence on the number of substeps.
    pub fn step(&mut self, target: f32, omega: f32, zeta: f32, dt: f32) -> f32 {
        if dt <= 0. {
            return self.pos;
        }

        let delta = self.pos - target;
        let damping = omega * zeta;
        let decay = (-damping * dt).exp();
        let (a, b) = if zeta < 1. {
            let freq = omega * (1. - zeta * zeta).sqrt();
            let (s, c) = (freq * dt).sin_cos();
            (decay * c, decay * s / freq)
        } else if zeta > 1. {
            let freq = omega * (zeta * zeta - 1.).sqrt();
            let slow = ((freq - damping) * dt).exp();
            let fast = (-(freq + damping) * dt).exp();
            ((slow + fast) * 0.5, (slow - fast) * 0.5 / freq)
        } else {
            (decay, decay * dt)
        };

        self.pos = target + delta * a + (self.vel + damping * delta) * b;
        self.vel = self.vel * a - (omega * omega * delta + damping * self.vel) * b;
        self.pos
    }

    pub fn follow(&mut self, target: f32, (omega, zeta): (f32, f32), dt: f32) -> f32 {
        self.step(target, omega, zeta, dt)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct SaccadeGaze {
    hold: f32,
    target_yaw: f32,
    target_pitch: f32,
    pub ear_perk: f32,
    rng: u32,
    pub yaw: Spring1D,
    pub pitch: Spring1D,
}

impl SaccadeGaze {
    // Paired dwell lengths add up to 6.2 s. Seek directly into any pair on
    // world load, even if the scene clock has been running for hours.
    pub fn at(seed: u32, clock: f32) -> Self {
        let pair = (clock / 6.2).floor() as u32;
        let phase = clock.rem_euclid(6.2);
        let mut gaze = Self {
            rng: seed.wrapping_add(pair).wrapping_mul(2),
            ..Self::default()
        };

        gaze.choose(None);
        gaze.hold -= phase;
        if gaze.hold <= 0. {
            gaze.choose(None);
        }

        gaze.yaw.pos = gaze.target_yaw;
        gaze.pitch.pos = gaze.target_pitch;
        gaze
    }

    fn choose(&mut self, companion: Option<f32>) {
        let mut bits = (self.rng >> 1).wrapping_mul(0x9e37_79b9);
        bits ^= bits >> 16;
        bits = bits.wrapping_mul(0x85eb_ca6b);
        bits ^= bits >> 13;
        let length = 1.8 + 2.6 * (bits & 65535) as f32 / 65535.;
        let side = if bits & 0x10000 == 0 { 1. } else { -1. };
        let slot = (bits >> 31) * 2 + (self.rng & 1);
        let (yaw, pitch, ear) = match slot {
            0 => (side * 0.07, 0.03, 0.12),
            1 => (
                companion.unwrap_or(side * 0.45).clamp(-0.64, 0.64),
                0.08,
                0.42,
            ),
            2 => (side * 0.12, -0.33, 0.04),
            _ => (side * 0.31, 0.19, 0.94),
        };
        self.target_yaw = yaw;
        self.target_pitch = pitch;
        self.ear_perk = ear;
        self.hold += if self.rng & 1 == 0 {
            length
        } else {
            6.2 - length
        };
        self.rng = self.rng.wrapping_add(1);
    }

    pub fn update(
        &mut self,
        dt: f32,
        camera: [f32; 2],
        weight: f32,
        alert: f32,
        companion: Option<f32>,
    ) {
        self.hold -= dt;
        if self.hold <= 0. {
            self.choose(companion);
        }

        let yaw = across(self.target_yaw, camera[0], weight);
        let pitch = across(self.target_pitch, camera[1], weight);
        self.yaw.follow(yaw, SACCADE, dt);
        self.pitch.follow(across(pitch, 0.39, alert), SACCADE, dt);
    }
}

pub(super) fn asym_breath(t: f32, phase: f32, sleep: f32) -> f32 {
    let cycle = (t / (3.8 + sleep) + phase).rem_euclid(1.);
    if cycle < 0.31 {
        ease_walk(cycle / 0.31)
    } else {
        1. - ease_walk((cycle - 0.31) / 0.48)
    }
}

pub(super) fn squash_from_impulse(value: f32) -> [f32; 3] {
    let s = value.clamp(-0.14, 0.12);
    [1. - 0.5 * s, 1. - 0.5 * s, 1. + s]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saccade_hold_remains_still_during_dwell_window() {
        let mut gaze = SaccadeGaze::at(280, 0.);
        let original = [gaze.yaw.pos, gaze.pitch.pos];
        for _ in 0..90 {
            gaze.update(1. / 60., [0.; 2], 0., 0., None);
            assert_eq!([gaze.yaw.pos, gaze.pitch.pos], original);
        }

        gaze.update(gaze.hold + 0.01, [0.; 2], 0., 0., None);
        assert_ne!([gaze.yaw.pos, gaze.pitch.pos], original);
        assert!((1.79..=4.4).contains(&gaze.hold));
    }

    #[test]
    fn breath_pauses_and_squash_has_bounded_scale() {
        for (period, rest) in [(3.8, 0.), (4.8, 1.)] {
            assert_eq!(asym_breath(0., 0., rest), 0.);
            assert_eq!(asym_breath(period * 0.31, 0., rest), 1.);
            assert_eq!(asym_breath(period * 0.81, 0., rest), 0.);
        }
        assert_eq!(squash_from_impulse(-9.), [1.07, 1.07, 0.86]);
        assert_eq!(squash_from_impulse(9.), [0.94, 0.94, 1.12]);
    }

    #[test]
    fn spring_integrates_the_same_elapsed_time_at_different_rates() {
        for tuning in [SACCADE, SQUASH, TAIL_LAG, (19., 1.), (12., 1.2)] {
            let mut a = Spring1D::default();
            let mut b = Spring1D::default();
            for _ in 0..24 {
                a.follow(0.74, tuning, 0.05);
                for _ in 0..6 {
                    b.follow(0.74, tuning, 1. / 120.);
                }

                assert!((a.pos - b.pos).abs() < 1e-5);
                assert!((a.vel - b.vel).abs() < 1e-4);
            }
        }
    }
}
