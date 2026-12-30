// Copyright 2026, mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// MochiPageControl.kt. The position and press are independent interruptible springs.
// A direct scrub commits both the page and its indicator without a queued page turn.
mod geometry;
mod gesture;

use super::{Pagination, motion};
use crate::design_system::{
    Continuous as _, Curve, MotionPreset, MotionSpring, palette, tokens::*,
};
use crate::feedback::full_text_hint;
use gpui_kit::{
    App, Bounds, Context, Div, ElementId, FocusHandle, InteractiveElement as _, IntoElement,
    Orientation, ParentElement as _, Pixels, RenderOnce, Role, StatefulInteractiveElement as _,
    Styled as _, Window, base::LayoutDirection, canvas, div, fill, point,
    prelude::FluentBuilder as _, px, size,
};
use std::{cell::Cell, rc::Rc, time::Instant};

type Select = Rc<dyn Fn(usize, bool, &mut Window, &mut App)>;

#[derive(Clone, Copy)]
struct Motion {
    count: usize,
    page: MotionSpring,
    press: MotionSpring,
}

impl Motion {
    fn new(pager: Pagination) -> Self {
        Self {
            count: pager.pages,
            page: MotionSpring::rest(pager.current as f32),
            press: MotionSpring::rest(0.),
        }
    }

    fn update(&mut self, pager: Pagination, scrub: bool, direct: bool, now: Instant, reduce: bool) {
        let reset = reduce || self.count != pager.pages;
        self.count = pager.pages;
        // Advance the old trajectory before a new goal replaces it. In a rapid
        // sequence, successive keystrokes can each arrive on a different frame.
        self.page.sample(now, reset);
        self.page.aim(
            pager.current as f32,
            now,
            MotionPreset::Page,
            reset || direct,
        );
        self.press.sample(now, reset);
        let preset = if scrub {
            MotionPreset::PressDown
        } else {
            MotionPreset::Settle
        };
        self.press.aim(f32::from(scrub), now, preset, reset);
    }
}

struct State {
    focus: FocusHandle,
    gesture: gesture::Gesture,
    motion: Rc<Cell<Motion>>,
    jump: Rc<Cell<Option<usize>>>,
}

#[derive(IntoElement)]
pub struct PageControl {
    id: ElementId,
    pager: Pagination,
    motion: Rc<Cell<Motion>>,
    direct: bool,
    focus: FocusHandle,
    gesture: gesture::Gesture,
    select: Select,
    summary: Option<String>,
}

impl Pagination {
    /// Keep this ID stable across turns. The content can have a separate key for reflow.
    pub fn page_control<V: 'static>(
        self,
        id: impl Into<ElementId>,
        window: &mut Window,
        cx: &mut Context<V>,
        turn: impl Fn(&mut V, usize, &mut Window, &mut Context<V>) + 'static,
    ) -> PageControl {
        let id = id.into();
        let state = window.use_keyed_state((id.clone(), "page-control"), cx, |_, cx| State {
            focus: cx.focus_handle().tab_stop(true),
            gesture: gesture::Gesture::default(),
            motion: Rc::new(Cell::new(Motion::new(self))),
            jump: Rc::default(),
        });
        let state = state.read(cx);
        let jump = state.jump.clone();
        // The last move and release can both arrive before the next rendered frame.
        let direct = jump.take() == Some(self.current);
        let mut motion = state.motion.get();
        motion.update(
            self,
            state.gesture.scrubbing() && motion.count == self.pages && window.is_window_active(),
            direct,
            Instant::now(),
            cx.reduce_motion() || !window.is_window_active() || !window.is_visible(),
        );
        state.motion.set(motion);
        let turn = cx.listener(move |view, page: &usize, window, cx| turn(view, *page, window, cx));
        PageControl {
            id,
            pager: self,
            motion: state.motion.clone(),
            direct,
            focus: state.focus.clone(),
            gesture: state.gesture.clone(),
            select: Rc::new(move |page, scrub, window, cx| {
                jump.set(scrub.then_some(page));
                turn(&page, window, cx);
            }),
            summary: None,
        }
    }
}

impl PageControl {
    /// Track the live page while the grid is pulled. On release the same spring
    /// settles the dots toward the committed page, including a cancelled swipe.
    pub fn swipe_content<V: 'static>(
        &self,
        id: impl Into<ElementId>,
        width: f32,
        window: &mut Window,
        cx: &mut Context<V>,
        mut render: impl FnMut(usize, &Window, &Context<V>) -> Div,
    ) -> Div {
        let id = id.into();
        let state = window.use_keyed_state((id.clone(), "swipe"), cx, |_, _| {
            crate::staging::PageSwipe::default()
        });
        let turn = self.select.clone();
        let rtl = LayoutDirection::global(cx).is_rtl();
        let last = self.pager.pages.saturating_sub(1);
        let mirror = move |page: usize| if rtl { last - page } else { page };
        let displayed = self.motion.get().page.value().clamp(0., last as f32);
        let (wrap, preview) = state.read(cx).frame(
            [mirror(self.pager.current), self.pager.pages],
            width,
            if rtl {
                last as f32 - displayed
            } else {
                displayed
            },
            window,
            cx,
            move |page, window, cx| turn(mirror(page), false, window, cx),
        );
        if let Some(position) = preview {
            let mut motion = self.motion.get();
            motion.page = MotionSpring::rest(if rtl {
                last as f32 - position
            } else {
                position
            });
            self.motion.set(motion);
        }
        let position = self.motion.get().page.value().clamp(0., last as f32);
        let mut strip = div().relative().size_full();
        // A shared edge prevents a seam at fractional display scales.
        let offset = window.pixel_snap(px((position.fract()) * width));
        for index in position.floor() as usize..=position.ceil() as usize {
            let start = if index == position as usize {
                -offset
            } else {
                px(width) - offset
            };
            strip = strip.child(
                div()
                    .absolute()
                    .top_0()
                    .left(if rtl { -start } else { start })
                    .size_full()
                    .child(Self::panel(index, render(index, window, cx))),
            );
        }
        wrap(strip)
    }

    // Keep thumbnail and hold state mounted when a long press disables page swipes.
    fn panel(index: usize, body: Div) -> Div {
        div()
            .size_full()
            .child(div().id(("page-panel", index)).size_full().child(body))
    }

    pub fn summary(mut self, summary: String) -> Self {
        self.summary = Some(summary);
        self
    }

    pub fn content<I: Into<ElementId>>(&self, id: I, body: Div) -> impl IntoElement + use<I> {
        let panel = Self::panel(self.pager.current, body);
        motion::Content::new(id.into(), self.pager, panel, SPACE_S4).immediate(self.direct)
    }
}

impl RenderOnce for PageControl {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let total = self.pager.pages;
        if total == 0 {
            return div().into_any_element();
        }
        let number = self.pager.current + 1;
        let label = tr_format!(
            "第 {number} 页，共 {total} 页",
            number = number,
            total = total
        );
        let hint = match self.summary {
            Some(summary) => format!("{label}\n{summary}"),
            None => label.clone(),
        };
        let rtl = LayoutDirection::global(cx).is_rtl();
        let focused = self.focus.is_focused(window)
            && (window.last_input_was_keyboard() || window.is_a11y_active());
        let colors = palette(cx);
        // MochiDefaults.fill uses onSurface with a theme-dependent opacity.
        let fill_alpha = if colors.canvas.l < 0.5 {
            PAGE_TRACK_DARK_ALPHA
        } else {
            PAGE_TRACK_LIGHT_ALPHA
        };
        let motion = self.motion.get();
        let position = motion.page.value();
        let scrub = motion.press.value().max(0.);
        if motion.page.running() || motion.press.running() {
            window.request_animation_frame();
        }
        let scale = 1. + (PAGE_SCRUB_SCALE - 1.) * scrub;
        let width = METRIC_PAGE_PITCH * total.min(PAGE_VISIBLE_DOTS) as f32 + SPACE_S4;
        let track = div()
            .relative()
            .flex_none()
            .w_full()
            .h(ui_length(METRIC_PAGE_TRACK))
            .when(focused, |el| {
                el.border_color(colors.focus_ring)
                    .g2_stroke(Curve::Pill, STROKE_FOCUS)
            })
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        let center = bounds.center();
                        let unit = f32::from(window.rem_size()) / 16. * scale;
                        if scrub > 0. {
                            let rect = centered(
                                center,
                                bounds.size.width * scale,
                                bounds.size.height * scale,
                            );
                            Curve::Pill.paint(
                                rect,
                                colors.text.opacity(fill_alpha * scrub.min(1.)),
                                window,
                            );
                        }
                        for dot in geometry::Geometry::new(position, total).dots(rtl) {
                            let midpoint = point(center.x + px(dot.dx * unit), center.y);
                            let rect =
                                centered(midpoint, px(dot.width * unit), px(dot.height * unit));
                            let alpha =
                                PAGE_INACTIVE_ALPHA + (1. - PAGE_INACTIVE_ALPHA) * dot.amount;
                            let color = colors.text.opacity(alpha);
                            if (rect.size.width - rect.size.height).abs() < px(0.25) {
                                window.paint_quad(
                                    fill(rect, color).corner_radii(rect.size.height / 2.),
                                );
                            } else {
                                Curve::Pill.paint(rect, color, window);
                            }
                        }
                    },
                )
                .size_full(),
            );
        let root = div()
            .id(self.id)
            .relative()
            .role(Role::Slider)
            .aria_label(label.clone())
            .aria_value(label)
            .aria_numeric_value(number as f64)
            .aria_min_numeric_value(1.)
            .aria_max_numeric_value(total as f64)
            .aria_numeric_value_step(1.)
            .aria_orientation(Orientation::Horizontal)
            .flex()
            .flex_none()
            .items_center()
            .cursor_pointer()
            .w(ui_length(width))
            .h(ui_length(METRIC_LIBRARY_PAGER))
            .when(
                !self.gesture.scrubbing() && !window.last_input_was_touch(),
                |el| el.tooltip(full_text_hint(hint)),
            )
            .child(track);
        gesture::bind(
            root,
            self.focus,
            self.pager,
            rtl,
            position,
            scale,
            self.gesture,
            self.select,
            window,
            cx,
        )
        .into_any_element()
    }
}

fn centered(center: gpui_kit::Point<Pixels>, width: Pixels, height: Pixels) -> Bounds<Pixels> {
    Bounds::new(
        point(center.x - width / 2., center.y - height / 2.),
        size(width, height),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn page_control_taps_reverse_continuously_and_drag_jumps_cancel_the_flight() {
        let now = Instant::now();
        let mut state = Motion::new(Pagination::new(0, 10));
        let frame = now + Duration::from_millis(80);
        state.update(Pagination::new(1, 10), false, false, now, false);
        state.update(Pagination::new(1, 10), false, false, frame, false);
        let position = state.page.value();
        let speed = state.page.velocity();
        assert!(position > 0. && position < 1.);
        state.update(Pagination::new(0, 10), false, false, frame, false);
        assert_eq!(position, state.page.value());
        assert_eq!(speed, state.page.velocity());
        state.update(Pagination::new(7, 10), true, true, frame, false);
        assert_eq!(state.page.value(), 7.);
        assert!(!state.page.running());
        let end = frame + Duration::from_secs(2);
        state.update(Pagination::new(7, 10), true, false, end, false);
        assert_eq!(state.press.value(), 1.);
        assert!(!state.press.running());
    }

    #[test]
    fn every_frame_can_change_the_target_without_freezing_the_marker() {
        let now = Instant::now();
        let mut state = Motion::new(Pagination::new(0, 12));
        for i in 1..=8 {
            let at = now + Duration::from_millis(32 * i as u64);
            state.update(Pagination::new(i, 12), false, false, at, false);
        }
        assert!(state.page.value() > 1.);
        assert!(state.page.velocity() > 0.);
        let end = now + Duration::from_secs(2);
        state.update(Pagination::new(8, 12), false, false, end, false);
        assert_eq!(state.page.value(), 8.);
        assert!(!state.page.running());
    }

    #[test]
    fn page_control_reflow_and_reduced_motion_do_not_animate_stale_pages() {
        let now = Instant::now();
        let mut state = Motion::new(Pagination::new(6, 9));
        state.update(Pagination::new(1, 2), false, false, now, false);
        assert_eq!(state.page.value(), 1.);
        assert!(!state.page.running());
        state.update(Pagination::new(0, 2), true, false, now, true);
        assert_eq!(state.page.value(), 0.);
        assert_eq!(state.press.value(), 1.);
        assert!(!state.page.running() && !state.press.running());
    }
}
