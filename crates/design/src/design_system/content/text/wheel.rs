// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
//! Port of MochiDigitWheel.kt. Retarget each decimal place with its painted velocity.
use super::*;
use crate::design_system::tokens::{MOTION_NORMAL, MOTION_SETTLE};
use gpui_kit::{Bounds, size};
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

    fn sample(&mut self, now: Instant) {
        if self.spring.running() {
            self.spring
                .advance(now, self.target, self.spec.0, self.spec.1, 0.002);
        }
    }

    fn retarget(&mut self, target: f32, now: Instant) -> bool {
        if self.target == target {
            return false;
        }
        let prev = self.spring.frame;
        let delta = target - prev.position;
        self.target = target;
        self.spec = response(delta, prev.velocity);
        self.spring
            .advance(now, target, self.spec.0, self.spec.1, 0.002);
        delta * prev.velocity < 0.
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
        // Retarget using the live speed under the old spec, including when
        // each successive paint carries another digit.
        self.roll.sample(now);
        self.shift.sample(now);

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
        let reversed = self.roll.retarget(target, now);
        // A reversal can also interrupt a digit that is still entering or leaving.
        if self.presence.running() {
            self.presence
                .advance(now, f32::from(self.shift.target == 0.), 0.38, 1., 0.005);
        }
        let shift = self
            .shift
            .retarget(if digit.is_none() { 2. } else { 0. }, now);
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
        if reversed || shift {
            self.held = self.held.max(before);
        }
        self.presence
            .advance(now, f32::from(digit.is_some()), 0.38, 1., 0.005);
        self.presence.running()
            || self.roll.spring.running()
            || self.shift.spring.running()
            || self.held > 0.
    }

    fn glyphs(&self, metrics: Metrics, mut draw: impl FnMut(SharedString, Pose)) {
        let pos = self.roll.spring.frame.position;
        let shift = self.shift.spring.frame.position;
        if shift.abs() >= EDGE {
            return;
        }
        let speed = self.speed().max(self.held);
        if speed == 0. && pos == self.roll.target && shift == 0. {
            draw(
                DIGITS[(pos as i32).rem_euclid(10) as usize].into(),
                Pose::default(),
            );
            return;
        }
        // Mochi caps blur at one step's peak. Our sampler spreads ink over 17
        // translucent copies of an already scaled glyph. Cap the other losses
        // at that speed too, without limiting the wheel's physical velocity.
        let visual_speed = speed.min(7.);
        let zoom = 1. - 0.4 * visual_speed / 30.;
        let motion = smooth(visual_speed / 12.);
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
            let scale = zoom * sink * angle.cos().sqrt();
            // Keep the centre legible and soften the receding digits.
            let blur = f32::from(metrics.width) * (1. - sink) * motion * 0.25;
            let pose = Pose {
                alpha,
                blur,
                scale,
                y: metrics.pitch * (arc + shift),
            };
            draw(DIGITS[turn.rem_euclid(10) as usize].into(), pose);
        }
    }
}

const DIGITS: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];

#[derive(Clone, Copy)]
pub(super) struct Metrics {
    width: Pixels,
    pitch: Pixels,
}

impl Metrics {
    pub(super) fn new(window: &Window) -> Self {
        let style = window.text_style();
        let size = style.font_size.to_pixels(window.rem_size());
        let system = window.text_system();
        let cap = system.cap_height(system.resolve_font(&style.font()), size);
        let pitch = if cap > Pixels::ZERO {
            cap * 0.8
        } else {
            size * 0.6
        };
        let width = DIGITS
            .iter()
            .map(|d| measure(&(*d).into(), window))
            .max()
            .unwrap_or(size);
        Self { width, pitch }
    }
}

struct Glyph {
    left: Pixels,
    width: Pixels,
    ink: RollerInk,
}

#[derive(Default)]
pub(super) struct Frame {
    glyphs: Vec<Glyph>,
    pub(super) width: Pixels,
    pub(super) moving: bool,
}

impl Frame {
    // A wheel may have multiple visible glyphs, but it is one indivisible cell.
    pub(super) fn cut(&self, limit: Pixels) -> Option<Pixels> {
        self.glyphs
            .iter()
            .find(|g| g.left <= limit && limit < g.left + g.width)
            .map(|g| g.left)
    }

    pub(super) fn paint(self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        for glyph in self.glyphs {
            let slot = Bounds::new(
                point(bounds.left() + glyph.left, bounds.top()),
                size(glyph.width, bounds.size.height),
            );
            glyph.ink.paint(slot, true, window, cx);
        }
    }
}

#[derive(Default)]
struct Place {
    wheel: Option<Wheel>,
    unit: Layers,
}

impl Place {
    fn update(&mut self, ch: Option<char>, born: bool, direction: i8, now: Instant) -> bool {
        let digit = ch.and_then(|c| c.to_digit(10)).map(|d| d as i32);
        if let Some(d) = digit
            && self.wheel.is_none()
        {
            self.wheel = Some(Wheel::new(d, born, now));
        }
        let mut moving = false;
        if let Some(wheel) = &mut self.wheel {
            moving = wheel.advance(digit, direction, now);
            if !moving && digit.is_none() {
                self.wheel = None;
            }
        }
        let symbol = ch.filter(|_| digit.is_none());
        if symbol.is_some() || !self.unit.slots.is_empty() {
            let mode = Mode::Formatted(direction);
            if born && self.unit.slots.is_empty() {
                self.unit.update(&"".into(), mode, now, true);
            }
            let text = symbol.map(|c| c.to_string()).unwrap_or_default();
            self.unit.update(&text.into(), mode, now, false);
            if self.unit.running() {
                moving = true;
            } else if symbol.is_none() {
                self.unit.slots.clear();
            }
        }
        moving
    }

    fn append(
        &self,
        frame: &mut Frame,
        metrics: Metrics,
        direction: i8,
        now: Instant,
        window: &Window,
    ) {
        if let Some(wheel) = &self.wheel {
            let width = metrics.width * wheel.presence.frame.position.max(0.);
            wheel.glyphs(metrics, |text, pose| {
                frame.glyphs.push(Glyph {
                    left: frame.width,
                    width,
                    ink: RollerInk::new(text, pose, window),
                });
            });
            frame.width += width;
        }
        if self.unit.slots.is_empty() {
            return;
        }
        let mut width = Pixels::ZERO;
        let mut weight: f32 = 0.;
        for slot in &self.unit.slots {
            let amount = slot.layer.frame.position.clamp(0., 1.);
            width += measure(&slot.text, window) * amount;
            weight += amount;
        }
        let width = width / weight.max(0.001);
        for slot in &self.unit.slots {
            if slot.text.is_empty() {
                continue;
            }
            let pose = slot.pose(
                Mode::Formatted(direction),
                now,
                window.line_height(),
                f32::from(window.rem_size()) / 16.,
                window.scale_factor(),
            );
            if pose.alpha > 0.001 {
                frame.glyphs.push(Glyph {
                    left: frame.width,
                    width,
                    ink: RollerInk::new(slot.text.clone(), pose, window),
                });
            }
        }
        frame.width += width;
    }
}

// Charts group thousands with commas. A localized fractional comma is also
// accepted for the one- and two-place readings used by memory and transfer rates.
fn parts(text: &str) -> (&str, &str) {
    let split = text.rfind(['.', ',']).filter(|&at| {
        let tail = &text[at + 1..];
        let digits = tail.bytes().take_while(u8::is_ascii_digit).count();
        digits > 0 && !(text.as_bytes()[at] == b',' && digits == 3 && !text[..at].contains('.'))
    });
    text.split_at(split.unwrap_or(text.len()))
}

// Keep the units wheel on the same side of the decimal point even when the
// formatter drops trailing zeroes. Leading digits retire from the opposite end.
#[derive(Default)]
pub(super) struct Counter {
    whole: Vec<Place>,
    fraction: Vec<Place>,
    last: Option<u64>,
    group: Option<usize>,
    progress_change: Option<Instant>,
    streaming: bool,
}

impl Counter {
    /// The wheel intentionally draws neighboring digits on the arc. When
    /// progress advances faster than one roll can settle, show the current
    /// sample in those same cells. Ignore repaints and allow a slower exit
    /// threshold so a jittery transfer cannot alternate modes every step.
    pub(super) fn follow_progress(&mut self, order: u64, text: &str, now: Instant, snap: bool) {
        if snap {
            self.progress_change = None;
            self.streaming = false;
            return;
        }
        if self.last == Some(order) {
            return;
        }
        let interval = if self.streaming {
            MOTION_NORMAL
        } else {
            MOTION_SETTLE
        };
        self.streaming = self
            .progress_change
            .replace(now)
            .is_some_and(|at| now.saturating_duration_since(at) < interval);
        if !self.streaming {
            return;
        }

        // Progress is an integer, with the percent sign in its own static span.
        // A carry must also finish any leading digit's width and entry animation.
        self.whole.resize_with(text.len(), Place::default);
        for (place, ch) in self.whole.iter_mut().zip(text.bytes().rev()) {
            let digit = i32::from(ch - b'0');
            let wheel = place
                .wheel
                .get_or_insert_with(|| Wheel::new(digit, false, now));
            if wheel.roll.target as i32 % 10 != digit || wheel.roll.spring.running() {
                wheel.roll = Track::new(digit as f32);
            }
            wheel.shift = Track::new(0.);
            wheel.presence = Spring::rest(1.);
            wheel.held = 0.;
            wheel.last = now;
        }
    }

    pub(super) fn direction(&mut self, order: u64, group: Option<usize>) -> i8 {
        let previous = self.last.replace(order).unwrap_or(order);
        let old = std::mem::replace(&mut self.group, group);
        if let (Some(a), Some(b)) = (old, group)
            && a != b
        {
            return b.cmp(&a) as i8;
        }
        order.cmp(&previous) as i8
    }

    fn update(&mut self, text: &str, direction: i8, now: Instant, snap: bool) -> bool {
        if snap {
            self.whole.clear();
            self.fraction.clear();
        }
        let born = !self.whole.is_empty() || !self.fraction.is_empty();
        let mut moving = false;
        let mut update = |places: &mut Vec<Place>, mut chars: std::str::Chars, reverse: bool| {
            let count = chars.clone().count();
            places.resize_with(count.max(places.len()), Place::default);
            let mut keep = count;
            for (index, place) in places.iter_mut().enumerate() {
                let ch = if reverse {
                    chars.next_back()
                } else {
                    chars.next()
                };
                if place.update(ch, born, direction, now) {
                    keep = keep.max(index + 1);
                    moving = true;
                }
            }
            places.truncate(keep);
        };
        let (whole, fraction) = parts(text);
        update(&mut self.whole, whole.chars(), true);
        update(&mut self.fraction, fraction.chars(), false);
        moving
    }

    pub(super) fn frame(
        &mut self,
        text: &str,
        direction: i8,
        now: Instant,
        snap: bool,
        metrics: Metrics,
        window: &Window,
    ) -> Frame {
        let mut frame = Frame {
            moving: self.update(text, direction, now, snap),
            ..Frame::default()
        };
        for place in self.whole.iter().rev().chain(&self.fraction) {
            place.append(&mut frame, metrics, direction, now, window);
        }
        frame
    }

    pub(super) fn render(
        &mut self,
        text: &SharedString,
        mode: Mode,
        now: Instant,
        snap: bool,
        window: &mut Window,
    ) -> Div {
        let direction = match mode {
            Mode::Count(n) => self.direction(n.unsigned_abs(), None),
            Mode::Formatted(d) => d,
            _ => unreachable!(),
        };
        let frame = self.frame(text, direction, now, snap, Metrics::new(window), window);
        let moving = frame.moving;
        div()
            .relative()
            .w(frame.width)
            .h(window.line_height())
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, cx| {
                        frame.paint(bounds, window, cx);
                    },
                )
                .absolute()
                .inset_0(),
            )
            .children(moving.then(animation_frame))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn wheel(place: &Place) -> &Wheel {
        place.wheel.as_ref().expect("a decimal digit")
    }

    #[test]
    fn fast_progress_keeps_the_latest_digit_and_resumes_after_a_gap() {
        let start = Instant::now();
        let mut counter = Counter::default();
        let sample = |counter: &mut Counter, ms, value: u64, snap| {
            let at = start + Duration::from_millis(ms);
            let text = value.to_string();
            counter.follow_progress(value, &text, at, snap);
            let direction = counter.direction(value, None);
            counter.update(&text, direction, at, snap)
        };
        assert!(!sample(&mut counter, 0, 8, false));
        assert!(sample(&mut counter, 800, 9, false));
        assert!(sample(&mut counter, 835, 9, false));
        assert!(!counter.streaming);
        assert!(!sample(&mut counter, 900, 10, false));
        assert_eq!(counter.whole.len(), 2);
        assert_eq!(wheel(&counter.whole[1]).presence.frame.position, 1.);
        assert_eq!(wheel(&counter.whole[0]).roll.spring.frame.position, 0.);
        assert!(!sample(&mut counter, 1200, 13, false));
        assert!(counter.streaming);
        assert_eq!(wheel(&counter.whole[0]).roll.spring.frame.position, 3.);
        assert!(!sample(&mut counter, 1640, 13, false));
        assert!(sample(&mut counter, 1650, 14, false));
        assert!(!counter.streaming);
        assert!(!sample(&mut counter, 1700, 15, true));
        assert!(sample(&mut counter, 1750, 16, false));
    }

    #[test]
    fn only_the_changed_decimal_rolls() {
        let now = Instant::now();
        let mut counter = Counter::default();
        assert!(!counter.update("15.5", 0, now, false));
        assert!(counter.update("15.6", 1, now, false));
        assert!(!wheel(&counter.whole[0]).roll.spring.running());
        assert!(!wheel(&counter.whole[1]).roll.spring.running());
        assert!(!counter.fraction[0].unit.running());
        let digit = wheel(&counter.fraction[1]);
        assert_eq!(digit.roll.spring.frame.position, 5.);
        assert_eq!(digit.roll.target, 6.);
        assert!(!counter.update("15.6", 0, now + Duration::from_secs(2), false));
    }

    #[test]
    fn changing_precision_preserves_units_and_retires_fractional_slots() {
        let now = Instant::now();
        let mut counter = Counter::default();
        assert!(!counter.update("5.5", 0, now, false));
        assert!(counter.update("6", 1, now, false));
        assert_eq!(wheel(&counter.whole[0]).roll.target, 6.);
        assert_eq!(wheel(&counter.fraction[1]).shift.target, 2.);
        assert!(counter.fraction[0].unit.running());
        let mid = now + Duration::from_millis(60);
        counter.update("6", 0, mid, false);
        let previous = wheel(&counter.fraction[1]).presence.frame;
        assert!(previous.velocity < 0.);
        counter.update("5.5", -1, mid, false);
        assert_eq!(previous, wheel(&counter.fraction[1]).presence.frame);
        let later = now + Duration::from_secs(1);
        counter.update("6", 1, later, true);
        assert!(counter.fraction.is_empty());
        assert!(!counter.update("6", 0, later, false));
        assert!(counter.update("6.5", 1, later, false));
        assert_eq!(wheel(&counter.fraction[1]).presence.frame.position, 0.);
        assert!(!wheel(&counter.whole[0]).roll.spring.running());
    }

    #[test]
    fn counter_reuses_ones_across_carry_and_removes_finished_leading_digits() {
        let now = Instant::now();
        let mut counter = Counter::default();
        counter.update("9", 0, now, false);
        counter.update("10", 1, now, false);
        assert_eq!(wheel(&counter.whole[0]).roll.target, 10.);
        assert_eq!(wheel(&counter.whole[1]).presence.frame.position, 0.);
        let later = now + Duration::from_secs(2);
        assert!(!counter.update("10", 0, later, false));
        assert!(counter.update("9", -1, later, false));
        assert_eq!(wheel(&counter.whole[0]).roll.target, 9.);
        assert_eq!(counter.whole.len(), 2);
        assert!(!counter.update("9", 0, later + Duration::from_secs(2), false));
        assert_eq!(counter.whole.len(), 1);
        assert_eq!(parts("1,000"), ("1,000", ""));
        assert_eq!(parts("1,000.5"), ("1,000", ".5"));
        assert_eq!(parts("10,25"), ("10", ",25"));
    }

    #[test]
    fn group_change_wins_then_full_width_unsigned_values_resume() {
        let mut counter = Counter::default();
        assert_eq!(counter.direction(u64::MAX, Some(0)), 0);
        assert_eq!(counter.direction(1, Some(1)), 1);
        assert_eq!(counter.direction(0, Some(1)), -1);
        assert_eq!(counter.direction(u64::MAX, Some(0)), -1);
        assert_eq!(counter.direction(u64::MAX - 1, Some(0)), -1);
        assert_eq!(counter.direction(u64::MAX, Some(0)), 1);
        assert_eq!(counter.direction(u64::MAX, None), 0);
    }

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
    fn continuous_targets_advance_the_digits_before_the_next_step() {
        let start = Instant::now();
        let mut wheel = Wheel::new(0, false, start);
        for step in 1..=8 {
            let now = start + Duration::from_millis(step * 32);
            wheel.advance(Some(step as i32), 1, now);
        }
        assert!(wheel.roll.spring.frame.position > 1.);
        assert!(wheel.roll.spring.frame.velocity > 0.);
        assert!(!wheel.advance(Some(8), 0, start + Duration::from_secs(3)));
        assert_eq!(wheel.roll.spring.frame.position, 8.);
    }

    #[test]
    fn fast_roll_keeps_the_center_sharp_and_preserves_the_velocity() {
        let mut wheel = Wheel::new(2, false, Instant::now());
        wheel.roll.spring.frame.velocity = 80.;
        let metrics = Metrics {
            width: px(10.),
            pitch: px(9.),
        };
        let mut center = None;
        wheel.glyphs(metrics, |digit, pose| {
            if digit.as_ref() == "2" {
                center = Some(pose);
            }
        });
        let pose = center.unwrap();
        assert_eq!(pose.blur, 0.);
        assert!(pose.alpha > 0.7 && pose.scale >= 0.9);
        assert_eq!(wheel.speed(), 80.);
    }

    #[test]
    fn midflight_reverse_preserves_velocity() {
        let now = Instant::now();
        let mut wheel = Wheel::new(1, false, now);
        wheel.advance(Some(5), 1, now);
        let later = now + Duration::from_millis(110);
        wheel.advance(Some(5), 1, later);
        let old = wheel.roll.spring.frame;
        assert!(old.velocity > 0.);
        wheel.advance(Some(2), -1, later);
        assert_eq!(wheel.roll.spring.frame, old);
        assert!(wheel.held > 0.);
        for step in 1..=80 {
            wheel.advance(Some(2), 0, later + Duration::from_millis(step * 20));
        }
        assert_eq!(wheel.held, 0.);
        assert!(!wheel.roll.spring.running());
    }
}
