// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
//! MochiToastState, MochiToastHost and ToastTimeout adapted to a GPUI entity.
mod motion;

use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

use super::{
    Continuous as _, Curve, IconName, StatusTone,
    content::{icons, text::blur_text_in_place},
    motion::lost_mouse_press,
    palette,
    tokens::*,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, ClickEvent, Context, HitboxBehavior, InteractiveElement as _, IntoElement, MouseButton,
    MouseDownEvent, MouseExitEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _, Render, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Task, TouchPhase, TruncateFrom,
    Window, canvas, component::tooltip::Tooltip, div, px,
};
use motion::Motion;

struct Message {
    id: u64,
    text: SharedString,
    tone: StatusTone,
}

#[derive(Default)]
struct Queue {
    sequence: u64,
    messages: VecDeque<Message>,
}

impl Queue {
    fn push(&mut self, text: SharedString, tone: StatusTone, immediate: bool) -> bool {
        if immediate {
            self.messages.pop_front();
        } else if let Some(last) = self.messages.back()
            && last.text == text
            && last.tone == tone
        {
            return false;
        }
        self.sequence += 1;
        let message = Message {
            id: self.sequence,
            text,
            tone,
        };
        if immediate {
            self.messages.push_front(message);
        } else {
            self.messages.push_back(message);
        }
        immediate || self.messages.len() == 1
    }

    fn current(&self, id: u64) -> bool {
        self.messages.front().is_some_and(|m| m.id == id)
    }

    fn finish(&mut self, id: u64) -> bool {
        if !self.current(id) {
            return false;
        }
        self.messages.pop_front();
        true
    }
}

#[derive(Default)]
pub struct ToastHost {
    queue: Queue,
    motion: Motion,
    remaining: Duration,
    timer: Option<(Instant, Task<()>)>,
}

impl ToastHost {
    /// Replace only the current toast. Pending messages keep their relative order.
    pub fn show(
        &mut self,
        text: impl Into<SharedString>,
        tone: StatusTone,
        cx: &mut Context<Self>,
    ) {
        self.queue.push(text.into(), tone, true);
        self.present(cx);
    }

    pub fn enqueue(
        &mut self,
        text: impl Into<SharedString>,
        tone: StatusTone,
        cx: &mut Context<Self>,
    ) {
        let replacing = self.motion.closing();
        if self.queue.push(text.into(), tone, replacing) {
            self.present(cx);
        }
    }

    fn present(&mut self, cx: &mut Context<Self>) {
        self.timer = None;
        self.remaining = MOTION_TOAST_VISIBLE;
        self.motion.replace();
        cx.notify();
    }

    fn dismiss(&mut self, id: u64, cx: &mut Context<Self>) {
        if !self.queue.current(id) || self.motion.closing() {
            return;
        }
        self.timer = None;
        if self.queue.messages.len() > 1 {
            self.queue.finish(id);
            self.present(cx);
        } else {
            self.motion.exit(Instant::now());
            cx.notify();
        }
    }

    fn start_timeout(&mut self, id: u64, cx: &mut Context<Self>) {
        if self.timer.is_some() || self.motion.held() {
            return;
        }
        let remaining = self.remaining;
        let task = cx.spawn(async move |view, cx| {
            cx.background_executor().timer(remaining).await;
            let _ = view.update(cx, |view, cx| {
                if !view.motion.held() {
                    view.dismiss(id, cx);
                }
            });
        });
        self.timer = Some((Instant::now(), task));
    }

    fn input(&mut self, id: u64, phase: TouchPhase, y: f32, slop: f32, cx: &mut Context<Self>) {
        if !self.queue.current(id) || self.motion.closing() {
            return;
        }
        let now = Instant::now();
        if phase == TouchPhase::Started {
            if let Some((start, _)) = self.timer.take() {
                self.remaining = resumed(self.remaining, now.duration_since(start));
            }
            self.motion.press(y, now);
        } else if self.motion.held() {
            let height = logical::SPACE_S12;
            self.motion.track(y, now, slop, height, cx.reduce_motion());
            if matches!(phase, TouchPhase::Cancelled | TouchPhase::Ended)
                && self.motion.release(phase == TouchPhase::Cancelled, height)
            {
                self.dismiss(id, cx);
                return;
            }
        } else {
            return;
        }
        cx.notify();
    }
}

fn resumed(left: Duration, elapsed: Duration) -> Duration {
    left.saturating_sub(elapsed).max(MOTION_TOAST_RESUME)
}

fn input_layer(id: u64, cx: &Context<ToastHost>) -> impl IntoElement + use<> {
    let host = cx.weak_entity();
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |_, area, window, _| {
            let unit = f32::from(window.rem_size()) / 16.;
            let slop = f32::from(super::gesture_tuning(window).touch_slop) / unit;
            let touch = host.clone();
            let send = move |phase, y: gpui_kit::Pixels, cx: &mut App| {
                let _ = host.update(cx, |host, cx| {
                    host.input(id, phase, f32::from(y) / unit, slop, cx)
                });
            };
            let start = send.clone();
            let mouse = area.clone();
            window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
                if phase.bubble()
                    && mouse.is_hovered(window)
                    && e.button == MouseButton::Left
                    && !window.last_input_was_touch()
                {
                    start(TouchPhase::Started, e.position.y, cx);
                    cx.stop_propagation();
                }
            });
            let drag = send.clone();
            window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                if phase.capture() && !window.last_input_was_touch() {
                    let state = if e.pressed_button == Some(MouseButton::Left) {
                        TouchPhase::Moved
                    } else {
                        TouchPhase::Cancelled
                    };
                    drag(state, e.position.y, cx);
                }
            });
            let release = send.clone();
            window.on_mouse_event(move |e: &MouseUpEvent, phase, window, cx| {
                if phase.capture()
                    && !window.last_input_was_touch()
                    && e.button == MouseButton::Left
                {
                    release(TouchPhase::Ended, e.position.y, cx);
                }
            });
            let cancel = send.clone();
            window.on_mouse_event(move |e: &MouseExitEvent, phase, _, cx| {
                if phase.capture() && lost_mouse_press(e) {
                    cancel(TouchPhase::Cancelled, e.position.y, cx);
                }
            });
            crate::design_system::AxisDrag::Vertical.observe(area, window, move |e, window, cx| {
                let mut phase = e.phase;
                if phase != TouchPhase::Started {
                    let Some(view) = touch.upgrade() else {
                        return false;
                    };
                    let motion = &view.read(cx).motion;
                    if !motion.held() {
                        return false;
                    }
                    let axis = super::AxisDrag::dominant(
                        e.position - e.start_position,
                        super::gesture_tuning(window).touch_slop,
                    );
                    if !motion.dragging() && axis == Some(super::AxisDrag::Horizontal) {
                        phase = TouchPhase::Cancelled;
                    }
                }
                send(phase, e.position.y, cx);
                true
            });
        },
    )
    .absolute()
    .inset_0()
}

impl Render for ToastHost {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(message) = self.queue.messages.front() else {
            return div();
        };
        let id = message.id;
        let text = message.text.clone();
        let tone = message.tone;
        let reduce = cx.reduce_motion();
        if !window.is_window_active() && self.motion.held() {
            self.motion.release(true, logical::SPACE_S12);
        }
        let frame = self
            .motion
            .frame(Instant::now(), logical::SPACE_S12, reduce);
        if frame.ready {
            if self.motion.closing() {
                self.queue.finish(id);
                self.motion = Motion::default();
                return div();
            }
            self.start_timeout(id, cx);
        }
        if frame.running {
            window.request_animation_frame();
        }

        // Compute the title at its resting width. Motion must not change truncation.
        let colors = palette(cx);
        let unit = f32::from(window.rem_size()) / 16.;
        let height = SPACE_S12 * unit;
        let icon = SPACE_S7;
        let insets = (SPACE_COMPACT + icon + SPACE_S3 + SPACE_S5) * unit;
        let limit =
            (METRIC_TOAST_WIDTH * unit).min(window.viewport_size().width - SPACE_S4 * (2. * unit));
        let available = (limit - insets).max(px(1.));
        let mut style = window.text_style();
        let (size, _, weight) = TEXT_ACTION.metrics();
        style.font_weight = weight;
        let size = size * unit;
        let runs = [style.to_run(text.len())];
        let title = window
            .text_system()
            .line_wrapper(style.font(), size)
            .truncate_line(text.clone(), available, "…", &runs, TruncateFrom::End)
            .0;
        let width = window
            .text_system()
            .layout_line(title.clone(), size, &[style.to_run(title.len())], None)
            .width
            .ceil();
        let truncated = title != text;
        let interactive = !self.motion.closing();
        let zoom = frame.x.min(frame.y);
        let bar = div()
            .id("operation-status")
            .relative()
            .top(height * (1. - frame.y) * 0.5 + px(frame.top * unit))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .w((width + insets) * frame.x)
            .h(height * frame.y)
            .pl(SPACE_COMPACT * unit * frame.x)
            .pr(SPACE_S5 * unit * frame.x)
            .gap(SPACE_S3 * unit * frame.x)
            .opacity(frame.opacity)
            .bg(colors.text)
            .text_color(colors.surface)
            .g2(Curve::Pill)
            .role(if matches!(tone, StatusTone::Danger) {
                Role::Alert
            } else {
                Role::Status
            })
            .aria_label(text.clone())
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .size(icon * unit * zoom)
                    .child(icons::morph(
                        "toast-symbol",
                        tone.marker().unwrap_or(IconName::Info),
                        ICON_MEDIUM * zoom,
                        colors.surface,
                    )),
            )
            .child(
                TEXT_ACTION.apply_scaled(
                    div()
                        .min_w_0()
                        .child(blur_text_in_place("toast-title", title)),
                    zoom,
                ),
            )
            .when(interactive, |bar| {
                bar.occlude()
                    .child(input_layer(id, cx))
                    .on_click(cx.listener(move |host, event, _, cx| {
                        if matches!(event, ClickEvent::Keyboard(_)) {
                            host.dismiss(id, cx);
                        }
                    }))
                    .when(truncated && !self.motion.held(), |bar| {
                        bar.tooltip(move |window, cx| Tooltip::new(text.clone()).build(window, cx))
                    })
            });
        div().w_full().flex().justify_center().child(bar)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replacement_and_stale_completion_do_not_discard_waiting_messages() {
        let mut queue = Queue::default();
        assert!(queue.push("first".into(), StatusTone::Neutral, false));
        assert!(!queue.push("next".into(), StatusTone::Neutral, false));
        assert!(!queue.push("next".into(), StatusTone::Neutral, false));
        assert!(queue.push("urgent".into(), StatusTone::Danger, true));
        assert!(!queue.finish(1));
        assert!(queue.finish(3));
        assert!(queue.current(2));
        assert!(queue.finish(2));
        assert!(queue.messages.is_empty());
    }

    #[test]
    fn holding_near_timeout_gives_a_minimum_read_interval() {
        let time = Duration::from_millis;
        assert_eq!(resumed(time(2200), time(200)), time(2000));
        assert_eq!(resumed(time(2200), time(2100)), time(800));
        assert_eq!(resumed(time(500), time(2000)), time(800));
    }
}
