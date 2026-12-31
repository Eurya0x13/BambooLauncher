//! Coordinates in rows. Precise input already includes platform momentum.
use std::time::{Duration, Instant};

const RATE: f32 = 28.;
const QUIET: Duration = Duration::from_millis(90);

pub struct Motion {
    pub position: f32,
    pub target: usize,
    last: usize,
    velocity: f32,
    rate: f32,
    sample: Instant,
    input: Option<Instant>,
    precise: bool,
    touch_row: Option<usize>,
}

impl Motion {
    pub fn new(index: usize, last: usize) -> Self {
        Self {
            position: index as f32,
            target: index,
            last,
            velocity: 0.,
            rate: RATE,
            sample: Instant::now(),
            input: None,
            precise: false,
            touch_row: None,
        }
    }

    pub fn track_touch(&mut self, touch: bool) {
        self.touch_row = touch.then_some(self.position.round() as usize);
    }

    #[cfg(any(test, target_os = "android"))]
    pub fn tick(&mut self) -> bool {
        let Some(previous) = self.touch_row else {
            return false;
        };
        // WheelGeometry.hapticIndex: keep the last detent through midpoint jitter.
        let nearest = self.position.round() as usize;
        if nearest == previous || (self.position - previous as f32).abs() < 0.56 {
            return false;
        }
        self.touch_row = Some(nearest);
        true
    }

    pub fn select(&mut self, index: usize, now: Instant) {
        self.touch_row = None;
        self.target = index.min(self.last);
        self.rate = RATE;
        let distance = self.target as f32 - self.position;
        if self.velocity * distance <= 0. {
            self.velocity = 0.;
        } else {
            self.velocity = self.velocity.signum() * self.velocity.abs().min(RATE * distance.abs());
        }
        // A burst of notches must not keep resetting the frame clock.
        if self.input.is_none() || self.precise {
            self.sample = now;
        }
        self.precise = false;
        self.input = Some(now);
    }

    pub fn step(&mut self, rows: isize, now: Instant) {
        // A reversal starts from the visible row, ignoring queued wheel notches.
        let reversing = (self.target as f32 - self.position) * (rows as f32) < 0.;
        let base = if reversing {
            self.position.round() as usize
        } else {
            self.target
        };
        self.select(base.saturating_add_signed(rows), now);
    }

    /// Each key moves one version from the last explicit target, even while
    /// a click or a wheel notch is still animating toward it.
    pub fn key_step(&mut self, rows: isize, now: Instant) {
        self.select(self.target.saturating_add_signed(rows), now);
    }

    pub fn pan(&mut self, rows: f32, now: Instant) {
        self.touch_row = None;
        self.drag_by(rows, now);
    }

    pub fn drag_by(&mut self, rows: f32, now: Instant) {
        self.rate = RATE;
        self.position = (self.position + rows).clamp(0., self.last as f32);
        self.velocity = 0.;
        self.target = self.position.round() as usize;
        self.precise = true;
        self.input = Some(now);
        self.sample = now;
    }

    /// Project the pointer release in rows, then use the same integer target
    /// for the landing animation and for a click on Next during deceleration.
    pub fn release(&mut self, speed: f32, now: Instant) {
        let travel = (speed * 0.14).clamp(-9., 9.);
        let touch_row = self.touch_row;
        self.select((self.position + travel).round() as usize, now);
        self.touch_row = touch_row;
        let distance = self.target as f32 - self.position;
        if speed * distance > 0. {
            self.rate = 15.;
            self.velocity = speed.signum() * speed.abs().min(self.rate * distance.abs());
        }
    }

    pub fn moving(&self) -> bool {
        self.input.is_some()
    }

    /// Signal once when both the input stream and the spring have settled.
    pub fn advance(&mut self, now: Instant, reduced: bool) -> bool {
        let Some(input) = self.input else {
            return false;
        };
        let dt = now.saturating_duration_since(self.sample).as_secs_f32();
        self.sample = now;
        let quiet = now.saturating_duration_since(input) >= QUIET;
        if self.precise && !quiet {
            return false;
        }

        // Exact critically damped spring, independent of the display refresh rate.
        let target = self.target as f32;
        if !reduced {
            let offset = self.position - target;
            let decay = (-self.rate * dt).exp();
            let linear = self.velocity + self.rate * offset;
            self.position = target + (offset + linear * dt) * decay;
            self.velocity = (self.velocity - self.rate * linear * dt) * decay;
            if (self.position - target).abs() > 0.002 || self.velocity.abs() > 0.05 {
                return false;
            }
        }
        self.position = target;
        self.velocity = 0.;
        if quiet {
            self.input = None;
        }
        quiet
    }
}

pub struct Drag {
    pub initial: usize,
    last: f32,
    time_ns: u64,
    speed: f32,
    pub moved: bool,
}

impl Drag {
    pub fn begin(initial: usize, y: f32, time_ns: u64) -> Self {
        Self {
            initial,
            last: y,
            time_ns,
            speed: 0.,
            moved: false,
        }
    }

    /// The axis recognizer has already resolved slop. Keep the full first delta
    /// and use hardware intervals even when several moves arrive in one frame.
    pub fn update(&mut self, y: f32, pitch: f32, time_ns: u64) -> f32 {
        let delta = (self.last - y) / pitch;
        if delta != 0. {
            let dt = Duration::from_nanos(time_ns.saturating_sub(self.time_ns)).as_secs_f32();
            if dt > 0. {
                let blend = 1. - (-dt / 0.042).exp();
                self.speed += (delta / dt - self.speed) * blend;
            }
            self.time_ns = time_ns;
            self.last = y;
            self.moved = true;
        }
        delta
    }

    pub fn speed(&self, time_ns: u64) -> f32 {
        let age = Duration::from_nanos(time_ns.saturating_sub(self.time_ns)).as_secs_f32();
        self.speed * (1. - age / 0.1).clamp(0., 1.)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn touch_ticks_resist_jitter_follow_inertia_and_stop_on_rollback_or_scroll() {
        let mut wheel = Motion::new(0, 8);
        let now = Instant::now();
        wheel.track_touch(true);
        for (position, tick) in [(0.51, false), (0.57, true), (0.48, false), (0.4, true)] {
            wheel.drag_by(position - wheel.position, now);
            assert_eq!(wheel.tick(), tick);
        }
        wheel.release(20., now);
        wheel.advance(now + Duration::from_secs(1), true);
        assert!(wheel.tick());
        assert!(!wheel.tick());
        wheel.track_touch(true);
        wheel.select(0, now);
        wheel.advance(now + Duration::from_secs(1), true);
        assert!(!wheel.tick());
        wheel.track_touch(true);
        wheel.pan(2., now);
        assert!(!wheel.tick());
    }

    #[test]
    fn a_drag_never_reverts_to_a_click_and_a_pause_cancels_momentum() {
        let mut drag = Drag::begin(2, 200., 0);
        assert_eq!(drag.initial, 2);
        assert_eq!(drag.update(200., 60., 0), 0.);
        assert!(!drag.moved);
        assert_eq!(drag.update(140., 60., 40_000_000), 1.);
        assert!(drag.speed(40_000_000) > 0.);
        assert_eq!(drag.speed(150_000_000), 0.);
        drag.update(200., 60., 160_000_000);
        assert!(drag.moved);
    }

    #[test]
    fn batched_samples_keep_their_velocity_and_reverse_without_an_extra_slop() {
        let mut batch = Drag::begin(2, 200., 0);
        let mut single = Drag::begin(2, 200., 0);
        for i in 1..=4 {
            batch.update(200. - i as f32 * 8., 64., i * 4_000_000);
        }
        single.update(168., 64., 16_000_000);
        assert!((batch.speed(16_000_000) - single.speed(16_000_000)).abs() < 0.001);
        assert_eq!(batch.update(170., 64., 16_000_000), -2. / 64.);
        assert!(batch.speed(16_000_000).is_finite());
    }

    #[test]
    fn release_projects_bounded_inertia_and_lands_on_a_row() {
        let start = Instant::now();
        let mut wheel = Motion::new(4, 16);
        wheel.release(20., start);
        assert_eq!(wheel.target, 7);
        assert!(wheel.advance(start + Duration::from_secs(1), false));
        assert_eq!(wheel.position, 7.);
        wheel.release(-100., start);
        assert_eq!(wheel.target, 0);
        wheel.release(200., start);
        assert_eq!(wheel.target, 16);
    }

    #[test]
    fn burst_and_reversal_commit_only_the_final_row() {
        let mut wheel = Motion::new(8, 50);
        let start = Instant::now();
        wheel.step(9, start);
        let reverse = start + Duration::from_millis(30);
        assert!(!wheel.advance(reverse, false));
        let visible = wheel.position.round() as usize;
        assert!(visible < 17);
        wheel.step(-1, reverse);
        assert_eq!(wheel.target, visible - 1);
        assert!(wheel.advance(reverse + Duration::from_secs(1), false));
        assert_eq!(wheel.position, wheel.target as f32);
        assert!(!wheel.advance(reverse + Duration::from_secs(2), false));
    }

    #[test]
    fn precise_input_tracks_partial_rows_then_snaps_within_bounds() {
        let mut wheel = Motion::new(0, 2);
        let start = Instant::now();
        wheel.pan(0.7, start);
        assert!(!wheel.advance(start + Duration::from_millis(60), false));
        assert_eq!(wheel.position, 0.7);
        assert!(wheel.advance(start + Duration::from_secs(1), false));
        assert_eq!(wheel.position, 1.);
        wheel.pan(5., start);
        assert_eq!(wheel.position, 2.);
        wheel.pan(-8., start);
        assert_eq!(wheel.position, 0.);
    }

    #[test]
    fn keys_follow_the_click_target_before_and_after_scroll_reversal() {
        let start = Instant::now();
        let mut wheel = Motion::new(3, 20);
        wheel.select(7, start);
        wheel.key_step(-1, start);
        assert_eq!(wheel.target, 6);
        wheel.key_step(1, start);
        assert_eq!(wheel.target, 7);

        let next = start + Duration::from_millis(25);
        assert!(!wheel.advance(next, false));
        let visible = wheel.position.round() as usize;
        wheel.step(-1, next);
        wheel.key_step(1, next);
        assert_eq!(wheel.target, visible);
        assert!(wheel.advance(start + Duration::from_secs(1), false));
        assert_eq!(wheel.position, visible as f32);
    }

    #[test]
    fn repeated_notches_do_not_stall_until_input_stops() {
        let mut wheel = Motion::new(0, 100);
        let start = Instant::now();
        for i in 0..10 {
            let now = start + Duration::from_millis(i * 16);
            wheel.step(1, now);
            assert!(!wheel.advance(now, false));
        }
        assert!(wheel.position > 4. && wheel.position < 10.);
        assert!(wheel.advance(start + Duration::from_secs(1), false));
        assert_eq!(wheel.position, 10.);
    }

    #[test]
    fn equivalent_elapsed_time_matches_at_different_refresh_rates() {
        let start = Instant::now();
        let sample = |frames| {
            let mut wheel = Motion::new(0, 20);
            wheel.select(5, start);
            for frame in 1..=frames {
                let now = start + Duration::from_micros(100_000 * frame / frames);
                assert!(!wheel.advance(now, false));
            }
            wheel.position
        };
        assert!((sample(3) - sample(12)).abs() < 0.0001);
    }

    #[test]
    fn reduced_motion_debounces_even_when_the_selection_is_instant() {
        let mut wheel = Motion::new(1, 5);
        let start = Instant::now();
        wheel.select(4, start);
        assert!(!wheel.advance(start, true));
        assert!(wheel.moving());
        assert_eq!(wheel.position, 4.);
        wheel.step(3, start);
        assert!(wheel.advance(start + QUIET, true));
        assert_eq!(wheel.position, 5.);
        assert!(!wheel.moving());
    }
}
