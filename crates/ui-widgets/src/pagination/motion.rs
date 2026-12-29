// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// Adapted MochiTabPageTransition.kt's depth fade and velocity handoff to GPUI.
// Only the committed page is live, so a single short slide also covers long jumps.

use super::Pagination;
use crate::design_system::{Slide, Spring, tokens::*};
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
}

impl Content {
    pub(super) fn new(id: ElementId, pager: Pagination, body: Div, span: Pixels) -> Self {
        Self {
            id,
            pager,
            body,
            span,
        }
    }
}

impl RenderOnce for Content {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.with_element_namespace(self.id, |window| {
            window.use_keyed_state("page-turn", cx, |_, _| Cell::<Turn>::default())
        });
        let state = state.read(cx);
        let mut turn = state.get();
        let offset = turn.update(self.pager, Instant::now(), cx.reduce_motion());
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

// Adapted PageControlGeometry.kt, MochiPageControl.kt and MochiTabRow.kt. Transfer
// the highlight between adjacent numbers without shrinking text or its hit area.
// Only the three visible slots use floats, even for very large page numbers.
#[derive(Clone, Copy)]
pub(super) struct Labels {
    position: f32,
    shift: f32,
}

impl Labels {
    pub(super) fn frame(
        id: &'static str,
        pager: Pagination,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let visible = pager.visible();
        let first = visible.start;
        let slot = (pager.current - first) as f32;
        let now = Instant::now();
        let state = window.with_element_namespace(id, |window| {
            window.use_keyed_state("page-labels", cx, |_, _| {
                Cell::new((Turn::default(), Spring::rest(slot, now)))
            })
        });
        let state = state.read(cx);
        let (mut turn, cursor) = state.get();
        let reduce = cx.reduce_motion();
        let cursor = if reduce {
            Spring::rest(slot, now)
        } else {
            cursor.aim(slot, now, MOTION_NORMAL)
        };
        let shift = turn.update(Pagination::new(first, pager.pages), now, reduce);
        state.set((turn, cursor));
        if shift.is_some() || cursor.moving(now) {
            window.request_animation_frame();
        }

        let rtl = LayoutDirection::global(cx).is_rtl();
        Self {
            position: cursor
                .position(now)
                .clamp(0., visible.len().saturating_sub(1) as f32),
            shift: physical(shift.unwrap_or(0.), rtl),
        }
    }

    pub(super) fn amount(self, slot: usize) -> f32 {
        (1. - (self.position - slot as f32).abs()).clamp(0., 1.)
    }

    pub(super) fn digit(self, label: Div) -> Div {
        // Recycling the middle slot changes its number, even when the marker stays put.
        label
            .relative()
            .left(ui_length(SPACE_S1 * self.shift))
            .opacity(depth_alpha(self.shift))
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
    fn mirrored_turns_keep_text_visible_and_split_tint_between_neighbors() {
        for shift in [-1., -0.5, 0., 0.5, 1.] {
            assert_eq!(physical(shift, true), -physical(shift, false));
            assert_eq!(depth_alpha(shift), depth_alpha(-shift));
            assert!((0.76..=1.).contains(&depth_alpha(shift)));
        }
        assert_eq!(depth_alpha(0.), 1.);
        let labels = Labels {
            position: 1.25,
            shift: 0.,
        };
        assert_eq!([0, 1, 2].map(|slot| labels.amount(slot)), [0., 0.75, 0.25]);
    }
}
