// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// Adapted MochiTabPageTransition.kt's depth fade and velocity handoff to GPUI.
// Only the committed page is live, so a single short slide also covers long jumps.

use super::Pagination;
use crate::design_system::{Slide, tokens::*};
use gpui_kit::{
    App, Div, ElementId, IntoElement, Pixels, RenderOnce, Styled as _, Window,
    base::LayoutDirection, px,
};
use std::{cell::Cell, time::Instant};

#[derive(Clone, Copy, Default)]
struct Turn {
    page: Option<usize>,
    slide: Option<Slide>,
}

impl Turn {
    fn update(&mut self, pager: Pagination, now: Instant, reduce: bool) -> Option<f32> {
        if pager.pages == 0 {
            self.slide = None;
            return None;
        }

        let current = pager.current;
        let previous = self.page.replace(current);
        if reduce {
            self.slide = None;
        } else if let Some(old) = previous
            && old != current
        {
            let sign = if current > old { 1. } else { -1. };
            self.slide = Some(Slide::start(self.slide, px(sign), now));
        }

        let offset = self.slide?.sample(now);
        if offset.is_none() {
            self.slide = None;
        }
        offset.map(f32::from)
    }
}

fn depth_alpha(offset: f32) -> f32 {
    const FADE_START: f32 = 0.35;
    // The previous page isn't behind us. Keep the new rows readable from the first frame.
    const FLOOR: f32 = 0.76;
    let t = ((1. - offset.abs() - FADE_START) / (1. - FADE_START)).clamp(0., 1.);
    FLOOR + (1. - FLOOR) * t * t * (3. - 2. * t)
}

fn physical(offset: f32, rtl: bool) -> f32 {
    if rtl { -offset } else { offset }
}

#[derive(IntoElement)]
pub(super) struct Content {
    id: ElementId,
    pager: Pagination,
    body: Div,
    span: Pixels,
    immediate: bool,
}

impl Content {
    pub(super) fn new(id: ElementId, pager: Pagination, body: Div, span: Pixels) -> Self {
        Self {
            id,
            pager,
            body,
            span,
            immediate: false,
        }
    }

    pub(super) fn immediate(mut self, immediate: bool) -> Self {
        self.immediate = immediate;
        self
    }
}

impl RenderOnce for Content {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.with_element_namespace(self.id, |window| {
            window.use_keyed_state("page-turn", cx, |_, _| Cell::<Turn>::default())
        });
        let state = state.read(cx);
        let mut turn = state.get();
        let offset = turn.update(
            self.pager,
            Instant::now(),
            self.immediate || cx.reduce_motion(),
        );
        state.set(turn);

        let Some(offset) = offset else {
            return self.body;
        };
        let rtl = LayoutDirection::global(cx).is_rtl();
        window.request_animation_frame();
        self.body
            .relative()
            .left(ui_length(self.span * physical(offset, rtl)))
            .opacity(depth_alpha(offset))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loading_retains_the_committed_index_without_animating_placeholder_rows() {
        let now = Instant::now();
        let mut turn = Turn::default();
        let mut frame = |index, count| turn.update(Pagination::new(index, count), now, false);
        assert_eq!(frame(0, 0), None);
        assert_eq!(frame(5, 8), None);
        assert_eq!(frame(0, 0), None);
        assert_eq!(frame(5, 8), None);
        assert_eq!(frame(0, 0), None);
        assert_eq!(frame(4, 8), Some(-1.));
        assert_eq!(frame(0, 0), None);
        assert_eq!(frame(6, 8), Some(1.));
    }

    #[test]
    fn interrupted_turn_resumes_at_the_previous_pose_then_settles() {
        let now = Instant::now();
        let mid = now + MOTION_NORMAL / 4;
        let mut turn = Turn::default();
        let first = Pagination::new(0, 8);
        let last = Pagination::new(7, 8);
        assert_eq!(turn.update(first, now, false), None);
        assert_eq!(turn.update(last, now, false), Some(1.));
        let before = turn.update(last, mid, false).unwrap();
        assert!(before > 0. && before < 1.);
        assert_eq!(turn.update(first, mid, false), Some(before));
        assert!(turn.update(first, mid + MOTION_NORMAL / 2, false).unwrap() < 0.);
        assert_eq!(turn.update(first, mid + MOTION_NORMAL, false), None);
        assert!(turn.slide.is_none());
    }

    #[test]
    fn reducing_motion_during_a_jump_cancels_future_frames() {
        let now = Instant::now();
        let mut turn = Turn::default();
        let last = Pagination::new(usize::MAX, usize::MAX);
        assert_eq!(turn.update(Pagination::new(0, 1), now, false), None);
        assert_eq!(turn.update(last, now, false), Some(1.));
        assert_eq!(turn.update(last, now, true), None);
        assert_eq!(turn.update(last, now, false), None);
        assert_eq!(turn.update(Pagination::new(0, 1), now, true), None);
    }

    #[test]
    fn mirrored_turns_keep_text_visible() {
        for shift in [-1., -0.5, 0., 0.5, 1.] {
            assert_eq!(physical(shift, true), -physical(shift, false));
            assert_eq!(depth_alpha(shift), depth_alpha(-shift));
            assert!((0.76..=1.).contains(&depth_alpha(shift)));
        }
        assert_eq!(depth_alpha(0.), 1.);
    }

    #[test]
    fn scrubbing_cancels_the_previous_slide_without_replaying_on_release() {
        let now = Instant::now();
        let mut turn = Turn::default();
        for (index, direct, animated) in [
            (0, false, false),
            (1, false, true),
            (2, true, false),
            (5, true, false),
            (5, false, false),
            (4, false, true),
        ] {
            let offset = turn.update(Pagination::new(index, 6), now, direct);
            assert_eq!(offset.is_some(), animated);
        }
    }
}
