// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// PressSlideGesture.kt and MenuList.kt, with hit testing supplied by the GPUI menu.

use crate::design_system::FollowSpring;
use gpui_kit::{Bounds, Pixels, Point, ScrollHandle, Window, px};
use std::f32::consts::TAU;
use std::time::Instant;

/// The Material selection is independent of the row under the pointer.
#[derive(Default)]
pub(super) struct Indicator {
    motion: Option<Selection>,
}

struct Selection {
    spring: FollowSpring,
    target: f32,
    last: Instant,
}

impl Indicator {
    pub(super) fn position(
        &mut self,
        selected: Option<usize>,
        now: Instant,
        reduced: bool,
    ) -> Option<(f32, bool)> {
        let Some(row) = selected else {
            self.motion = None;
            return None;
        };
        let target = row as f32;
        let state = self.motion.get_or_insert_with(|| Selection {
            spring: FollowSpring::rest(target),
            target,
            last: now,
        });

        // Account for elapsed time on the old trajectory before retargeting.
        // A long press must not age the selection animation before release.
        if reduced {
            state.spring = FollowSpring::rest(target);
        } else if state.spring != FollowSpring::rest(state.target) {
            let response = TAU / 800_f32.sqrt();
            advance(state.last, now, |dt| {
                state.spring.step(state.target, dt, response, 0.6);
            });
        }
        state.target = target;
        state.last = now;
        let moving = settle(&mut state.spring, target);
        Some((state.spring.position, moving))
    }
}

// Sample the previous trajectory before changing its destination. Use the
// same integration step for a delayed frame as for an uninterrupted drag.
fn advance(last: Instant, now: Instant, mut step: impl FnMut(f32)) {
    let mut dt = now.saturating_duration_since(last).as_secs_f32().min(2.);
    while dt > 0. {
        let part = dt.min(1. / 240.);
        step(part);
        dt -= part;
    }
}

fn settle(spring: &mut FollowSpring, target: f32) -> bool {
    if (spring.position - target).abs() < 0.001 && spring.velocity.abs() < 0.01 {
        *spring = FollowSpring::rest(target);
        return false;
    }
    true
}

#[derive(Default)]
pub(super) struct Drag {
    origin: Option<(f32, f32)>,
    moved: bool,
    hit: Option<usize>,
    band: Option<Band>,
    follow: Option<PointerFollow>,
    last: Option<Instant>,
}

struct PointerFollow {
    axes: [FollowSpring; 2],
    target: [f32; 2],
    last: Instant,
}

impl Drag {
    // MenuList follows the contact separately from the two edges of the band.
    // Never feed the animated center back into hit testing.
    pub(super) fn follow(
        &mut self,
        now: Instant,
        pointer: Option<Point<Pixels>>,
        reduced: bool,
    ) -> (Option<Point<Pixels>>, bool) {
        let Some(p) = pointer.filter(|_| (self.dragging() || self.hit.is_some()) && !reduced)
        else {
            self.follow = None;
            return (None, false);
        };
        let target = [p.x.into(), p.y.into()];
        let follow = self.follow.get_or_insert_with(|| PointerFollow {
            axes: target.map(FollowSpring::rest),
            target,
            last: now,
        });
        let mut moving = false;
        for (i, axis) in follow.axes.iter_mut().enumerate() {
            advance(follow.last, now, |dt| {
                axis.step(follow.target[i], dt, 0.16, 0.8);
            });
            moving |= settle(axis, target[i]);
        }
        follow.target = target;
        follow.last = now;
        let [x, y] = follow.axes.map(|axis| px(axis.position));
        (Some(gpui_kit::point(x, y)), moving)
    }

    pub(super) fn begin(&mut self, x: f32, y: f32) {
        self.cancel();
        self.origin = Some((x, y));
    }

    // Press feedback starts immediately. Only passing slop transfers activation
    // from the row button to the panel's slide gesture.
    pub(super) fn press_row(&mut self, hit: Option<usize>) {
        self.hit = hit;
    }

    pub(super) fn track(
        &mut self,
        point: Point<Pixels>,
        hit: Option<usize>,
        scale: f32,
        window: &Window,
    ) {
        let slop = if window.last_input_was_touch() {
            f32::from(bamboo_design::design_system::gesture_tuning(window).touch_slop)
        } else {
            18. * scale
        };
        self.move_to(point.x.into(), point.y.into(), slop, hit);
    }

    /// An item or a divider can pass under a stationary finger at the list edge.
    /// The caller re-tests the hit whenever the scroll position actually changes.
    pub(super) fn scroll_edge(
        &mut self,
        at: Point<Pixels>,
        bounds: Bounds<Pixels>,
        extent: f32,
        row: f32,
        scroll: &ScrollHandle,
        window: &mut Window,
    ) -> bool {
        if !self.dragging() || !bounds.contains(&at) {
            self.last = None;
            return false;
        }
        let height = f32::from(bounds.size.height);
        let maximum = (extent - height).max(0.);
        if maximum == 0. {
            return false;
        }
        let now = Instant::now();
        let dt = self.last.replace(now).map_or(1. / 120., |last| {
            now.duration_since(last).as_secs_f32().min(0.05)
        });
        let edge = (row * 0.55).min(height * 0.35);
        let y = f32::from(at.y - bounds.top());
        let speed = (edge - y).max(0.) - (edge - height + y).max(0.);
        let mut offset = scroll.offset();
        let next = (offset.y + px(speed * dt * 14.)).clamp(px(-maximum), px(0.));
        if next == offset.y {
            return false;
        }
        offset.y = next;
        scroll.set_offset(offset);
        window.request_animation_frame();
        true
    }

    pub(super) fn move_to(&mut self, x: f32, y: f32, slop: f32, hit: Option<usize>) {
        let Some((start_x, start_y)) = self.origin else {
            return;
        };
        self.moved |= (x - start_x).hypot(y - start_y) > slop;
        if self.moved {
            self.hit = hit;
        }
    }

    /// A tap leaves the menu open. A slide ends with a selection or a miss.
    pub(super) fn release(&mut self) -> Option<Option<usize>> {
        let result = self.moved.then_some(self.hit);
        self.cancel();
        result
    }

    pub(super) fn cancel(&mut self) {
        // A new press can interrupt the fade, but must never inherit a hit.
        self.follow = None;
        self.origin = None;
        self.last = None;
        self.moved = false;
        self.hit = None;
    }

    pub(super) fn pressed_row(&self) -> Option<usize> {
        self.hit
    }

    pub(super) fn retarget(&mut self, row: Option<usize>) -> bool {
        self.moved = true;
        if self.hit == row {
            return false;
        }
        self.hit = row;
        true
    }

    #[cfg(test)]
    fn hovered(&self) -> Option<usize> {
        self.hit
    }

    pub(super) fn dragging(&self) -> bool {
        self.moved
    }

    pub(super) fn press(&self) -> f32 {
        self.band.as_ref().map_or(0., |b| b.press.position)
    }

    pub(super) fn opacity(&self) -> f32 {
        self.band
            .as_ref()
            .map_or(0., |b| b.alpha.position.clamp(0., 1.))
    }

    /// Return edges in list coordinates so scrolling does not stretch the highlight.
    pub(super) fn highlight(&mut self, now: Instant, reduced: bool) -> Option<(f32, f32, bool)> {
        if reduced || self.band.is_none() {
            self.band = self.hit.map(|row| Band::new(row, now, reduced));
            if reduced {
                return self.hit.map(|row| (row as f32, row as f32 + 1., false));
            }
        }
        let band = self.band.as_mut()?;
        let frame = band.sample(self.hit, now);
        if self.hit.is_none() && band.alpha == FollowSpring::rest(0.) {
            self.band = None;
            return None;
        }
        Some(frame)
    }
}

struct Band {
    top: FollowSpring,
    bottom: FollowSpring,
    alpha: FollowSpring,
    press: FollowSpring,
    visible: bool,
    row: usize,
    down: bool,
    last: Instant,
}

impl Band {
    fn new(row: usize, now: Instant, reduced: bool) -> Self {
        Self {
            top: FollowSpring::rest(row as f32),
            bottom: FollowSpring::rest(row as f32 + 1.),
            alpha: FollowSpring::rest(f32::from(reduced)),
            press: FollowSpring::rest(0.),
            visible: true,
            row,
            down: false,
            last: now,
        }
    }

    fn step(&mut self, dt: f32) {
        // The leading edge responds faster. Reversing swaps the spring
        // specifications while preserving the velocity of each edge.
        let edge = |spring: &mut FollowSpring, target, leading| {
            let (response, damping) = if leading { (0.19, 0.78) } else { (0.32, 0.86) };
            spring.step(target, dt, response, damping);
        };
        edge(&mut self.top, self.row as f32, !self.down);
        edge(&mut self.bottom, self.row as f32 + 1., self.down);
        let response = if self.visible { 0.12 } else { 0.18 };
        self.alpha.step(f32::from(self.visible), dt, response, 1.);
        let response = if self.visible { 0.22 } else { 0.38 };
        self.press.step(f32::from(self.visible), dt, response, 0.62);
    }

    fn sample(&mut self, hit: Option<usize>, now: Instant) -> (f32, f32, bool) {
        if self.alpha != FollowSpring::rest(f32::from(self.visible))
            || self.press != FollowSpring::rest(f32::from(self.visible))
            || self.top != FollowSpring::rest(self.row as f32)
            || self.bottom != FollowSpring::rest(self.row as f32 + 1.)
        {
            advance(self.last, now, |dt| self.step(dt));
        }
        self.last = now;
        if let Some(row) = hit {
            if !self.visible && !settle(&mut self.alpha, 0.) {
                // The old highlight has disappeared. Start at the new hit directly.
                *self = Self::new(row, now, false);
            } else if row != self.row {
                self.down = row > self.row;
                self.row = row;
            }
        }
        self.visible = hit.is_some();
        let mut moving = settle(&mut self.alpha, f32::from(self.visible));
        moving |= settle(&mut self.press, f32::from(self.visible));
        moving |= settle(&mut self.top, self.row as f32);
        moving |= settle(&mut self.bottom, self.row as f32 + 1.);
        let a = self.top.position;
        let b = self.bottom.position;
        (a.min(b), a.max(b), moving)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn stationary_press_has_separate_opacity_and_scale_without_stealing_clicks() {
        let mut drag = Drag::default();
        let now = Instant::now();
        drag.begin(0., 0.);
        drag.press_row(Some(2));
        assert_eq!(drag.highlight(now, false), Some((2., 3., true)));
        drag.highlight(now + Duration::from_millis(16), false);
        assert!(drag.opacity() > drag.press() && drag.press() > 0.);
        assert_eq!(drag.highlight(now, true), Some((2., 3., false)));
        assert_eq!(drag.press(), 0.);
        assert_eq!(drag.release(), None);
    }

    #[test]
    fn feedback_lags_the_pointer_but_the_hit_is_immediate() {
        let mut drag = Drag::default();
        let now = Instant::now();
        let point = |x| Some(gpui_kit::point(px(x), px(40.)));
        drag.begin(0., 0.);
        drag.move_to(20., 40., 5., Some(0));
        assert_eq!(drag.follow(now, point(20.), false), (point(20.), false));
        drag.move_to(90., 40., 5., Some(1));
        assert_eq!(drag.follow(now, point(90.), false), (point(20.), true));
        assert_eq!(drag.hovered(), Some(1));
        let (p, moving) = drag.follow(now + Duration::from_millis(30), point(90.), false);
        let x = p.unwrap().x;
        assert!(moving && x > px(20.) && x < px(90.));
        assert_eq!(drag.follow(now, point(90.), true), (None, false));
    }

    #[test]
    fn selection_starts_at_commit_and_tracks_the_new_row_independently() {
        let mut indicator = Indicator::default();
        let mut now = Instant::now();
        assert_eq!(indicator.position(Some(0), now, false), Some((0., false)));
        now += Duration::from_secs(1);
        assert_eq!(indicator.position(Some(2), now, false), Some((0., true)));
        now += Duration::from_millis(50);
        let (position, moving) = indicator.position(Some(2), now, false).unwrap();
        assert!(moving && position > 0. && position < 2.);
        let before = indicator.motion.as_ref().unwrap().spring;
        assert!(before.velocity > 0.);
        assert_eq!(
            indicator.position(Some(0), now, false),
            Some((position, true))
        );
        assert_eq!(indicator.motion.as_ref().unwrap().spring, before);
        now += Duration::from_millis(10);
        let (next, moving) = indicator.position(Some(1), now, false).unwrap();
        assert!(moving && next > position);
        now += Duration::from_secs(1);
        assert_eq!(indicator.position(Some(1), now, false), Some((1., false)));
        assert_eq!(indicator.position(Some(3), now, true), Some((3., false)));
        assert_eq!(indicator.position(None, now, false), None);
        assert_eq!(indicator.position(Some(4), now, false), Some((4., false)));
    }

    #[test]
    fn reversal_and_repress_keep_both_edges_and_fade_velocity() {
        let mut drag = Drag::default();
        let mut now = Instant::now();
        let frame = Duration::from_millis(16);
        let springs = |drag: &Drag| {
            let band = drag.band.as_ref().unwrap();
            (band.top, band.bottom, band.alpha)
        };

        drag.begin(0., 0.);
        drag.move_to(0., 10., 5., Some(0));
        drag.highlight(now, false);
        now += Duration::from_secs(1);
        drag.move_to(0., 40., 5., Some(3));
        assert_eq!(drag.highlight(now, false), Some((0., 1., true)));
        now += frame;
        drag.highlight(now, false);
        let forward = springs(&drag);
        assert!(forward.0.velocity > 0. && forward.1.velocity > 0.);
        drag.move_to(0., 10., 5., Some(0));
        drag.highlight(now, false);
        assert_eq!(springs(&drag), forward);

        assert_eq!(drag.release(), Some(Some(0)));
        drag.cancel();
        drag.highlight(now, false);
        now += frame;
        drag.highlight(now, false);
        let fading = springs(&drag);
        assert!(fading.2.velocity < 0. && drag.opacity() > 0.);
        drag.begin(0., 0.);
        assert_eq!(drag.hovered(), None);
        drag.move_to(0., 20., 5., Some(1));
        drag.highlight(now, false);
        assert_eq!(springs(&drag), fading);
        now += Duration::from_secs(1);
        assert_eq!(drag.highlight(now, false), Some((1., 2., false)));
        assert_eq!(drag.opacity(), 1.);

        drag.move_to(-10., 20., 5., None);
        drag.highlight(now, false);
        now += Duration::from_secs(1);
        assert_eq!(drag.highlight(now, false), None);
        assert_eq!(drag.opacity(), 0.);
        drag.move_to(0., 30., 5., Some(2));
        assert_eq!(drag.highlight(now, false), Some((2., 3., true)));
    }

    #[test]
    fn tap_and_cancel_never_commit_a_row() {
        let mut drag = Drag::default();
        drag.begin(1., 1.);
        drag.move_to(4., 5., 5., Some(0));
        assert!(!drag.dragging());
        assert_eq!(drag.hovered(), None);
        assert_eq!(drag.release(), None);

        drag.begin(1., 1.);
        drag.move_to(5., 5., 5., Some(2));
        assert!(drag.dragging());
        drag.cancel();
        drag.move_to(8., 8., 5., Some(1));
        assert_eq!(drag.release(), None);
    }

    #[test]
    fn returning_to_origin_does_not_turn_a_slide_into_a_tap() {
        let mut drag = Drag::default();
        drag.begin(0., 0.);
        drag.move_to(8., 0., 5., Some(1));
        drag.move_to(0., 0., 5., None);
        assert_eq!(drag.release(), Some(None));

        drag.begin(0., 0.);
        drag.move_to(8., 0., 5., Some(1));
        drag.move_to(8., 0., 5., Some(2));
        assert_eq!(drag.release(), Some(Some(2)));
        assert_eq!(drag.release(), None);
    }

    #[test]
    fn leading_edge_stretches_then_settles_and_reduced_motion_snaps() {
        let mut drag = Drag::default();
        let mut now = Instant::now();
        let frame = Duration::from_millis(16);
        drag.begin(0., 0.);
        drag.move_to(0., 10., 5., Some(0));
        assert_eq!(drag.highlight(now, false), Some((0., 1., true)));

        drag.move_to(0., 30., 5., Some(2));
        drag.highlight(now, false);
        now += frame;
        let (top, bottom, moving) = drag.highlight(now, false).unwrap();
        assert!(moving && top > 0. && bottom - top > 1.);
        for _ in 0..60 {
            now += frame;
            drag.highlight(now, false);
        }
        assert_eq!(drag.highlight(now, false), Some((2., 3., false)));

        drag.move_to(0., 10., 5., Some(0));
        drag.highlight(now, false);
        now += frame;
        let (top, bottom, moving) = drag.highlight(now, false).unwrap();
        assert!(moving && bottom < 3. && bottom - top > 1.);
        assert_eq!(drag.highlight(now, true), Some((0., 1., false)));
        drag.move_to(-10., 10., 5., None);
        assert_eq!(drag.highlight(now, true), None);
    }
}
