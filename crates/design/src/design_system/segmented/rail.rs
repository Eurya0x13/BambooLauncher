// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// MochiSegmentedControl.kt and TabBarState.kt. Integrate in logical slot units,
// then paint the rail and thumb in one pass using this frame's actual bounds.

use super::{Ink, lift::GROWTH, scrub};
use crate::design_system::{Curve, FollowSpring, palette, tokens::*};
use gpui_kit::{
    App, Bounds, HitboxBehavior, IntoElement, Pixels, Styled, Window, canvas, point, px, size,
};
use std::{cell::Cell, rc::Rc, time::Instant};

#[derive(Clone, Copy)]
pub(super) struct Pose {
    ink: Ink,
    shift: [FollowSpring; 2],
    target: [f32; 2],
    pub(super) pressed: Option<usize>,
    last: Instant,
}

impl Pose {
    fn elapsed(self, now: Instant) -> f32 {
        let dt = now.saturating_duration_since(self.last).as_secs_f32();
        // MochiElastic starts with a short step when an idle spring wakes up.
        if dt > 0. && !self.moving(false) {
            1. / 120.
        } else {
            dt
        }
    }

    fn advance(
        previous: Option<Self>,
        index: usize,
        drag: Option<scrub::Drag>,
        now: Instant,
        reduce: bool,
    ) -> Self {
        let previous = previous.filter(|_| !reduce);
        let dt = previous.map_or(0., |p| p.elapsed(now));
        let held = drag.is_some();
        let position = index as f32 + drag.map_or(0., |d| d.offset);
        let ink = Ink::follow_segment(previous.map(|p| p.ink), position, held, now, dt);
        let rest = FollowSpring::rest(0.);
        let mut next = Self {
            ink,
            shift: [rest; 2],
            target: if reduce {
                [0.; 2]
            } else {
                drag.map_or([0.; 2], |d| d.shift)
            },
            pressed: None,
            last: now,
        };
        if let Some(old) = previous {
            for (i, mut spring) in old.shift.into_iter().enumerate() {
                let target = next.target[i];
                spring.step(target, dt, 0.3, 0.62);
                next.shift[i] = spring;
            }
            // TabBarState.atRest treats rail movement as a vector in pixels,
            // not a fraction of a slot. Don't repaint for a subpixel tail.
            let [x, y] = next.shift;
            let settled =
                !held && x.position.hypot(y.position) < 0.1 && x.velocity.hypot(y.velocity) < 1.;
            if dt > 1. || settled {
                next.shift = next.target.map(FollowSpring::rest);
            } else if held {
                for (spring, target) in next.shift.iter_mut().zip(next.target) {
                    if spring.settled(target, 1.) {
                        *spring = FollowSpring::rest(target);
                    }
                }
            }
        }
        next
    }

    fn moving(self, reduce: bool) -> bool {
        !reduce
            && (self.ink.moving()
                || (0..2).any(|i| self.shift[i] != FollowSpring::rest(self.target[i])))
    }

    pub(super) fn shift(self) -> [f32; 2] {
        self.shift.map(|s| s.position)
    }

    fn head(self) -> f32 {
        self.ink.sample()[0]
    }

    pub(super) fn weight(self, index: usize) -> f32 {
        (1. - (self.head() - index as f32).abs()).clamp(0., 1.)
    }

    #[cfg(any(test, target_os = "android"))]
    fn nearest(self, count: usize) -> usize {
        (self.head().round() as usize).min(count.saturating_sub(1))
    }

    fn geometry(
        self,
        bounds: Bounds<Pixels>,
        count: usize,
        rtl: bool,
        scale: f32,
        lift: f32,
    ) -> (Bounds<Pixels>, Bounds<Pixels>) {
        let pitch =
            ((bounds.size.width - SPACE_MICRO * (scale * 2.)) / count as f32).max(Pixels::ZERO);
        capsules(bounds, scale, self.ink, lift, self.shift(), |at| {
            let x = if rtl { count as f32 - 1. - at } else { at };
            [pitch * x, pitch * (x + 1.)]
        })
    }
}

// The two ends use the actual cell edges. This lets navigation keep unequal
// labels while a regular picker can still stretch beyond its first or last slot.
fn capsules(
    bounds: Bounds<Pixels>,
    scale: f32,
    ink: Ink,
    lift: f32,
    shift: [f32; 2],
    slot: impl Fn(f32) -> [Pixels; 2],
) -> (Bounds<Pixels>, Bounds<Pixels>) {
    let pad = SPACE_MICRO * scale;
    let height = SPACE_S9 * scale;
    let [dx, dy] = shift.map(|x| px(x * scale));
    let center = bounds.center() + point(dx, dy);
    let base = Bounds::new(
        point(bounds.left() + dx, center.y - height * 0.5),
        size(bounds.size.width, height),
    );
    let x = ink.sample()[0];
    let lag = ink.lag() * 0.55;
    let [a, b] = slot(x);
    let [c, d] = slot(x + lag);
    let left = a.min(c);
    let right = b.max(d);
    let t = (lag.abs() / 1.2).min(1.);
    let thin = 1. - 0.16 * t * t * (3. - 2. * t);
    let grow = GROWTH * lift;
    let thumb_width = (right - left) * (1. + grow);
    let thumb_height = (height - pad * 2.) * thin * (1. + grow * 0.6);
    let cx = base.left() + pad + (left + right) * 0.5;
    let thumb = Bounds::new(
        point(cx - thumb_width * 0.5, center.y - thumb_height * 0.5),
        size(thumb_width, thumb_height),
    );
    let left = base.left().min(thumb.left() - pad);
    let right = base.right().max(thumb.right() + pad);
    let track = Bounds::new(point(left, base.top()), size(right - left, height));
    (track, thumb)
}

fn paint((base, rect): (Bounds<Pixels>, Bounds<Pixels>), colors: Palette, window: &mut Window) {
    let track = colors.solid_fill(colors.tertiary_fill);
    Curve::Pill.paint(base, track, window);
    Curve::Pill.paint(rect, colors.thumb(), window);
}

/// Interpolate both edges so the thumb changes width with the label. Use
/// the end slot's pitch for the rubber band outside the track.
fn measured_slot(widths: &[f32], at: f32, rtl: bool, scale: f32) -> [Pixels; 2] {
    let last = widths.len() - 1;
    let i = (at as usize).min(last);
    let width = widths[i];
    let t = at - i as f32;
    let left = widths[..i].iter().sum::<f32>() + t * width;
    let next = if at < 0. || i == last {
        width
    } else {
        widths[i + 1]
    };
    let right = left + width + t * (next - width);
    if rtl {
        let end = widths.iter().sum::<f32>();
        [px((end - right) * scale), px((end - left) * scale)]
    } else {
        [px(left * scale), px(right * scale)]
    }
}

pub(super) fn render(
    id: &'static str,
    selected: usize,
    observer: scrub::Scrub,
    window: &mut Window,
    cx: &mut App,
) -> (
    Pose,
    Rc<scrub::Pointer>,
    impl IntoElement + use<>,
    impl IntoElement + use<>,
) {
    let layout = (observer.count, observer.rtl);
    let state = window.with_element_namespace(id, |window| {
        window.use_keyed_state("segments", cx, |_, _| {
            (
                Cell::new(layout),
                Cell::<Option<Pose>>::default(),
                Rc::new(scrub::Pointer::default()),
            )
        })
    });
    let (slots, old, pointer) = state.read(cx);
    if slots.replace(layout) != layout {
        old.set(None);
        pointer.interrupt();
    }
    let pointer = pointer.clone();
    let target = pointer.sync(
        selected,
        observer.count,
        observer.rtl,
        window.is_window_active(),
    );
    pointer.schedule(window);
    let contact = pointer.contact.get();
    let drag = contact.and_then(|p| p.sample(observer.rtl));
    let reduce = cx.reduce_motion();
    let now = Instant::now();
    let (feedback, pressing) = pointer.feedback(now, reduce);
    let mut pose = Pose::advance(old.get(), target, drag, now, reduce);
    let waiting = !reduce && contact.is_some_and(|c| c.waiting(now));
    if !waiting {
        pose.pressed = contact.and_then(scrub::Contact::pressed);
    }
    #[cfg(target_os = "android")]
    if drag.is_some()
        && contact.is_some_and(|p| p.touch.is_some())
        && crate::android::launcher(cx)
        && old
            .get()
            .is_some_and(|previous| previous.nearest(layout.0) != pose.nearest(layout.0))
    {
        pointer.ticks.tick(cx);
    }
    old.set(Some(pose));
    if pose.moving(reduce) || pressing || waiting {
        window.request_animation_frame();
    }

    let colors = palette(cx);
    let input = pointer.clone();
    let sensor = observer.clone();
    let element = canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let scale = f32::from(window.rem_size()) / 16.;
            let lift = feedback.lift();
            let geometry = if let Some(widths) = &observer.widths {
                capsules(bounds, scale, pose.ink, lift, pose.shift(), |at| {
                    measured_slot(widths, at, observer.rtl, scale)
                })
            } else {
                pose.geometry(bounds, observer.count, observer.rtl, scale, lift)
            };
            paint(geometry, colors, window);
        },
    )
    .absolute()
    .inset_0();

    // Paint behind the labels, but arbitrate over them before a cell tap
    // consumes the release. This preserves the original grab offset.
    let input_layer = canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |bounds, hit, window, _| {
            sensor.observe(pointer, selected, pose.head(), bounds, hit, window);
        },
    )
    .absolute()
    .inset_0();
    (pose, input, element, input_layer)
}

#[cfg(test)]
mod tests {
    use super::super::lift::Feedback;
    use super::*;
    use std::time::Duration;

    #[test]
    fn detents_do_not_extend_beyond_the_first_or_last_segment() {
        let now = Instant::now();
        let pose = |i| Pose::advance(None, i, None, now, false);
        assert_eq!(pose(0).nearest(3), 0);
        assert_eq!(pose(1).nearest(3), 1);
        assert_eq!(pose(3).nearest(3), 2);
    }

    #[test]
    fn unequal_labels_use_the_same_bounds_for_dragging_and_painting() {
        let slots = [44., 90., 62.];
        for (i, center) in [22., 89., 165.].into_iter().enumerate() {
            let index = scrub::index_at(&slots, center);
            let [a, b] = measured_slot(&slots, index, false, 1.);
            let [c, d] = measured_slot(&slots, index, true, 1.);
            assert_eq!(index, i as f32);
            assert_eq!(b - a, px(slots[i]));
            assert_eq!((a + b) * 0.5, px(center));
            assert_eq!(a + d, px(196.));
            assert_eq!(b + c, px(196.));
        }
    }

    #[test]
    fn unrelated_paints_never_change_the_first_step_out_of_rest() {
        let start = Instant::now();
        let rest = Pose::advance(None, 0, None, start, false);
        let first = |wait| Pose::advance(Some(rest), 1, None, start + wait, false);
        let recent = first(Duration::from_millis(2));
        let idle = first(Duration::from_secs(3));
        assert_eq!(recent.head(), idle.head());
        assert_eq!(recent.ink.lag(), idle.ink.lag());
        assert!(recent.head() > 0.);
    }

    #[test]
    fn tiny_shift_settles_as_a_vector_and_reduced_drag_never_requests_a_frame() {
        let start = Instant::now();
        let mut pose = Pose::advance(None, 0, None, start, false);
        pose.shift = [FollowSpring::rest(0.08); 2];
        let moving = Pose::advance(Some(pose), 0, None, start, false);
        assert!(moving.moving(false));
        pose.shift = [FollowSpring::rest(0.06); 2];
        let rest = Pose::advance(Some(pose), 0, None, start, false);
        assert_eq!(rest.shift(), [0.; 2]);
        assert!(!rest.moving(false));

        let drag = scrub::Drag {
            offset: 0.75,
            shift: [2., -1.],
        };
        let held = Pose::advance(Some(moving), 0, Some(drag), start, true);
        assert_eq!(held.head(), 0.75);
        assert_eq!(held.shift(), [0.; 2]);
        assert_eq!(held.ink.lag(), 0.);
        assert!(!held.moving(false));
        let cancelled = Pose::advance(Some(held), 0, None, start, true);
        assert_eq!(cancelled.head(), 0.);
        assert!(!cancelled.moving(false));
    }

    #[test]
    fn finger_moves_both_springs_in_the_current_frame_and_release_keeps_momentum() {
        let start = Instant::now();
        let rest = Pose::advance(None, 0, None, start, false);
        let drag = Some(scrub::Drag {
            offset: 0.5,
            shift: [2., 1.],
        });
        for wait in [Duration::from_millis(16), Duration::from_secs(2)] {
            let at = start + wait;
            let moving = Pose::advance(Some(rest), 0, drag, at, false);
            assert!(moving.head() > 0. && moving.head() < 0.5);
            assert!(moving.ink.lag() < 0. && moving.shift()[0] > 0.);
            let released = Pose::advance(Some(moving), 0, None, at, false);
            assert_eq!(released.head(), moving.head());
            assert_eq!(released.ink.lag(), moving.ink.lag());
            let next = at + Duration::from_millis(8);
            let rebound = Pose::advance(Some(released), 0, None, next, false);
            assert!(rebound.head() > moving.head());
        }
    }

    #[test]
    fn a_tap_rolls_the_capsule_across_the_labels_and_a_new_tap_inherits_its_motion() {
        let start = Instant::now();
        let area = Bounds::new(point(px(0.), px(0.)), size(px(164.), px(36.)));
        let rest = Pose::advance(None, 0, None, start, false);
        let mut pose = rest;
        let mut peak = 0_f32;
        for i in 1..=90 {
            let at = start + Duration::from_secs_f32(i as f32 / 60.);
            pose = Pose::advance(Some(pose), 1, None, at, false);
            peak = peak.max(pose.head());
            if i == 6 {
                let (_, thumb) = pose.geometry(area, 2, false, 1., 0.);
                assert!(thumb.size.width > px(80.) && thumb.size.height < px(32.));
                assert!(pose.ink.lag() < 0.);
                assert!(pose.weight(0) > 0. && pose.weight(1) > 0.);
                let back = Pose::advance(Some(pose), 0, None, at, false);
                assert_eq!(back.head(), pose.head());
                assert_eq!(back.ink.lag(), pose.ink.lag());
                let next = at + Duration::from_millis(8);
                assert!(Pose::advance(Some(back), 0, None, next, false).head() > pose.head());
            }
        }
        assert!(peak > 1.);
        assert_eq!(pose.head(), 1.);
        assert_eq!(pose.ink.lag(), 0.);
        assert!(!pose.moving(false));
    }

    #[test]
    fn two_point_inset_stays_visible_when_the_end_thumb_lifts() {
        let start = Instant::now();
        let area = Bounds::new(point(px(0.), px(0.)), size(px(164.), px(48.)));
        let rest = Pose::advance(None, 0, None, start, false);
        let (base, thumb) = rest.geometry(area, 2, false, 1., 0.);
        assert_eq!(base.size.height, px(36.));
        assert_eq!(thumb.size, size(px(80.), px(32.)));
        assert_eq!(thumb.left(), px(2.));
        let mut feedback = Feedback::default();
        feedback.advance(true, start, false);
        let now = start + Duration::from_millis(920);
        feedback.advance(true, now, false);
        let (stretched, lifted) = rest.geometry(area, 2, false, 1., feedback.lift());
        assert_eq!(lifted.size.width, thumb.size.width * 1.14);
        assert_eq!(lifted.size.height, thumb.size.height * 1.084);
        assert!(stretched.left() < base.left());
        assert_eq!(stretched.left() + px(2.), lifted.left());
        assert!(feedback.advance(false, now, false));
        assert_eq!(feedback.lift(), 1.);
        assert!(!feedback.advance(false, now, true));
        assert_eq!(
            rest.geometry(area, 2, false, 1., feedback.lift()),
            (base, thumb)
        );
    }

    #[test]
    fn text_weights_follow_the_thumb_in_both_layout_directions() {
        let drag = Some(scrub::Drag {
            offset: 0.25,
            shift: [0.; 2],
        });
        let pose = Pose::advance(None, 0, drag, Instant::now(), true);
        assert_eq!(pose.weight(0), 0.75);
        assert_eq!(pose.weight(1), 0.25);
        assert_eq!(pose.weight(2), 0.);
        let area = Bounds::new(point(px(0.), px(0.)), size(px(244.), px(36.)));
        let (_, ltr) = pose.geometry(area, 3, false, 1., 0.);
        let (_, rtl) = pose.geometry(area, 3, true, 1., 0.);
        assert_eq!(ltr.left() + rtl.right(), area.right());
    }
}
