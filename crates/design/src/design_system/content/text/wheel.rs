// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
//! Port of MochiDigitWheel.kt. Retarget each decimal place with its painted velocity.
use super::*;
use std::f32::consts::{FRAC_PI_4, PI, TAU};

const OVERSHOOT: f32 = 0.0948;
const EDGE: f32 = 0.85;

fn overshoot(distance: f32, velocity: f32, z: f32, omega: f32) -> f32 {
    let sine = (1. - z * z).sqrt();
    let frequency = omega * sine;
    let decay = z * omega;
    let b = (velocity - decay * distance) / frequency;
    let mut phase = b.atan2(-distance);
    if phase > 0. {
        phase -= TAU;
    }
    let mut t = (phase - (decay / frequency).atan()) / frequency;
    while t <= 0. {
        t += TAU / frequency;
    }
    distance.hypot(b) * sine * (-decay * t).exp()
}

fn response(remaining: f32, velocity: f32) -> (f32, f32) {
    let distance = remaining.abs().max(0.35);
    let toward = if remaining < 0. { -velocity } else { velocity };
    let peak = 7.05 * distance.powf(0.75);
    let c = (distance / OVERSHOOT).ln() / PI;
    let damping = c / c.hypot(1.);
    let z = damping.clamp(0.40, 0.92);
    let factor = (-z * z.acos() / (1. - z * z).sqrt()).exp();
    let omega = (peak / (distance * factor)).clamp(8_f32.sqrt(), 8000_f32.sqrt());
    let omega = (omega * (toward / peak).max(1.)).min(8000_f32.sqrt());
    let z = if toward.abs() < 0.0001 {
        damping
    } else {
        let (mut lo, mut hi) = (0.02, 0.99);
        for _ in 0..12 {
            let mid = (lo + hi) * 0.5;
            if overshoot(distance, toward, mid, omega) > OVERSHOOT {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        (lo + hi) * 0.5
    };
    (TAU / omega, z.clamp(0.40, 0.93))
}

struct Track {
    spring: Spring,
    target: f32,
    spec: (f32, f32),
}

impl Track {
    fn new(position: f32) -> Self {
        Self {
            spring: Spring::rest(position),
            target: position,
            spec: (0.34, 1.),
        }
    }

    fn step(&mut self, target: f32, now: Instant) -> bool {
        let prev = self.spring.frame;
        let delta = target - prev.position;
        let reverse = self.target != target && delta * prev.velocity < 0.;
        if self.target != target {
            self.target = target;
            self.spec = response(delta, prev.velocity);
        }
        self.spring
            .advance(now, target, self.spec.0, self.spec.1, 0.002);
        reverse
    }
}

fn steps(from: i32, to: i32, direction: i8) -> i32 {
    match direction {
        1 => (to - from).rem_euclid(10),
        -1 => -(from - to).rem_euclid(10),
        _ => (to - from + 5).rem_euclid(10) - 5,
    }
}

struct Wheel {
    roll: Track,
    shift: Track,
    presence: Spring,
    travel: f32,
    held: f32,
    last: Instant,
}

impl Wheel {
    fn new(digit: i32, born: bool, now: Instant) -> Self {
        Self {
            roll: Track::new(digit as f32),
            shift: Track::new(f32::from(born)),
            presence: Spring::rest(f32::from(!born)),
            travel: 1.,
            held: 0.,
            last: now,
        }
    }

    fn speed(&self) -> f32 {
        self.roll.spring.frame.velocity.abs() + self.shift.spring.frame.velocity.abs()
    }

    fn advance(&mut self, digit: Option<i32>, direction: i8, now: Instant) -> bool {
        let mut target = self.roll.target;
        if let Some(d) = digit {
            target += steps(target as i32, d, direction) as f32;
        }
        if target != self.roll.target {
            self.travel = (target - self.roll.spring.frame.position).signum();
            if self.shift.spring.frame.position.abs() > EDGE {
                self.roll = Track::new(target);
            }
        }
        let before = self.speed();
        let reversed = self.roll.step(target, now);
        let shift = self.shift.step(if digit.is_none() { 2. } else { 0. }, now);
        if reversed || shift {
            self.held = self.held.max(before);
        }
        let dt = now
            .saturating_duration_since(self.last)
            .as_secs_f32()
            .min(0.05);
        self.last = now;
        if self.speed() >= self.held || self.held < 0.5 {
            self.held = 0.;
        } else {
            self.held *= (-dt / 0.2).exp();
        }
        self.presence
            .advance(now, f32::from(digit.is_some()), 0.38, 1., 0.005);
        self.presence.running()
            || self.roll.spring.running()
            || self.shift.spring.running()
            || self.held > 0.
    }

    fn render(&self, width: Pixels, pitch: Pixels) -> Div {
        let pos = self.roll.spring.frame.position;
        let shift = self.shift.spring.frame.position;
        let slot = width * self.presence.frame.position.max(0.);
        let mut wheel = div().relative().flex_none().h_full().w(slot);
        if shift.abs() >= EDGE {
            return wheel;
        }
        let speed = self.speed().max(self.held);
        let zoom = 1. - 0.4 * (speed / 30.).min(1.);
        let motion = smooth(speed / 12.);
        let blur = f32::from(width) * 0.25 * motion.min(smooth(7. / 12.));
        let fade = |x: f32| 1. - smooth((x.abs() - 0.5) / (EDGE - 0.5));
        let passed = (pos - self.roll.target) * self.travel > 0.;
        let nearest = pos.round() as i32;
        for turn in [nearest - 1, nearest + 1, nearest] {
            if passed && (turn as f32 - self.roll.target) * self.travel > 0. {
                continue;
            }
            let u = turn as f32 - pos;
            let angle = u * FRAC_PI_4 * zoom;
            let arc = angle.sin() / FRAC_PI_4;
            let alpha = fade(arc) * fade(shift) * (1. - 0.45 * motion);
            if alpha <= 0.01 {
                continue;
            }
            let sink = 1. - 0.5 * smooth(u.abs());
            let pose = Pose {
                alpha,
                blur,
                scale: zoom * sink * angle.cos().sqrt(),
                y: pitch * (arc + shift),
            };
            wheel = wheel.child(ink(turn.rem_euclid(10).to_string().into(), pose, true));
        }
        wheel
    }
}

#[derive(Default)]
struct Place {
    wheel: Option<Wheel>,
    unit: Layers,
}

#[derive(Default)]
pub(super) struct Counter {
    places: Vec<Place>,
    last: Option<i64>,
}

impl Counter {
    pub(super) fn render(
        &mut self,
        text: &SharedString,
        mode: Mode,
        now: Instant,
        snap: bool,
        window: &mut Window,
    ) -> Div {
        let direction = match mode {
            Mode::Count(n) => self
                .last
                .replace(n)
                .map_or(0, |prev| n.unsigned_abs().cmp(&prev.unsigned_abs()) as i8),
            Mode::Formatted(d) => d,
            _ => unreachable!(),
        };
        if snap {
            self.places.clear();
        }
        let initial = self.places.is_empty();
        let style = window.text_style();
        let size = style.font_size.to_pixels(window.rem_size());
        let system = window.text_system();
        let cap = system.cap_height(system.resolve_font(&style.font()), size);
        let pitch = if cap > Pixels::ZERO {
            cap * 0.8
        } else {
            size * 0.6
        };
        let width = ('0'..='9')
            .map(|d| measure(&d.to_string().into(), window))
            .max()
            .unwrap_or(size);
        let chars: Vec<char> = text.chars().rev().collect();
        self.places
            .resize_with(chars.len().max(self.places.len()), Place::default);
        let mut keep = chars.len();
        let mut row = div().flex().h(window.line_height());
        for (i, place) in self.places.iter_mut().enumerate().rev() {
            let ch = chars.get(i);
            let digit = ch.and_then(|c| c.to_digit(10)).map(|d| d as i32);
            if let Some(d) = digit
                && place.wheel.is_none()
            {
                place.wheel = Some(Wheel::new(d, !initial, now));
            }
            if let Some(wheel) = &mut place.wheel {
                let moving = wheel.advance(digit, direction, now);
                if moving {
                    window.request_animation_frame();
                    keep = keep.max(i + 1);
                }
                if moving || digit.is_some() {
                    row = row.child(wheel.render(width, pitch));
                } else {
                    place.wheel = None;
                }
            }
            if digit.is_none() || !place.unit.slots.is_empty() {
                let unit: SharedString = if digit.is_none() {
                    ch.map(char::to_string).unwrap_or_default().into()
                } else {
                    "".into()
                };
                let mode = Mode::Formatted(direction);
                place.unit.update(&unit, mode, now, snap);
                if place.unit.slots.len() > 1 {
                    keep = keep.max(i + 1);
                }
                row = row.child(place.unit.render(mode, now, window));
            }
        }
        self.places.truncate(keep);
        row
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn carry_rolls_one_slot_and_reverse_wraps() {
        assert_eq!(steps(9, 0, 1), 1);
        assert_eq!(steps(0, 9, -1), -1);
        assert_eq!(steps(12, 8, 0), -4);
        assert_eq!(steps(-1, 9, 1), 0);
    }

    #[test]
    fn overshoot_is_independent_of_jump_size() {
        for d in [1., 4., 9.] {
            let (response, damping) = response(d, 0.);
            assert!((overshoot(d, 0., damping, TAU / response) - OVERSHOOT).abs() < 0.001);
        }
    }

    #[test]
    fn midflight_reverse_preserves_velocity() {
        let now = Instant::now();
        let mut wheel = Wheel::new(1, false, now);
        wheel.advance(Some(5), 1, now);
        let later = now + std::time::Duration::from_millis(70);
        wheel.advance(Some(5), 1, later);
        let old = wheel.roll.spring.frame;
        assert!(old.velocity > 0.);
        wheel.advance(Some(2), -1, later);
        assert_eq!(wheel.roll.spring.frame, old);
    }
}
