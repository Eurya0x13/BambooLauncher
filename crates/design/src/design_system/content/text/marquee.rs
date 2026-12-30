// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
//! Single-pass reading motion from MochiMarqueeText.kt and MochiMarqueeTextDefaults.kt.
use super::*;
use crate::design_system::{
    LayoutDirection,
    tokens::{METRIC_MARQUEE_VELOCITY, MOTION_MARQUEE_PAUSE, SPACE_S3, ui_length},
};
use gpui_kit::{Bounds, Hsla, Role, ShapedLine, Task};
use std::time::Duration;

/// Give a long title one round trip in a width-constrained slot. The owner supplies
/// a stable ID so that progress updates don't restart the same title.
pub fn marquee_text(id: impl Into<ElementId>, text: impl Into<SharedString>) -> impl IntoElement {
    let text = text.into();
    let text = if text.contains(['\r', '\n']) {
        text.replace("\r\n", " ").replace(['\r', '\n'], " ").into()
    } else {
        text
    };
    Marquee {
        id: id.into(),
        text,
    }
}

#[derive(IntoElement)]
struct Marquee {
    id: ElementId,
    text: SharedString,
}

#[derive(Default)]
struct Motion {
    position: Pixels,
    returning: bool,
    done: bool,
    pause: Duration,
    last: Option<Instant>,
}

impl Motion {
    fn new() -> Self {
        Self {
            pause: MOTION_MARQUEE_PAUSE,
            ..Default::default()
        }
    }

    fn advance(&mut self, end: Pixels, speed: Pixels, now: Instant, active: bool) {
        if self.done {
            return;
        }
        if end <= Pixels::ZERO {
            *self = Self::new();
            return;
        }
        self.position = self.position.min(end);
        if !active {
            self.last = None;
            return;
        }
        let Some(last) = self.last.replace(now) else {
            return;
        };
        let elapsed = now.saturating_duration_since(last);
        let distance = speed * elapsed.saturating_sub(self.pause).as_secs_f32();
        self.pause = self.pause.saturating_sub(elapsed);
        if self.returning {
            self.position = (self.position - distance).max(Pixels::ZERO);
            self.done = self.position == Pixels::ZERO;
        } else {
            self.position = (self.position + distance).min(end);
            if self.position == end {
                self.returning = true;
                self.pause = MOTION_MARQUEE_PAUSE;
            }
        }
    }
}

struct State {
    text: SharedString,
    motion: Motion,
    wake: Option<Task<()>>,
}

impl State {
    fn new(text: SharedString) -> Self {
        Self {
            text,
            motion: Motion::new(),
            wake: None,
        }
    }

    fn retarget(&mut self, text: SharedString) {
        if self.text != text {
            *self = Self::new(text);
        }
    }

    fn schedule(&mut self, window: &Window, cx: &App) {
        if self.motion.done || self.motion.last.is_none() {
            self.wake = None;
        } else if self.motion.pause.is_zero() {
            self.wake = None;
            window.request_animation_frame();
        } else if self.wake.is_none() {
            // Nothing moves during the two reading pauses.
            let wait = self.motion.pause;
            let view = window.current_view();
            self.wake = Some(window.spawn(cx, async move |cx| {
                cx.background_executor().timer(wait).await;
                let _ = cx.update(|_, cx| cx.notify(view));
            }));
        }
    }
}

impl RenderOnce for Marquee {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let text = self.text;
        let height = window.line_height();
        let root = div()
            .id(self.id)
            .role(Role::Label)
            .aria_label(text.clone())
            .min_w_0()
            .w_full()
            .h(height)
            .overflow_hidden();
        if cx.reduce_motion() || window.is_a11y_active() {
            return root.truncate().child(text);
        }
        let rtl = LayoutDirection::global(cx).is_rtl();
        root.child(
            canvas(
                move |bounds, window, cx| {
                    let style = window.text_style();
                    let rem = window.rem_size();
                    let size = style.font_size.to_pixels(rem);
                    let line = window.text_system().shape_line(
                        text.clone(),
                        size,
                        &[style.to_run(text.len())],
                        None,
                    );
                    let end = (line.width - bounds.size.width).max(Pixels::ZERO);
                    let visible = bounds.intersect(&window.content_mask().bounds);
                    let active = window.is_window_active()
                        && visible.size.width > Pixels::ZERO
                        && visible.size.height > Pixels::ZERO;
                    let state = window.use_keyed_state("marquee", cx, |_, _| {
                        RefCell::new(State::new(text.clone()))
                    });
                    let mut state = state.read(cx).borrow_mut();
                    state.retarget(text);
                    let speed = ui_length(METRIC_MARQUEE_VELOCITY).to_pixels(rem);
                    state.motion.advance(end, speed, Instant::now(), active);
                    state.schedule(window, cx);
                    let offset = state.motion.position;
                    (line, style, if rtl { end - offset } else { offset })
                },
                |bounds, (line, style, offset), window, cx| {
                    if line.width <= bounds.size.width {
                        let _ = line.paint(
                            bounds.origin,
                            bounds.size.height,
                            style.text_align,
                            Some(bounds.size.width),
                            window,
                            cx,
                        );
                    } else {
                        paint_overflow(&line, bounds, offset, style.color, window);
                    }
                },
            )
            .size_full(),
        )
    }
}

// Fade only the clipped ends. Use the shaped glyph positions and narrow content
// masks so transparent surfaces need neither a background color nor a second layout.
fn paint_overflow(
    line: &ShapedLine,
    bounds: Bounds<Pixels>,
    offset: Pixels,
    color: Hsla,
    window: &mut Window,
) {
    let baseline = bounds.center().y + (line.ascent - line.descent) * 0.5;
    let fade = ui_length(SPACE_S3)
        .to_pixels(window.rem_size())
        .min(bounds.size.width * 0.5);
    let left = fade.min(offset);
    let right = fade.min((line.width - bounds.size.width - offset).max(Pixels::ZERO));
    let lo = bounds.left() + left;
    let hi = bounds.right() - right;
    for run in &line.runs {
        let font_bounds = window
            .text_system()
            .bounding_box(run.font_id, line.font_size);
        for glyph in &run.glyphs {
            let origin = point(bounds.left() - offset, baseline) + glyph.position;
            let start = origin.x + font_bounds.left();
            let end = origin.x + font_bounds.right();
            if end <= bounds.left() || start >= bounds.right() {
                continue;
            }
            if glyph.is_emoji {
                let _ = window.paint_emoji(origin, run.font_id, glyph.id, line.font_size);
                continue;
            }
            let draw = |window: &mut Window, alpha| {
                let _ = window.paint_glyph(
                    origin,
                    run.font_id,
                    glyph.id,
                    line.font_size,
                    color.opacity(alpha),
                );
            };
            if start >= lo && end <= hi {
                draw(window, 1.);
                continue;
            }
            let strip = |window: &mut Window, x: Pixels, width: Pixels, alpha: f32| {
                if width <= Pixels::ZERO || x >= end || x + width <= start {
                    return;
                }
                let mut clip = bounds;
                clip.origin.x = x;
                clip.size.width = width;
                window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
                    draw(window, alpha)
                });
            };
            strip(window, lo, hi - lo, 1.);
            for i in 0..8 {
                let t = i as f32 / 8.;
                let alpha = t + 0.5 / 8.;
                strip(window, bounds.left() + left * t, left / 8., alpha);
                strip(
                    window,
                    bounds.right() - right * (t + 1. / 8.),
                    right / 8.,
                    alpha,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_pass_pauses_at_both_ends_and_stays_finished_after_resize() {
        let mut motion = Motion::new();
        let start = Instant::now();
        let second = Duration::from_secs(1);
        let speed = METRIC_MARQUEE_VELOCITY;
        motion.advance(speed, speed, start, true);
        let depart = start + MOTION_MARQUEE_PAUSE;
        motion.advance(speed, speed, depart, true);
        assert_eq!(motion.position, Pixels::ZERO);
        motion.advance(speed, speed, depart + second, true);
        assert!(motion.returning);
        assert_eq!(motion.position, speed);
        let back = depart + second + MOTION_MARQUEE_PAUSE;
        motion.advance(speed, speed, back, true);
        assert_eq!(motion.position, speed);
        motion.advance(speed * 2., speed, back + second / 2, true);
        assert_eq!(motion.position, speed * 0.5);
        motion.advance(speed * 2., speed, back + second, true);
        assert!(motion.done);
        motion.advance(speed * 3., speed, back + second * 4, true);
        assert_eq!(motion.position, Pixels::ZERO);
    }

    #[test]
    fn only_replacing_the_title_starts_a_fresh_pass() {
        let mut state = State::new("Archive".into());
        state.motion.position = METRIC_MARQUEE_VELOCITY;
        state.motion.returning = true;
        state.retarget("Archive".into());
        assert!(state.motion.returning);
        assert_eq!(state.motion.position, METRIC_MARQUEE_VELOCITY);

        state.retarget("New archive".into());
        assert!(!state.motion.returning);
        assert_eq!(state.motion.position, Pixels::ZERO);
        assert_eq!(state.motion.pause, MOTION_MARQUEE_PAUSE);
    }

    #[test]
    fn fitting_text_and_background_time_do_not_advance_the_reading() {
        let mut motion = Motion::new();
        let start = Instant::now();
        let speed = METRIC_MARQUEE_VELOCITY;
        motion.advance(Pixels::ZERO, speed, start, true);
        assert_eq!(motion.last, None);
        let resume = start + Duration::from_secs(20);
        motion.advance(speed, speed, resume, true);
        motion.advance(speed, speed, resume + MOTION_MARQUEE_PAUSE, true);
        let later = resume + MOTION_MARQUEE_PAUSE + Duration::from_millis(250);
        motion.advance(speed, speed, later, true);
        assert_eq!(motion.position, speed * 0.25);
        motion.advance(speed, speed, later, false);
        motion.advance(speed, speed, later + Duration::from_secs(60), true);
        assert_eq!(motion.position, speed * 0.25);
    }
}
