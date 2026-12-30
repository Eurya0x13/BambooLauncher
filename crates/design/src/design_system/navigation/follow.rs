// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// Port of MochiElastic.kt (MochiFollowSpring, rubberBand and jellyStretch) and
// TabBarState.kt (head and trailing droplet). GPUI supplies measured slot centers
// instead of equal tab indices. Width remains independent of the hit rectangle.

use super::super::{
    FollowSpring, Spring,
    tokens::{MOTION_FAST, MOTION_SETTLE},
};
use std::time::Instant;

// MochiMotionTokens.Settle is a critically damped spring. Use the same
// elapsed time law for the slide and scroll, including after a skipped frame.
pub(super) fn settle_tab(track: &mut FollowSpring, target: f32, elapsed: f32) {
    let omega = std::f32::consts::TAU / MOTION_SETTLE.as_secs_f32();
    let delta = track.position - target;
    let b = track.velocity + omega * delta;
    let decay = (-omega * elapsed).exp();
    track.position = target + (delta + b * elapsed) * decay;
    track.velocity = (track.velocity - omega * b * elapsed) * decay;
}

#[derive(Clone, Copy)]
pub(crate) struct Ink {
    head: FollowSpring,
    tail: FollowSpring,
    width: Spring,
    target: [f32; 2],
    last: Instant,
    underline: bool,
    held: bool,
}

impl Ink {
    fn rest(target: [f32; 2], now: Instant, underline: bool) -> Self {
        let center = target[0] + target[1] * 0.5;
        Self {
            head: FollowSpring::rest(center),
            tail: FollowSpring::rest(center),
            width: Spring::rest(target[1], now),
            target,
            last: now,
            underline,
            held: false,
        }
    }

    fn integrate(&mut self, elapsed: f32) {
        let center = self.target[0] + self.target[1] * 0.5;
        let unit = self.target[1].max(1.);
        if self.underline {
            settle_tab(&mut self.head, center, elapsed);
            self.tail = self.head;
        } else if self.held {
            self.head.step(center, elapsed, 0.22, 0.86);
            self.tail.step(self.head.position, elapsed, 0.16, 0.9);
        } else {
            self.head.step(center, elapsed, 0.42, 0.72);
            self.tail.step(self.head.position, elapsed, 0.24, 0.9);
        }
        if elapsed > 1. || (self.head.settled(center, unit) && self.tail.settled(center, unit)) {
            self.head = FollowSpring::rest(center);
            self.tail = self.head;
        }
    }

    // TabBarState re-reads the finger and release target on each frame. Slot
    // width stays at one logical unit throughout a segmented drag.
    pub(crate) fn follow_segment(
        previous: Option<Self>,
        position: f32,
        held: bool,
        now: Instant,
        elapsed: f32,
    ) -> Self {
        let target = [position, 1.];
        let Some(mut ink) = previous else {
            return Self::rest(target, now, false).held(held);
        };
        ink.target = target;
        ink.held = held;
        ink.last = now;
        ink.integrate(elapsed);
        ink
    }

    pub(crate) fn change(
        last: Option<Self>,
        target: [f32; 2],
        now: Instant,
        snap: bool,
        underline: bool,
    ) -> Self {
        let Some(mut ink) = last.filter(|old| !snap && old.underline == underline) else {
            return Self::rest(target, now, underline);
        };
        // Advance the previous destination first. Retargeting never replays an idle
        // interval or rewrites the velocity of either end of the moving indicator.
        let elapsed = now.saturating_duration_since(ink.last).as_secs_f32();
        ink.integrate(elapsed);

        // MochiTabRow reveals a previously hidden line under the new tab.
        if underline && target[1] > 0. && ink.width.position(now) <= 0. {
            ink.head = FollowSpring::rest(target[0] + target[1] * 0.5);
            ink.tail = ink.head;
        }
        ink.target = target;
        ink.width = ink.width.aim(target[1], now, MOTION_FAST);
        ink.last = now;
        ink
    }

    pub(crate) fn held(mut self, held: bool) -> Self {
        self.held = held;
        self
    }

    pub(crate) fn moving(self) -> bool {
        let center = self.target[0] + self.target[1] * 0.5;
        self.head.position != center
            || self.head.velocity != 0.
            || self.tail != self.head
            || self.width.moving(self.last)
    }

    pub(crate) fn goal(self) -> [f32; 2] {
        self.target
    }

    pub(crate) fn sample(self) -> [f32; 2] {
        let width = self.width.position(self.last).max(0.);
        [self.head.position - width * 0.5, width]
    }

    pub(crate) fn lag(self) -> f32 {
        self.tail.position - self.head.position
    }

    pub(super) fn droplet(self) -> f32 {
        let gap = self.lag() / self.target[1].max(1.);
        let pull = 1. - 1. / (gap.abs() * 0.55 + 1.);
        gap.signum() * pull / (1. + pull / 0.5)
    }

    pub(super) fn stretch(self) -> f32 {
        let speed = self.head.velocity / self.target[1].max(1.);
        (speed * 0.045).clamp(-0.10, 0.16) * 0.6
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn a_hidden_tab_line_grows_under_the_new_label_and_reverses_with_momentum() {
        let start = Instant::now();
        let hidden = Ink::change(None, [0.; 2], start, false, true);
        let end = [3., 1.];
        let reveal = Ink::change(Some(hidden), end, start, false, true);
        let at = start + MOTION_FAST / 4;
        let line = Ink::change(Some(reveal), end, at, false, true);
        assert_eq!(line.head.position, 3.5);
        assert!((0.01..1.).contains(&line.sample()[1]));

        let home = [0., 1.];
        let travel = Ink::change(Some(line), home, at, false, true);
        let turn = at + Duration::from_millis(48);
        let delta = Ink::change(Some(travel), end, turn, false, true);
        let before = Ink::change(Some(travel), home, turn, false, true);
        assert_eq!(before.head, delta.head);
        assert!(delta.head.velocity < 0.);
        let after = turn + Duration::from_millis(8);
        assert!(
            Ink::change(Some(delta), end, after, false, true)
                .head
                .position
                < delta.head.position
        );
        let snap = Ink::change(Some(delta), end, after, true, true);
        assert_eq!(snap.sample(), end);
        assert!(!snap.moving());
    }

    #[test]
    fn both_springs_carry_momentum_when_the_destination_reverses() {
        let start = Instant::now();
        let a = [0., 70.];
        let b = [280., 94.];
        let rest = Ink::change(None, a, start, false, false);
        let mut ink = Ink::change(Some(rest), b, start, false, false);
        let mut at = start;
        for _ in 0..7 {
            at += Duration::from_millis(16);
            ink = Ink::change(Some(ink), b, at, false, false);
        }
        assert!(ink.head.position > ink.tail.position && ink.tail.position > rest.tail.position);
        assert!(ink.stretch() > 0.);
        assert!((-0.5..-0.03).contains(&ink.droplet()));
        let back = Ink::change(Some(ink), a, at, false, false);
        assert_eq!(ink.head, back.head);
        assert_eq!(ink.tail, back.tail);
        assert_eq!(ink.sample(), back.sample());
        let snap = Ink::change(Some(back), a, at, true, false);
        assert_eq!(snap.sample(), a);
        assert!(!snap.moving());
    }

    #[test]
    fn tab_bar_rebounds_but_the_underline_never_overshoots() {
        for rate in [30, 60, 120] {
            for underline in [false, true] {
                let start = Instant::now();
                let goal = [112., 88.];
                let origin = Ink::change(None, [0., 70.], start, false, underline);
                let mut ink = Ink::change(Some(origin), goal, start, false, underline);
                let mut peak = 0_f32;
                for i in 1..=rate * 2 {
                    let at = start + Duration::from_secs_f32(i as f32 / rate as f32);
                    ink = Ink::change(Some(ink), goal, at, false, underline);
                    peak = peak.max(ink.sample()[0]);
                    if i * 5 == rate {
                        assert_eq!(ink.sample()[1], goal[1]);
                        assert!(ink.moving());
                    }
                }
                assert_eq!(peak > goal[0], !underline);
                assert_eq!(ink.sample(), goal);
                assert!(!ink.moving());
            }
        }
    }
}
