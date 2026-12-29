// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// Adapted from MochiListExtras.kt and MochiMotionTokens.kt for GPUI. Rebuild
// outgoing rows instead of retaining a Compose subtree, and measure in pixels.
use super::*;
use crate::design_system::tokens::{MOTION_FADE_IN, MOTION_FADE_OUT, MOTION_SETTLE};
use gpui_kit::base::ElementExt as _;
use gpui_kit::{InteractiveElement as _, px};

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
    }
}

#[derive(IntoElement)]
pub struct DisclosureBody {
    id: ElementId,
    open: bool,
    content: Option<AnyElement>,
    header: Option<Box<dyn FnOnce(f32) -> Div>>,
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

struct State {
    motion: Cell<Motion>,
    measured: Cell<Option<Pixels>>,
    height: Cell<Option<Spring>>,
}

impl RenderOnce for DisclosureBody {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let now = Instant::now();
        let reduced = cx.reduce_motion();
        let open = self.open;
        let state = window.use_keyed_state(self.id, cx, |_, _| State {
            motion: Cell::new(Motion::rest(open, now)),
            measured: Cell::new(None),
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
        let height = value.measured.get().map(|size| {
            let goal = f32::from(size);
            let track = match value.height.get() {
                Some(old) if !reduced => old.aim(goal, now, MOTION_SETTLE),
                _ => Spring::rest(goal, now),
            };
            value.height.set(Some(track));
            if open && track.moving(now) {
                window.request_animation_frame();
            }
            px(track.position(now).max(0.) * amount)
        });
        if motion.expansion.moving(now)
            || now.saturating_duration_since(motion.fade.start) < motion.fade.duration
        {
            window.request_animation_frame();
        }

        let moving = motion.expansion.moving(now)
            || value.height.get().is_some_and(|track| track.moving(now));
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
            .when(!open || moving, |clip| clip.overflow_hidden())
            .children(self.content.filter(|_| open || alpha > 0.).map(|content| {
                div()
                    .w_full()
                    .flex_shrink_0()
                    .relative()
                    .opacity(alpha)
                    .child(content)
                    .on_prepaint(move |bounds, window, cx| {
                        let size = bounds.size.height;
                        if state.read(cx).measured.replace(Some(size)) != Some(size) {
                            window.request_animation_frame();
                        }
                    })
            }))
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
