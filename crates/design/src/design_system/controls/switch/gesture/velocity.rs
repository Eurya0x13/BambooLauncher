//! Compose Desktop's VelocityTracker uses the slope at the newest point of a
//! quadratic fit. Keeping the sign here matters when a drag reverses on release.
use std::time::Instant;

const CAPACITY: usize = 20;
const WINDOW_MS: u32 = 100;
const GAP_MS: u32 = 40;

#[derive(Clone, Copy)]
pub(super) struct VelocityTracker {
    start: Instant,
    samples: [(u32, f32); CAPACITY],
    len: usize,
}

impl VelocityTracker {
    pub(super) fn new(now: Instant) -> Self {
        Self {
            start: now,
            // The first sample is the down event, at time and displacement zero.
            samples: [(0, 0.); CAPACITY],
            len: 1,
        }
    }

    pub(super) fn push(&mut self, now: Instant, x: f32) {
        // GPUI delivers coordinates without platform timestamps. Coalesce moves
        // delivered within one millisecond so they cannot produce a singular fit.
        let elapsed = now.saturating_duration_since(self.start).as_millis();
        let ms = u32::try_from(elapsed).unwrap_or(u32::MAX);
        let last = &mut self.samples[self.len - 1];
        if ms <= last.0 {
            last.1 = x;
            return;
        }

        if ms - last.0 > GAP_MS {
            self.len = 0;
        } else if self.len == CAPACITY {
            self.samples.copy_within(1.., 0);
            self.len -= 1;
        }
        self.samples[self.len] = (ms, x);
        self.len += 1;
    }

    pub(super) fn velocity(&self) -> f32 {
        let history = &self.samples[..self.len];
        let newest = history[self.len - 1].0;
        let first = history.partition_point(|&(t, _)| newest - t > WINDOW_MS);
        let recent = &history[first..];
        if recent.len() < 3 {
            return 0.;
        }

        // Fit x = a + b*t + c*t² with t in milliseconds, ending at t = 0.
        // Center the two predictors to eliminate a. The derivative there is b.
        let n = recent.len() as f64;
        let mut mean_t = 0.;
        let mut mean_sq = 0.;
        let mut mean_x = 0.;
        for &(ms, x) in recent {
            let t = -f64::from(newest - ms);
            mean_t += t / n;
            mean_sq += t * t / n;
            mean_x += f64::from(x) / n;
        }

        let (mut tt, mut tq, mut qq, mut tx, mut qx) = (0., 0., 0., 0., 0.);
        for &(ms, x) in recent {
            let t = -f64::from(newest - ms);
            let q = t * t - mean_sq;
            let t = t - mean_t;
            let x = f64::from(x) - mean_x;
            tt += t * t;
            tq += t * q;
            qq += q * q;
            tx += t * x;
            qx += q * x;
        }

        let det = tt * qq - tq * tq;
        if det <= 0. {
            return 0.;
        }
        (1000. * (tx * qq - qx * tq) / det) as f32
    }
}
