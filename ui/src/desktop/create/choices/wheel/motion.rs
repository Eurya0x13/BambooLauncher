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
        }
    }

    pub fn select(&mut self, index: usize, now: Instant) {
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
        self.rate = RATE;
        self.position = (self.position + rows).clamp(0., self.last as f32);
        self.velocity = 0.;
        self.target = self.position.round() as usize;
        self.precise = true;
        self.input = Some(now);
        self.sample = now;
    }

    /// Project the mouse release in rows, then use the same integer target
    /// for the landing animation and for a click on Next during deceleration.
    pub fn release(&mut self, speed: f32, now: Instant) {
        let travel = (speed * 0.14).clamp(-9., 9.);
        self.select((self.position + travel).round() as usize, now);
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
    pub item: Option<usize>,
    origin: f32,
    last: f32,
    time: Instant,
    speed: f32,
    pub moved: bool,
}

impl Drag {
    pub fn begin(item: Option<usize>, y: f32, now: Instant) -> Self {
        Self {
            item,
            origin: y,
            last: y,
            time: now,
            speed: 0.,
            moved: false,
        }
    }

    /// Positions are in logical pixels, velocity and displacement in rows.
    pub fn update(&mut self, y: f32, pitch: f32, now: Instant) -> f32 {
        if !self.moved && (y - self.origin).abs() < 5. {
            return 0.;
        }
        let delta = (self.last - y) / pitch;
        if delta != 0. {
            let dt = now
                .saturating_duration_since(self.time)
                .as_secs_f32()
                .max(0.008);
            let blend = 1. - (-dt / 0.042).exp();
            self.speed += (delta / dt - self.speed) * blend;
            self.time = now;
            self.last = y;
            self.moved = true;
        }
        delta
    }

    pub fn speed(&self, now: Instant) -> f32 {
        let age = now.saturating_duration_since(self.time).as_secs_f32();
        self.speed * (1. - age / 0.1).clamp(0., 1.)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drag_never_reverts_to_a_click_and_a_pause_cancels_momentum() {
        let start = Instant::now();
        let mut drag = Drag::begin(Some(2), 200., start);
        assert_eq!(drag.item, Some(2));
        assert_eq!(drag.update(196., 60., start), 0.);
        assert!(!drag.moved);
        let next = start + Duration::from_millis(40);
        assert_eq!(drag.update(140., 60., next), 1.);
        assert!(drag.speed(next) > 0.);
        assert_eq!(drag.speed(next + Duration::from_millis(110)), 0.);
        drag.update(200., 60., next + Duration::from_millis(120));
        assert!(drag.moved);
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
