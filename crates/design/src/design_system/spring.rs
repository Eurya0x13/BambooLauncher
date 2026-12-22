//! A critically damped unit-mass spring for reversible interactions.
//!
//! Sample elapsed time directly. A skipped frame changes the next sample time,
//! never the trajectory. Retargeting keeps the current position and velocity.
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug)]
pub struct Spring {
    from: f32,
    speed: f32,
    to: f32,
    started: Instant,
    duration: Duration,
}

impl Spring {
    pub fn rest(value: f32, now: Instant) -> Self {
        Self {
            from: value,
            speed: 0.,
            to: value,
            started: now,
            duration: Duration::ZERO,
        }
    }

    pub fn aim(self, value: f32, now: Instant, duration: Duration) -> Self {
        if duration.is_zero() {
            return Self::rest(value, now);
        }
        if self.to == value {
            return self;
        }

        let (from, speed) = self.sample(now);
        Self {
            from,
            speed,
            to: value,
            started: now,
            duration,
        }
    }

    pub fn target(self) -> f32 {
        self.to
    }

    pub fn elapsed(self, now: Instant) -> Duration {
        now.saturating_duration_since(self.started)
    }

    pub fn moving(self, now: Instant) -> bool {
        self.elapsed(now) < self.duration
    }

    pub fn position(self, now: Instant) -> f32 {
        self.sample(now).0
    }

    pub(super) fn sample(self, now: Instant) -> (f32, f32) {
        let elapsed = self.elapsed(now);
        if elapsed >= self.duration {
            return (self.to, 0.);
        }
        if elapsed.is_zero() {
            return (self.from, self.speed);
        }

        let seconds = self.duration.as_secs_f32();
        let t = elapsed.as_secs_f32() / seconds;
        let (delta, velocity) = damped(t, self.from - self.to, self.speed * seconds);

        (self.to + delta, velocity / seconds)
    }
}

// x(t) - target = (a + b t) exp(-w t). The last quarter fades the
// remaining tail to exactly zero, including its derivative.
pub(super) fn damped(t: f32, displacement: f32, speed: f32) -> (f32, f32) {
    let omega = 9.6;
    let b = speed + omega * displacement;
    let decay = (-omega * t).exp();
    let delta = (displacement + b * t) * decay;
    let velocity = b * decay - omega * delta;
    let u = ((1. - t) * 4.).clamp(0., 1.);
    let weight = u * u * (3. - 2. * u);
    let derivative = -24. * u * (1. - u);

    (delta * weight, velocity * weight + delta * derivative)
}

/// Advance a continuously changing target (for example camera parallax) by
/// an elapsed interval. Keep the velocity in units per second between samples.
pub fn spring_step(value: f32, velocity: &mut f32, target: f32, elapsed: f32, seconds: f32) -> f32 {
    if elapsed >= seconds {
        *velocity = 0.;
        return target;
    }

    let (x, v) = damped(
        elapsed.max(0.) / seconds,
        value - target,
        *velocity * seconds,
    );
    if x.abs() < 0.00001 && v.abs() < 0.0001 {
        *velocity = 0.;
        return target;
    }

    *velocity = v / seconds;
    target + x
}

/// Same response as a spring released from rest, for one-shot transitions.
pub fn spring_progress(t: f32) -> f32 {
    1. - damped(t.clamp(0., 1.), 1., 0.).0
}

/// Long turns and crossfades need an unhurried middle. Mirror the spring at
/// the two ends so the halfway pose is reached at exactly half the duration.
pub fn spring_phase(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    let head = t * spring_progress(t * 0.5);
    let tail = (1. - t) * spring_progress((1. - t) * 0.5);
    head / (head + tail)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moving_target_keeps_both_position_and_velocity() {
        let now = Instant::now();
        let duration = Duration::from_millis(430);
        let mut track = Spring::rest(0., now).aim(3., now, duration);

        for (ms, next) in [(74, 0.), (111, 4.), (192, 2.), (537, 0.)] {
            let time = now + Duration::from_millis(ms);
            let before = track.sample(time);
            track = track.aim(next, time, duration);
            assert_eq!(track.sample(time), before);
        }

        assert_eq!(track.sample(now + Duration::from_secs(1)), (0., 0.));
    }

    #[test]
    fn no_bounce_across_frame_rates_and_no_tail_snap() {
        let start = Instant::now();
        let duration = Duration::from_millis(540);
        let track = Spring::rest(0., start).aim(1., start, duration);

        for fps in [24, 30, 60, 90, 120, 144] {
            let mut last = 0.;
            for frame in 0..=fps {
                let time = start + Duration::from_secs_f64(frame as f64 / fps as f64);
                let (value, speed) = track.sample(time);
                assert!((last..=1.).contains(&value));
                assert!(speed >= 0.);
                last = value;
            }
            assert_eq!(last, 1.);
        }

        let last = start + duration - Duration::from_micros(10);
        assert!(track.sample(last).1.abs() < 0.001);
        assert!(!track.moving(start + duration));
    }
}
