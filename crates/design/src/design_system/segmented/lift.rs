// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
//! The selected thumb lifts on pickup and reverses smoothly on release.
use crate::design_system::motion::response::Spring;
use std::time::Instant;

pub(super) const GROWTH: f32 = 0.14;
const THRESHOLD: f32 = 0.0005;

#[derive(Clone, Copy)]
pub(super) struct Feedback {
    lift: Spring,
    held: bool,
}

impl Default for Feedback {
    fn default() -> Self {
        Self {
            lift: Spring::rest(0.),
            held: false,
        }
    }
}

impl Feedback {
    pub(super) fn lift(&self) -> f32 {
        self.lift.frame.position
    }

    fn scale(&mut self, now: Instant) {
        // The original Animatable runs between 1.0 and 1.14. The painter uses
        // unit progress, so convert its visibility threshold to the same units.
        let response = if self.held { 0.22 } else { 0.38 };
        self.lift.advance(
            now,
            f32::from(self.held),
            response,
            0.62,
            THRESHOLD / GROWTH,
        );
    }

    pub(super) fn advance(&mut self, thumb: bool, now: Instant, reduced: bool) -> bool {
        if reduced {
            self.lift = Spring::rest(0.);
            self.held = false;
        } else {
            // Down and up can both arrive before the next paint. Sample the
            // outgoing animation at the event before changing its destination.
            if self.held != thumb && self.lift.running() {
                self.scale(now);
            }
            self.held = thumb;
            self.scale(now);
        }
        self.lift.running()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn lift_uses_elapsed_time_even_after_skipped_frames_and_reversals() {
        let start = Instant::now();
        let mut sparse = Feedback::default();
        sparse.advance(true, start, false);
        let mut dense = sparse;
        for i in 1..=14 {
            dense.advance(true, start + Duration::from_millis(i * 10), false);
        }

        let peak = start + Duration::from_millis(140);
        sparse.advance(true, peak, false);
        assert!(sparse.lift() > 1.);
        assert_eq!(sparse.lift.frame, dense.lift.frame);
        sparse.advance(false, peak, false);
        assert_eq!(sparse.lift.frame, dense.lift.frame);
        let again = peak + Duration::from_millis(80);
        sparse.advance(false, again, false);
        let release = sparse.lift.frame;
        assert!(release.velocity < 0.);
        sparse.advance(true, again, false);
        assert_eq!(sparse.lift.frame, release);
    }
}
