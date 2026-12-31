// Android EdgeEffect.java (AOSP Apache-2.0), adapted for GPUI's logical pixels.
// frameworks/base/core/java/android/widget/EdgeEffect.java
// Keep the existing translated, clipped viewport and hit-test geometry in sync.
// The distance curve approximates the edge displacement of RenderNode.stretch.
use std::time::Instant;

const FREQUENCY: f32 = 24.657;
const DAMPING: f32 = 0.98;
const ABSORB: f32 = 13.;

#[derive(Clone, Copy)]
pub(super) struct Stretch {
    pub height: f32,
    pub max_speed: f32,
    density: f32,
}

impl Stretch {
    pub fn new(height: f32, max_speed: f32, density: f32) -> Self {
        Self {
            height: height.max(1.),
            max_speed: max_speed.max(0.),
            density: density.max(f32::EPSILON),
        }
    }

    pub fn visible(self, raw: f32) -> f32 {
        let fraction = (raw.abs() / self.height).min(1.);
        let curved = -(-fraction * std::f32::consts::E / 0.33).exp_m1();
        raw.signum() * self.height * 0.016 * (fraction + curved)
    }

    pub fn absorb(self, velocity: f32) -> f32 {
        // Enforce the one-viewport ceiling at the analytic peak. Clipping at
        // the first sampled frame instead makes a skipped peak inject energy.
        let decay = DAMPING * FREQUENCY;
        let omega = FREQUENCY * (1. - DAMPING * DAMPING).sqrt();
        let peak_time = (omega / decay).atan() / omega;
        let limit = self.height * FREQUENCY * (decay * peak_time).exp();
        (velocity.clamp(-self.max_speed, self.max_speed) * ABSORB).clamp(-limit, limit)
    }

    /// Integrate at the actual elapsed time, including missed frames. Stop on
    /// the first return, and accelerate the imperceptibly slow final approach.
    pub fn sample(self, spring: &mut super::Return, now: Instant) -> Option<f32> {
        let dt = now.saturating_duration_since(spring.start).as_secs_f32();
        let x = spring.raw;
        let v = spring.velocity;
        let side = if x == 0. { v.signum() } else { x.signum() };
        let (next, speed) =
            if x * v < 0. && x.abs() * self.density < 8. && v.abs() * self.density <= 200. {
                let speed = -side * 200. / self.density;
                (x + speed * dt, speed)
            } else {
                let decay = DAMPING * FREQUENCY;
                let omega = FREQUENCY * (1. - DAMPING * DAMPING).sqrt();
                let (sin, cos) = (omega * dt).sin_cos();
                let envelope = (-decay * dt).exp();
                let b = (decay * x + v) / omega;
                let next = envelope * (x * cos + b * sin);
                let speed = -decay * next + envelope * omega * (b * cos - x * sin);
                (next, speed)
            };
        if next * side < 0.
            || (next.abs() * self.density < 0.001 && speed.abs() * self.density < 0.01)
        {
            return None;
        }
        spring.start = now;
        spring.raw = next.clamp(-self.height, self.height);
        spring.velocity = if next.abs() > self.height { 0. } else { speed };
        Some(spring.raw)
    }
}
