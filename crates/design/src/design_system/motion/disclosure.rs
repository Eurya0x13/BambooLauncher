// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// Adapted from MochiListExtras.kt and MochiMotionTokens.kt for GPUI. Rebuild
// outgoing rows instead of retaining a Compose subtree, and measure in pixels.
use super::*;
use crate::design_system::tokens::{MOTION_FADE_IN, MOTION_FADE_OUT, MOTION_SETTLE};
use gpui_kit::base::ElementExt as _;
use gpui_kit::{InteractiveElement as _, Size, px};

#[derive(Clone, Copy)]
struct Fade {
    start: Instant,
    from: f32,
    to: f32,
    duration: Duration,
}

impl Fade {
    fn rest(open: bool, now: Instant) -> Self {
        let target = f32::from(open);
        Self {
            start: now,
            from: target,
            to: target,
            duration: Duration::ZERO,
        }
    }

    fn aim(self, open: bool, expansion: f32, now: Instant) -> Self {
        if self.to == f32::from(open) {
            return self;
        }

        let mut from = self.sample(now);
        // Reopening after the fade has ended inherits the remaining card height.
        if open && from == 0. {
            from = expansion;
        }
        let ms = if open {
            MOTION_FADE_IN.as_millis() as f32 * (1. - from)
        } else {
            MOTION_FADE_OUT.as_millis() as f32 * from * expansion
        };
        Self {
            start: now,
            from,
            to: f32::from(open),
            duration: Duration::from_millis(ms.round() as u64),
        }
    }

    fn sample(self, now: Instant) -> f32 {
        let elapsed = now.saturating_duration_since(self.start);
        if elapsed >= self.duration {
            return self.to;
        }
        if elapsed.is_zero() {
            return self.from;
        }
        let t = elapsed.as_secs_f32() / self.duration.as_secs_f32();
        // Compose FastOutSlowIn and FastOutLinearIn share both Y control points.
        let x2 = if self.to > 0. { 0.2 } else { 1. };
        self.from + (self.to - self.from) * super::fade_easing(t, x2)
    }
}

#[derive(Clone, Copy)]
struct Motion {
    expansion: Spring,
    fade: Fade,
}

impl Motion {
    fn rest(open: bool, now: Instant) -> Self {
        Self {
            expansion: Spring::rest(f32::from(open), now),
            fade: Fade::rest(open, now),
        }
    }

    fn advance(self, open: bool, available: bool, reduced: bool, now: Instant) -> Self {
        if reduced {
            return Self::rest(open, now);
        }
        let amount = self.expansion.position(now).clamp(0., 1.);
        let fade = if available {
            self.fade.aim(open, amount, now)
        } else {
            Fade::rest(false, now)
        };
        let mounted = open || fade.sample(now) > 0.;
        let expansion = self.expansion.aim(f32::from(mounted), now, MOTION_SETTLE);
        Self { expansion, fade }
    }
}

pub fn disclosure_body(
    id: impl Into<ElementId>,
    content: Option<impl IntoElement>,
) -> DisclosureBody {
    DisclosureBody {
        id: id.into(),
        open: content.is_some(),
        content: content.map(IntoElement::into_any_element),
        header: None,
        reflow: false,
    }
}

/// Animate the occupied height of an always-mounted group. Its children keep
/// their natural layout and the next sibling follows the same measured edge.
pub fn resize_content(id: impl Into<ElementId>, body: impl IntoElement) -> impl IntoElement {
    DisclosureBody {
        reflow: true,
        ..disclosure_body(id, Some(body))
    }
}

#[derive(IntoElement)]
pub struct DisclosureBody {
    id: ElementId,
    open: bool,
    content: Option<AnyElement>,
    header: Option<Box<dyn FnOnce(f32) -> Div>>,
    reflow: bool,
}

impl DisclosureBody {
    /// Supply an outgoing body for the fade even after the toggle has closed.
    pub fn expanded(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    /// Let the leading row follow the same geometry as the clipping region.
    pub fn header(mut self, header: impl FnOnce(f32) -> Div + 'static) -> Self {
        self.header = Some(Box::new(header));
        self
    }
}

// MochiAnimateHeight.kt (8cecc3d1): ignore initial text measurements and reflow.
// This is the initial measurement window, independent of the expansion duration.
const INITIAL_LAYOUT: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, PartialEq)]
struct Layout {
    viewport: Pixels,
    rem: Pixels,
    scale: f32,
    reflow: bool,
}

#[derive(Clone, Copy)]
struct Height {
    born: Instant,
    layout: Layout,
    width: Pixels,
    track: MotionSpring,
    nested: bool,
}

impl Height {
    fn natural(self, layout: Layout, now: Instant, reduced: bool) -> bool {
        reduced
            || self.layout != layout
            || self.nested
            || (!layout.reflow && now.saturating_duration_since(self.born) < INITIAL_LAYOUT)
    }

    fn measure(
        old: Option<Self>,
        size: Size<Pixels>,
        layout: Layout,
        now: Instant,
        nested: bool,
        snap: bool,
    ) -> Self {
        let goal = f32::from(size.height);
        let mut track = MotionSpring::rest(goal);
        if let Some(old) = old
            && !nested
            && !old.natural(layout, now, snap)
            && old.width == size.width
        {
            track = old.track;
            if track.target() != goal {
                track.aim(goal, now, MotionPreset::SettlePx, false);
            }
        }
        Self {
            born: old.map_or(now, |value| value.born),
            layout,
            width: size.width,
            track,
            nested,
        }
    }
}

// GPUI prepaints children in order. Read this serial on both sides of the
// content so only an animating descendant can suppress the second spring.
// No retained references or stack to clear when a subtree is unmounted.
thread_local! {
    static HEIGHT_CHANGES: Cell<u64> = const { Cell::new(0) };
}

struct State {
    motion: Cell<Motion>,
    before_children: Cell<u64>,
    height: Cell<Option<Height>>,
}

impl RenderOnce for DisclosureBody {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let now = Instant::now();
        let reduced = cx.reduce_motion()
            || window.is_a11y_active()
            || !window.is_window_active()
            || !window.is_visible();
        let layout = Layout {
            viewport: window.viewport_size().width,
            rem: window.rem_size(),
            scale: window.scale_factor(),
            reflow: self.reflow,
        };
        let open = self.open;
        let state = window.use_keyed_state(self.id, cx, |_, _| State {
            motion: Cell::new(Motion::rest(open, now)),
            before_children: Cell::new(0),
            height: Cell::new(None),
        });
        let value = state.read(cx);
        let motion = value
            .motion
            .get()
            .advance(open, self.content.is_some(), reduced, now);
        value.motion.set(motion);

        let amount = motion.expansion.position(now).clamp(0., 1.);
        let alpha = motion.fade.sample(now);
        let expanding = motion.expansion.moving(now);
        if !open && !expanding && alpha == 0. {
            value.height.set(None);
        }
        let mut moving = expanding;
        let height = value.height.get().and_then(|mut height| {
            // Natural layout can rewrap in the current frame, before prepaint
            // reports the new height. Keep the clip for the toggle itself.
            if open && !expanding && height.natural(layout, now, reduced) {
                return None;
            }
            let size = height.track.sample(now, reduced);
            moving |= height.track.running();
            value.height.set(Some(height));
            Some(px(size.max(0.) * amount))
        });
        if moving || now.saturating_duration_since(motion.fade.start) < motion.fade.duration {
            window.request_animation_frame();
        }

        let enter = state.clone();
        let clip = div()
            .relative()
            .flex()
            .flex_col()
            .w_full()
            .flex_none()
            .when_some(
                height.or_else(|| (!open || moving).then_some(Pixels::ZERO)),
                |clip, size| clip.h(size),
            )
            // The new natural size becomes known only in prepaint. Avoid a
            // single frame of overflow into the following section before then.
            .when(!open || moving || self.reflow, |clip| {
                clip.overflow_hidden()
            })
            .children(self.content.filter(|_| open || alpha > 0.).map(|content| {
                div()
                    .w_full()
                    .flex_shrink_0()
                    .relative()
                    .opacity(alpha)
                    .on_prepaint(move |_, _, cx| {
                        enter.read(cx).before_children.set(HEIGHT_CHANGES.get());
                    })
                    .child(content)
                    .on_prepaint(move |bounds, window, cx| {
                        let value = state.read(cx);
                        let nested = value.before_children.get() != HEIGHT_CHANGES.get();
                        let measured = Height::measure(
                            value.height.get(),
                            bounds.size,
                            layout,
                            now,
                            nested,
                            reduced,
                        );
                        value.height.set(Some(measured));
                        if !moving
                            && (measured.track.running()
                                || height.is_some_and(|h| h != bounds.size.height * amount))
                        {
                            window.request_animation_frame();
                        }
                    })
            }))
            .when(moving, |clip| {
                clip.on_prepaint(|_, _, _| {
                    HEIGHT_CHANGES.set(HEIGHT_CHANGES.get().wrapping_add(1));
                })
            })
            .when(!open && alpha > 0., |clip| {
                clip.child(div().absolute().inset_0().block_mouse_except_scroll())
            });

        div()
            .flex()
            .flex_col()
            .w_full()
            .flex_none()
            .children(self.header.map(|header| header(amount)))
            .child(clip)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout() -> Layout {
        Layout {
            viewport: px(740.),
            rem: px(16.),
            scale: 1.,
            reflow: false,
        }
    }

    #[test]
    fn a_user_change_after_the_first_measurement_can_reverse_before_settling() {
        let now = Instant::now();
        let layout = Layout {
            reflow: true,
            ..layout()
        };
        let size = |h| gpui_kit::size(px(480.), px(h));
        let first = Height::measure(None, size(80.), layout, now, false, false);
        assert!(!first.track.running());
        let mut taller = Height::measure(Some(first), size(150.), layout, now, false, false);
        let back = now + Duration::from_millis(72);
        let h = taller.track.sample(back, false);
        assert!(h > 80. && h < 150.);
        let mut shorter = Height::measure(Some(taller), size(80.), layout, back, false, false);
        assert_eq!(shorter.track.value(), h);
        assert_eq!(shorter.track.velocity(), taller.track.velocity());
        assert_eq!(
            shorter.track.sample(back + Duration::from_secs(1), false),
            80.
        );
        assert!(!shorter.track.running());
    }

    #[test]
    fn initial_measurements_and_reflow_snap_to_the_latest_height() {
        let start = Instant::now();
        let initial = Height::measure(
            None,
            gpui_kit::size(px(600.), px(80.)),
            layout(),
            start,
            false,
            false,
        );
        let early = start + INITIAL_LAYOUT / 2;
        let size = gpui_kit::size(px(600.), px(100.));
        let settled = Height::measure(Some(initial), size, layout(), early, false, false);
        assert_eq!(settled.track.value(), 100.);
        assert!(!settled.track.running());

        let at = start + INITIAL_LAYOUT;
        for (width, next, reduced, nested) in [
            (320., layout(), false, false),
            (
                600.,
                Layout {
                    viewport: px(460.),
                    ..layout()
                },
                false,
                false,
            ),
            (
                600.,
                Layout {
                    rem: px(20.),
                    ..layout()
                },
                false,
                false,
            ),
            (
                600.,
                Layout {
                    scale: 2.,
                    ..layout()
                },
                false,
                false,
            ),
            (600., layout(), true, false),
            (600., layout(), false, true),
        ] {
            let change = gpui_kit::size(px(width), px(180.));
            let height = Height::measure(Some(settled), change, next, at, nested, reduced);
            assert_eq!(height.track.value(), 180.);
            assert_eq!(height.track.velocity(), 0.);
            assert!(!height.track.running());
            assert_eq!(height.natural(next, at, false), nested);
        }
    }

    #[test]
    fn same_width_retargets_in_flight_and_nested_motion_hands_back_the_final_size() {
        let start = Instant::now();
        let size = |h| gpui_kit::size(px(320.), px(h));
        let initial = Height::measure(None, size(80.), layout(), start, false, false);
        let at = start + INITIAL_LAYOUT;
        let mut height = Height::measure(Some(initial), size(160.), layout(), at, false, false);
        let turn = at + Duration::from_millis(50);
        let shown = height.track.sample(turn, false);
        assert!((80. ..160.).contains(&shown));
        let velocity = height.track.velocity();
        assert!(velocity > 0.);
        let reversed = Height::measure(Some(height), size(60.), layout(), turn, false, false);
        assert_eq!(reversed.track.target(), 60.);
        assert_eq!(reversed.track.value(), shown);
        assert_eq!(reversed.track.velocity(), velocity);

        let held = Height::measure(Some(reversed), size(120.), layout(), turn, true, false);
        assert_eq!(held.track.value(), 120.);
        assert!(!held.track.running());
        let end = Height::measure(Some(held), size(140.), layout(), turn, false, false);
        assert_eq!(end.track.value(), 140.);
        assert!(!end.track.running());
        assert!(!end.natural(layout(), turn, false));
    }

    #[test]
    fn fade_precedes_collapse_and_reopening_uses_remaining_height() {
        let start = Instant::now();
        let close = Motion::rest(true, start).advance(false, true, false, start);
        let halfway = start + MOTION_FADE_OUT / 2;
        assert_eq!(close.expansion.position(halfway), 1.);
        assert!((0. ..1.).contains(&close.fade.sample(halfway)));

        let faded = start + MOTION_FADE_OUT;
        let close = close.advance(false, true, false, faded);
        let reopen = faded + MOTION_SETTLE / 4;
        let extent = close.expansion.position(reopen);
        assert!((0. ..1.).contains(&extent));
        let next = close.advance(true, true, false, reopen);
        assert_eq!(next.expansion.position(reopen), extent);
        assert_eq!(next.fade.sample(reopen), extent);
        assert!(next.fade.duration < MOTION_FADE_IN);
        assert_eq!(next.expansion.position(reopen + MOTION_SETTLE), 1.);
    }

    #[test]
    fn reversing_mid_fade_does_not_restart_the_whole_transition() {
        let start = Instant::now();
        let opening = Motion::rest(false, start).advance(true, true, false, start);
        let reverse = start + MOTION_FADE_IN / 3;
        let closing = opening.advance(false, true, false, reverse);
        assert_eq!(opening.fade.sample(reverse), closing.fade.sample(reverse));
        assert!(closing.fade.duration < MOTION_FADE_OUT);
        assert_eq!(
            opening.expansion.position(reverse),
            closing.expansion.position(reverse)
        );
    }

    #[test]
    fn reduced_motion_snaps_height_and_alpha_in_both_directions() {
        let now = Instant::now();
        for open in [false, true] {
            let next = Motion::rest(!open, now).advance(open, true, true, now);
            assert!(!next.expansion.moving(now));
            assert_eq!(next.expansion.position(now), f32::from(open));
            assert_eq!(next.fade.sample(now), f32::from(open));
        }
    }

    #[test]
    fn notifications_reveal_after_the_launch_and_keep_bounded_alpha() {
        assert_eq!(popup_opacity(0.15), 0.);
        assert!((0. ..1.).contains(&popup_opacity(0.5)));
        assert_eq!(popup_opacity(1.), 1.);
        assert_eq!(popup_opacity(1.01), 1.);
    }
}
