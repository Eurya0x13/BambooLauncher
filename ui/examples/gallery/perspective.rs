// A gallery-only timeline for inspecting the projected text at either speed.
use super::*;
use bamboo_gpui_effects::perspective::{PerspectiveText, duration};
use gpui_kit::{
    InteractiveElement as _, StatefulInteractiveElement as _, TextAlign, canvas, point,
};
use std::{cell::RefCell, rc::Rc, time::Instant};

const PHRASE: &str = "穿过竹林，去看星海";

#[derive(Default)]
pub(super) struct Preview {
    layer: Rc<RefCell<PerspectiveText>>,
    anchor: Option<Instant>,
    offset: f32,
    reverse: bool,
    slow: bool,
}

fn end() -> f32 {
    duration(PHRASE.chars().count())
}

impl Preview {
    fn position(&self, now: Instant) -> f32 {
        let elapsed = self
            .anchor
            .map_or(0., |start| now.duration_since(start).as_secs_f32());
        let speed = if self.slow { 0.25 } else { 1. };
        let sign = if self.reverse { -1. } else { 1. };
        (self.offset + sign * speed * elapsed).clamp(0., end())
    }

    pub(super) fn restart(&mut self) {
        self.offset = 0.;
        self.reverse = false;
        self.anchor = Some(Instant::now());
    }

    fn play(&mut self, reverse: bool) {
        let now = Instant::now();
        self.offset = self.position(now);
        let replay = self.anchor.is_some() && self.reverse == reverse;
        if reverse && (replay || self.offset <= 0.) {
            self.offset = end();
        } else if !reverse && (replay || self.offset >= end()) {
            self.offset = 0.;
        }
        self.anchor = Some(now);
        self.reverse = reverse;
    }

    fn pause(&mut self) {
        self.offset = self.position(Instant::now());
        self.anchor = None;
    }

    fn toggle_speed(&mut self) {
        let now = Instant::now();
        self.offset = self.position(now);
        self.anchor = self.anchor.map(|_| now);
        self.slow = !self.slow;
    }
}

impl Gallery {
    pub(super) fn perspective_panel(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let preview = &self.effects.preview;
        let reduced = cx.reduce_motion() || window.is_a11y_active();
        let time = if reduced {
            end()
        } else {
            preview.position(Instant::now())
        };
        let active = preview.anchor.is_some()
            && !reduced
            && if preview.reverse {
                time > 0.
            } else {
                time < end()
            };
        if active {
            window.request_animation_frame();
        }

        let layer = preview.layer.clone();
        let style = if self.narrow || window.viewport_size().width < px(520.) {
            TEXT_H2
        } else {
            TEXT_HERO
        };
        let label = canvas(
            move |_, window, _| {
                let font = window.text_style();
                let run = font.to_run(PHRASE.len());
                let line = window
                    .text_system()
                    .shape_line(PHRASE.into(), style.size, &[run], None);
                (line, font.color)
            },
            move |bounds, (line, color), window, cx| {
                if time < end()
                    && layer
                        .borrow_mut()
                        .paint(&line, bounds, time, color, window, cx)
                        .is_some()
                {
                    return;
                }
                let origin = point(bounds.center().x - line.width * 0.5, bounds.top());
                let _ = line.paint(
                    origin,
                    bounds.size.height,
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                );
            },
        )
        .w_full()
        .h(style.line_height);
        let title = style.apply_title(
            div()
                .id("fly-label")
                .w_full()
                .aria_label(PHRASE)
                .text_color(palette(cx).accent_ink)
                .child(label),
        );
        let state = if reduced {
            ButtonState::Disabled
        } else {
            ButtonState::Ready
        };
        let paused = !active && time > 0. && time < end();
        let controls = row()
            .justify_center()
            .flex_wrap()
            .child(
                Self::effect_action("fly-forward", "飞入", cx, |e| {
                    e.preview.play(false);
                })
                .state(state)
                .selected(active && !preview.reverse),
            )
            .child(
                Self::effect_action("fly-back", "倒放", cx, |e| {
                    e.preview.play(true);
                })
                .state(state)
                .selected(active && preview.reverse),
            )
            .child(
                Self::effect_action(
                    "fly-pause",
                    if paused { "继续" } else { "暂停" },
                    cx,
                    |e| {
                        let p = &mut e.preview;
                        let t = p.position(Instant::now());
                        if p.anchor.is_some() && t > 0. && t < end() {
                            p.pause();
                        } else {
                            p.play(p.reverse);
                        }
                    },
                )
                .state(if active || paused {
                    ButtonState::Ready
                } else {
                    ButtonState::Disabled
                }),
            )
            .child(
                Self::effect_action("fly-slow", "0.25×", cx, |e| {
                    e.preview.toggle_speed();
                })
                .state(state)
                .selected(preview.slow),
            );
        self.section(IconName::ArrowUpRight, "透视飞入", cx)
            .child(
                column()
                    .items_center()
                    .justify_center()
                    .overflow_hidden()
                    .h(style.line_height * 3.)
                    .child(title),
            )
            .child(controls)
    }
}
