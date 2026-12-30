// Copyright 2026, mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// GPUI adaptation of MochiLoadingButton.kt. Business state blocks activation immediately.
// The delay and minimum visibility use elapsed time even when animation is disabled.
mod indicator;

use super::*;
use crate::design_system::{
    content::{
        crossfade,
        placement::{Axis, room},
        text::blur_text_in_place,
    },
    tokens::{MOTION_LOADING_DELAY, MOTION_LOADING_MIN_SHOWN, TextStyle},
};
use gpui_kit::{Div, px};
use indicator::indicator;
use std::time::Instant;

#[derive(Default)]
pub(super) struct Config {
    pub active: bool,
    pub label: Option<SharedString>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Phase {
    Idle,
    Waiting(Instant),
    Visible(Instant),
}

impl Phase {
    fn initial(active: bool, now: Instant) -> Self {
        if active {
            Self::Visible(now)
        } else {
            Self::Idle
        }
    }

    fn update(self, active: bool, now: Instant) -> Self {
        match (self, active) {
            (Self::Idle, true) => Self::Waiting(now),
            (Self::Waiting(_), false) => Self::Idle,
            (Self::Waiting(start), true) if now.duration_since(start) >= MOTION_LOADING_DELAY => {
                Self::Visible(now)
            }
            (Self::Visible(start), false)
                if now.duration_since(start) >= MOTION_LOADING_MIN_SHOWN =>
            {
                Self::Idle
            }
            _ => self,
        }
    }
}

pub(super) struct Frame {
    pub shown: bool,
    pub label: Option<SharedString>,
    pub glyph: Option<(Pixels, bool)>,
}

impl Config {
    pub fn frame(
        self,
        id: &ElementId,
        active: bool,
        glyph: Option<(Pixels, bool)>,
        window: &mut Window,
        cx: &mut App,
    ) -> Frame {
        let now = Instant::now();
        let state = window.use_keyed_state((id.clone(), "loading-phase"), cx, |_, _| {
            Cell::new(Phase::initial(active, now))
        });
        let phase = state.read(cx);
        let next = phase.get().update(active, now);
        phase.set(next);
        let shown = matches!(next, Phase::Visible(_));
        if shown != active {
            window.request_animation_frame();
        }
        Frame {
            shown,
            label: self.label,
            glyph,
        }
    }
}

// Keep the original focus target and action name. A second activation dispatched
// before the caller's busy state has rendered must not start another operation.
pub(super) fn once(handler: ClickHandler, owner: gpui_kit::EntityId) -> ClickHandler {
    let fired = Cell::new(false);
    Rc::new(move |event, window, cx| {
        if !fired.replace(true) {
            handler(event, window, cx);
            cx.notify(owner);
        }
    })
}

pub(super) fn activation(key: &str) -> bool {
    matches!(key, "enter" | "numpadenter" | "space" | "center")
}

pub(super) struct Content<'a> {
    pub idle: AnyElement,
    pub label: &'a SharedString,
    pub style: &'a TextStyle,
    pub scale: f32,
    pub gap: Pixels,
    pub color: Hsla,
    pub offset: gpui_kit::Point<Pixels>,
}

fn centered() -> Div {
    div().flex().items_center().justify_center().min_w_0()
}

fn reserved(
    idle: Pixels,
    busy: Option<Pixels>,
    icon: Pixels,
    spinner: Pixels,
    gap: Pixels,
    line: Pixels,
) -> gpui_kit::Size<Pixels> {
    let width = match busy {
        Some(label) if icon > Pixels::ZERO => idle.max(label) + icon.max(spinner) + gap,
        Some(label) => idle.max(label + spinner + gap),
        None if icon > Pixels::ZERO => (idle + icon + gap).max(spinner),
        None => idle.max(spinner),
    };
    gpui_kit::size(width.ceil(), line.max(icon).max(spinner))
}

impl Frame {
    pub fn render(self, content: Content<'_>, window: &mut Window, cx: &mut App) -> AnyElement {
        let Content {
            idle,
            label,
            style,
            scale,
            gap,
            color,
            offset,
        } = content;
        let (font, line, weight) = style.metrics();
        let rem = window.rem_size();
        let font_px = ui_length(font * scale).to_pixels(rem);
        let density = window.scale_factor();
        let side_px = px((f32::from(font_px) * 1.125 * density).round() / density);
        let side = side_px * (16. / f32::from(rem));
        let mut text = window.text_style();
        text.font_weight = weight;
        let width = |s: &SharedString| {
            let runs = [text.to_run(s.len())];
            window
                .text_system()
                .layout_line(s.clone(), font_px, &runs, None)
                .width
        };
        let glyph_size = self.glyph.map_or(Pixels::ZERO, |(w, _)| w);
        let gap_px = ui_length(gap).to_pixels(rem);
        let icon = ui_length(glyph_size).to_pixels(rem);
        let dimensions = reserved(
            width(label),
            self.label.as_ref().map(width),
            icon,
            side_px,
            gap_px,
            ui_length(line * scale).to_pixels(rem),
        );
        let slot = centered()
            .relative()
            .w(dimensions.width)
            .h(dimensions.height)
            .max_w_full();

        let trailing = self.glyph.is_some_and(|(_, trailing)| trailing);
        let mut idle = Some(idle);
        let mut replace = |window: &mut Window, cx: &mut App| {
            crossfade("loading-face", self.shown, self.shown, window, cx).render(|&shown, _| {
                let face = centered().size_full();
                if shown {
                    face.child(indicator(side, color))
                } else {
                    face.children(idle.take())
                }
            })
        };
        let Some(busy) = &self.label else {
            return slot
                .child(replace(window, cx).absolute().inset_0())
                .into_any_element();
        };

        let current = if self.shown { busy } else { label };
        let text = style
            .apply_scaled(div().min_w_0(), scale)
            .relative()
            .top(ui_length(style.text_offset(current) * scale))
            .child(blur_text_in_place("loading-text", current.clone()));
        let row = centered().absolute().inset_0();
        let row = if self.glyph.is_some() {
            row.gap(gap_px)
                .when(trailing, |el| el.flex_row_reverse())
                .child(replace(window, cx).size(icon.max(side_px)))
        } else {
            let spinner = div()
                .flex()
                .pr(ui_length(gap))
                .child(indicator(side, color));
            row.child(room(
                "indicator-room",
                self.shown,
                Axis::Horizontal,
                spinner,
            ))
        };
        let label = div()
            .relative()
            .min_w_0()
            .left(offset.x)
            .top(offset.y)
            .child(text);
        slot.child(row.child(label)).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn short_tasks_never_show_and_cancellation_resets_the_deadline() {
        let now = Instant::now();
        let start = Phase::initial(false, now).update(true, now);
        assert_eq!(start, Phase::Waiting(now));
        let cancel = now + Duration::from_millis(80);
        let idle = start.update(false, cancel);
        assert_eq!(idle, Phase::Idle);
        let again = idle.update(true, cancel);
        assert_eq!(again.update(true, now + MOTION_LOADING_DELAY), again);
        assert_eq!(
            again.update(false, cancel + MOTION_LOADING_DELAY),
            Phase::Idle
        );
    }

    #[test]
    fn dwell_starts_on_the_first_visible_frame_even_after_a_stall() {
        let now = Instant::now();
        let shown = now + MOTION_LOADING_DELAY + Duration::from_millis(90);
        let deadline = shown + MOTION_LOADING_MIN_SHOWN;
        let pending = Phase::Idle.update(true, now);
        let visible = pending.update(true, shown);
        assert_eq!(visible, Phase::Visible(shown));
        assert_eq!(
            visible.update(false, deadline - Duration::from_millis(1)),
            visible
        );
        assert_eq!(visible.update(false, deadline), Phase::Idle);
    }

    #[test]
    fn work_already_in_progress_and_restarts_during_dwell_stay_visible() {
        let now = Instant::now();
        let visible = Phase::initial(true, now);
        assert_eq!(visible, Phase::Visible(now));
        let holding = visible.update(false, now + MOTION_LOADING_MIN_SHOWN / 3);
        let resumed = holding.update(true, now + MOTION_LOADING_MIN_SHOWN / 2);
        assert_eq!(resumed, visible);
        let later = now + MOTION_LOADING_MIN_SHOWN;
        assert_eq!(resumed.update(true, later), visible);
        assert_eq!(resumed.update(false, later), Phase::Idle);
    }

    #[test]
    fn both_faces_reserve_the_longer_text_and_the_taller_glyph() {
        let slot = |idle, busy: Option<f32>, icon| {
            reserved(px(idle), busy.map(px), px(icon), px(18.), px(8.), px(20.))
        };
        assert_eq!(slot(50., None, 0.).width, px(50.));
        assert_eq!(slot(4., None, 0.).width, px(18.));
        assert_eq!(slot(50., Some(90.), 0.).width, px(116.));
        assert_eq!(slot(90., Some(50.), 0.).width, px(90.));
        assert_eq!(slot(90., Some(50.), 16.).width, px(116.));
        assert_eq!(slot(90., Some(50.), 22.).height, px(22.));
    }

    #[test]
    fn only_activation_keys_are_suppressed() {
        for key in ["enter", "space", "numpadenter", "center"] {
            assert!(activation(key));
        }
        for key in ["tab", "escape", "up", "down"] {
            assert!(!activation(key));
        }
    }
}
