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
    active: bool,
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
                axis.follow_pointer(follow.target[i], dt);
            });
            moving |= settle(axis, target[i]);
        }
        follow.target = target;
        follow.last = now;
        let [x, y] = follow.axes.map(|axis| px(axis.position));
        (Some(gpui_kit::point(x, y)), moving)
    }

    pub(super) fn begin(&mut self) {
        self.cancel();
        self.active = true;
    }

    // Press feedback starts immediately. Only passing slop transfers activation
    // from the row button to the panel's slide gesture.
    pub(super) fn press_row(&mut self, hit: Option<usize>) -> bool {
        if !self.active || self.hit == hit {
            return false;
        }
        self.hit = hit;
        hit.is_some()
    }

    // PressSlide already applied slop. Time the trajectory change at the
    // input sample, not the next render (or the paint after that render).
    pub(super) fn track(
        &mut self,
        point: Point<Pixels>,
        hit: Option<usize>,
        now: Instant,
        reduced: bool,
    ) -> bool {
        if !self.active {
            return false;
        }
        let changed = self.retarget(hit);
        if changed {
            self.highlight(now, reduced);
        }
        self.follow(now, Some(point), reduced);
        changed && hit.is_some()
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

    /// A tap leaves the menu open. A slide ends with a selection or a miss.
    pub(super) fn release(&mut self) -> Option<Option<usize>> {
        let result = self.moved.then_some(self.hit);
        self.cancel();
        result
    }

    pub(super) fn cancel(&mut self) {
        // A new press can interrupt the fade, but must never inherit a hit.
        self.follow = None;
        self.active = false;
        self.last = None;
        self.moved = false;
        self.hit = None;
    }

    pub(super) fn pressed_row(&self) -> Option<usize> {
        self.hit
    }

    pub(super) fn retarget(&mut self, row: Option<usize>) -> bool {
        if !self.active {
            return false;
        }
        self.moved = true;
        if self.hit == row {
            return false;
        }
        self.hit = row;
        true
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
    trail: FollowSpring,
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
            trail: FollowSpring::rest(0.),
            alpha: FollowSpring::rest(f32::from(reduced)),
            press: FollowSpring::rest(0.),
            visible: true,
            row,
            down: false,
            last: now,
        }
    }

    fn step(&mut self, dt: f32) {
        // Only the trailing edge uses MenuList's slow spring. The leading
        // edge always comes directly from the live hit, even on reversal.
        if self.trail.step(0., dt, 0.32, 0.86) < 0. {
            self.trail = FollowSpring::rest(0.);
        }
        let response = if self.visible { 0.12 } else { 0.18 };
        self.alpha.step(f32::from(self.visible), dt, response, 1.);
        let response = if self.visible { 0.22 } else { 0.38 };
        self.press.step(f32::from(self.visible), dt, response, 0.62);
    }

    fn sample(&mut self, hit: Option<usize>, now: Instant) -> (f32, f32, bool) {
        if self.alpha != FollowSpring::rest(f32::from(self.visible))
            || self.press != FollowSpring::rest(f32::from(self.visible))
            || self.trail != FollowSpring::rest(0.)
        {
            advance(self.last, now, |dt| self.step(dt));
        }
        self.last = now;
        if let Some(row) = hit {
            // MenuList.kt snaps the edges on entry or while barely visible.
            // Preserve the independent fade and compression trajectories.
            if !self.visible || self.alpha.position < 0.05 {
                self.trail = FollowSpring::rest(0.);
            } else if row != self.row {
                let down = row > self.row;
                if self.down != down {
                    self.trail.velocity = 0.;
                }
                // Stop at the previous row's midpoint. Skipping several rows
                // must never turn the whole menu into a single highlight.
                self.trail.position = 0.5;
                self.down = down;
            }
            self.row = row;
        }
        self.visible = hit.is_some();
        let mut moving = settle(&mut self.alpha, f32::from(self.visible));
        moving |= settle(&mut self.press, f32::from(self.visible));
        moving |= settle(&mut self.trail, 0.);
        let top = self.row as f32;
        if self.down {
            (top - self.trail.position, top + 1., moving)
        } else {
            (top, top + 1. + self.trail.position, moving)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn tick_only_on_entry_into_an_enabled_row_including_the_initial_press() {
        let mut drag = Drag::default();
        let now = Instant::now();
        let at = gpui_kit::point(px(18.), px(24.));
        drag.begin();
        assert!(!drag.press_row(None));
        assert!(drag.press_row(Some(0)));
        assert!(!drag.dragging());
        assert!(!drag.track(at, Some(0), now, false));
        assert!(!drag.track(at, None, now, false));
        assert!(drag.track(at, Some(0), now, false));
        assert!(drag.track(at, Some(1), now, true));
        assert!(!drag.track(at, Some(1), now, true));
        drag.cancel();
        assert!(!drag.track(at, Some(2), now, true));
        assert_eq!(drag.release(), None);
    }

    #[test]
    fn stationary_press_has_separate_opacity_and_scale_without_stealing_clicks() {
        let mut drag = Drag::default();
        let now = Instant::now();
        drag.begin();
        drag.press_row(Some(2));
        assert_eq!(drag.highlight(now, false), Some((2., 3., true)));
        drag.highlight(now + Duration::from_millis(16), false);
        assert!(drag.opacity() > drag.press() && drag.press() > 0.);
        assert_eq!(drag.highlight(now, true), Some((2., 3., false)));
        assert_eq!(drag.press(), 0.);
        assert_eq!(drag.release(), None);
    }

    #[test]
    fn small_row_motion_follows_without_starting_a_slide_or_selecting_twice() {
        let mut drag = Drag::default();
        let start = Instant::now();
        let at = |y| Some(gpui_kit::point(px(20.), px(y)));
        drag.begin();
        drag.press_row(Some(1));
        drag.follow(start, at(30.), false);
        let change = start + Duration::from_millis(200);
        drag.follow(change, at(36.), false);
        let (point, moving) = drag.follow(change + Duration::from_millis(33), at(36.), false);
        assert!(moving && point.unwrap().y > px(32.));
        assert_eq!(drag.pressed_row(), Some(1));
        assert!(!drag.dragging());
        assert_eq!(drag.release(), None);
    }

    #[test]
    fn feedback_lags_the_pointer_but_the_hit_is_immediate() {
        let mut drag = Drag::default();
        let now = Instant::now();
        let point = |x| Some(gpui_kit::point(px(x), px(40.)));
        drag.begin();
        drag.retarget(Some(0));
        assert_eq!(drag.follow(now, point(20.), false), (point(20.), false));
        drag.retarget(Some(1));
        assert_eq!(drag.follow(now, point(90.), false), (point(20.), true));
        assert_eq!(drag.pressed_row(), Some(1));
        let (p, moving) = drag.follow(now + Duration::from_millis(30), point(90.), false);
        let x = p.unwrap().x;
        assert!(moving && x > px(20.) && x < px(90.));
        assert_eq!(drag.follow(now, point(90.), true), (None, false));
    }

    #[test]
    fn a_move_between_frames_starts_the_new_trajectory_at_input_time() {
        let mut drag = Drag::default();
        let start = Instant::now();
        let at = |y| gpui_kit::point(px(20.), px(y));
        drag.begin();
        drag.track(at(16.), Some(0), start, false);
        let event = start + Duration::from_secs(1);
        drag.track(at(80.), Some(2), event, false);
        assert_eq!(drag.pressed_row(), Some(2));
        assert_eq!(drag.highlight(event, false), Some((1.5, 3., true)));

        let frame = event + Duration::from_millis(12);
        let (top, bottom, moving) = drag.highlight(frame, false).unwrap();
        assert!(moving && top > 1.5 && top < 2.);
        assert_eq!(bottom, 3.);
        let (point, _) = drag.follow(frame, Some(at(80.)), false);
        assert!(point.unwrap().y > px(16.));
        let settle = frame + Duration::from_secs(1);
        assert_eq!(drag.highlight(settle, false), Some((2., 3., false)));
        assert_eq!(
            drag.follow(settle, Some(at(80.)), false),
            (Some(at(80.)), false)
        );
    }

    #[test]
    fn barely_visible_highlight_snaps_to_the_finger_instead_of_chasing_from_the_old_row() {
        let mut drag = Drag::default();
        let now = Instant::now();
        let point = gpui_kit::point(px(20.), px(20.));
        drag.begin();
        drag.track(point, Some(0), now, false);
        let next = now + Duration::from_millis(2);
        drag.track(point, Some(4), next, false);
        assert!(drag.opacity() < 0.05);
        assert_eq!(drag.highlight(next, false), Some((4., 5., true)));
        assert_eq!(drag.release(), Some(Some(4)));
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
    fn reversal_swaps_the_trail_immediately_and_reentry_only_inherits_the_fade() {
        let mut drag = Drag::default();
        let mut now = Instant::now();
        let frame = Duration::from_millis(16);
        let springs = |drag: &Drag| {
            let band = drag.band.as_ref().unwrap();
            (band.trail, band.alpha)
        };

        drag.begin();
        drag.retarget(Some(0));
        drag.highlight(now, false);
        now += Duration::from_secs(1);
        drag.retarget(Some(3));
        assert_eq!(drag.highlight(now, false), Some((2.5, 4., true)));
        now += frame;
        drag.highlight(now, false);
        let forward = springs(&drag);
        assert!(forward.0.velocity < 0.);
        drag.retarget(Some(4));
        assert_eq!(drag.highlight(now, false), Some((3.5, 5., true)));
        assert_eq!(springs(&drag).0.velocity, forward.0.velocity);
        drag.retarget(Some(0));
        assert_eq!(drag.highlight(now, false), Some((0., 1.5, true)));
        assert_eq!(springs(&drag), (FollowSpring::rest(0.5), forward.1));

        assert_eq!(drag.release(), Some(Some(0)));
        drag.cancel();
        drag.highlight(now, false);
        now += frame;
        drag.highlight(now, false);
        let fading = springs(&drag);
        assert!(fading.1.velocity < 0. && drag.opacity() > 0.);
        drag.begin();
        assert_eq!(drag.pressed_row(), None);
        drag.retarget(Some(1));
        drag.highlight(now, false);
        assert_eq!(springs(&drag), (FollowSpring::rest(0.), fading.1));
        now += Duration::from_secs(1);
        assert_eq!(drag.highlight(now, false), Some((1., 2., false)));
        assert_eq!(drag.opacity(), 1.);

        drag.retarget(None);
        drag.highlight(now, false);
        now += Duration::from_secs(1);
        assert_eq!(drag.highlight(now, false), None);
        assert_eq!(drag.opacity(), 0.);
        drag.retarget(Some(2));
        assert_eq!(drag.highlight(now, false), Some((2., 3., true)));
    }

    #[test]
    fn tap_and_cancel_never_commit_a_row() {
        let mut drag = Drag::default();
        drag.begin();
        drag.press_row(Some(0));
        assert!(!drag.dragging());
        assert_eq!(drag.pressed_row(), Some(0));
        assert_eq!(drag.release(), None);

        drag.begin();
        drag.retarget(Some(2));
        assert!(drag.dragging());
        drag.cancel();
        drag.retarget(Some(1));
        assert_eq!(drag.release(), None);
    }

    #[test]
    fn returning_to_origin_does_not_turn_a_slide_into_a_tap() {
        let mut drag = Drag::default();
        drag.begin();
        drag.retarget(Some(1));
        drag.retarget(None);
        assert_eq!(drag.release(), Some(None));

        drag.begin();
        drag.retarget(Some(1));
        drag.retarget(Some(2));
        assert_eq!(drag.release(), Some(Some(2)));
        assert_eq!(drag.release(), None);
    }

    #[test]
    fn trailing_edge_settles_and_reduced_motion_snaps() {
        let mut drag = Drag::default();
        let mut now = Instant::now();
        let frame = Duration::from_millis(16);
        drag.begin();
        drag.retarget(Some(0));
        assert_eq!(drag.highlight(now, false), Some((0., 1., true)));

        now += Duration::from_millis(100);
        drag.retarget(Some(2));
        drag.highlight(now, false);
        now += frame;
        let (top, bottom, moving) = drag.highlight(now, false).unwrap();
        assert!(moving && top > 0. && bottom - top > 1.);
        for _ in 0..60 {
            now += frame;
            drag.highlight(now, false);
        }
        assert_eq!(drag.highlight(now, false), Some((2., 3., false)));

        drag.retarget(Some(0));
        drag.highlight(now, false);
        now += frame;
        let (top, bottom, moving) = drag.highlight(now, false).unwrap();
        assert!(moving && bottom < 3. && bottom - top > 1.);
        assert_eq!(drag.highlight(now, true), Some((0., 1., false)));
        drag.retarget(None);
        assert_eq!(drag.highlight(now, true), None);
    }
}
