// Copyright 2026, mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// Adapted from MochiStreamingText.kt and MochiFlyInText.kt. GPUI paints one
// projected glyph per grapheme in place of the Compose texture mesh.
use super::super::text::{Pose, ink};
use super::*;
use gpui_kit::{InteractiveElement as _, StatefulInteractiveElement as _, base::ElementExt as _};
use std::{cell::RefCell, f32::consts::TAU, time::Duration};

const INTERVAL: Duration = Duration::from_millis(45);
const FLY: (f32, f32) = (14.1, 0.45);
const EXIT: (f32, f32) = (20.9, 0.85);

#[derive(IntoElement)]
pub struct StreamingText {
    id: ElementId,
    source: SharedString,
}

/// Pass all text received so far, including any corrections to the visible part.
pub fn streaming_text(id: impl Into<ElementId>, text: impl Into<SharedString>) -> StreamingText {
    StreamingText {
        id: id.into(),
        source: text.into(),
    }
}

fn groups(text: &str) -> Vec<SharedString> {
    text.replace("\r\n", " ")
        .replace(['\r', '\n'], " ")
        .trim_end_matches('\u{200d}')
        .graphemes(true)
        .map(SharedString::from)
        .collect()
}

#[derive(Default)]
struct Cursor {
    target: Vec<SharedString>,
    released: usize,
    last: Option<Instant>,
    pending: bool,
}

impl Cursor {
    fn advance(&mut self, target: Option<Vec<SharedString>>, now: Instant, snap: bool) {
        if let Some(groups) = target {
            self.target = groups;
        }
        let len = self.target.len();
        if snap || len == 0 {
            self.released = len;
            self.last = None;
            self.pending = false;
            return;
        }
        self.released = self.released.min(len);
        let idle = !self.pending;
        self.pending = self.released < len;
        if !self.pending {
            return;
        }
        let elapsed = self.last.map(|t| now.saturating_duration_since(t));
        if elapsed.is_some_and(|d| d < INTERVAL) {
            return;
        }
        let count = if idle {
            1
        } else {
            (elapsed.unwrap_or(INTERVAL).as_millis() / INTERVAL.as_millis()) as usize
        };
        self.released = self.released.saturating_add(count).min(len);
        self.last = Some(match self.last {
            Some(last) if !idle || now.saturating_duration_since(last) < INTERVAL * 2 => {
                last + INTERVAL * count as u32
            }
            _ => now,
        });
        self.pending = self.released < len;
    }
}

struct Glyph {
    text: SharedString,
    started: Option<Instant>,
    left: Pixels,
    width: Pixels,
}

struct Ghost {
    glyph: Glyph,
    removed: Instant,
}

struct Stream {
    source: SharedString,
    cursor: Cursor,
    shown: Vec<Glyph>,
    ghosts: Vec<Ghost>,
    width: Pixels,
    scroll: Spring,
    initial: bool,
}

impl Stream {
    fn new() -> Self {
        Self {
            source: SharedString::default(),
            cursor: Cursor::default(),
            shown: Vec::new(),
            ghosts: Vec::new(),
            width: Pixels::ZERO,
            scroll: Spring::rest(0.),
            initial: true,
        }
    }

    fn update(&mut self, text: SharedString, now: Instant, reduced: bool) {
        let snap = self.initial || reduced;
        let next = (self.source != text).then(|| groups(&text));
        self.source = text;
        self.cursor.advance(next, now, snap);
        let next = &self.cursor.target[..self.cursor.released];
        let keep = self
            .shown
            .iter()
            .zip(next)
            .take_while(|(a, b)| a.text == **b)
            .count();
        let mut replaced = self.shown.split_off(keep);
        for (i, ch) in next[keep..].iter().enumerate() {
            let inherited = replaced.get(i).and_then(|g| g.started);
            self.shown.push(Glyph {
                text: ch.clone(),
                started: (!snap).then_some(inherited.unwrap_or(now)),
                left: px(0.),
                width: px(0.),
            });
        }
        if snap {
            self.ghosts.clear();
            for glyph in &mut self.shown {
                glyph.started = None;
            }
        } else {
            for mut glyph in replaced.drain(..) {
                glyph.left -= px(self.scroll.frame.position);
                if glyph.left + glyph.width > px(0.) && glyph.left < self.width {
                    self.ghosts.push(Ghost {
                        glyph,
                        removed: now,
                    });
                }
            }
            self.ghosts
                .retain(|g| now.duration_since(g.removed).as_millis() < 160);
        }
    }
}

fn step(elapsed: f32, (omega, damping): (f32, f32)) -> (f32, f32) {
    let root = (1. - damping * damping).sqrt();
    let (sin, cos) = (elapsed * omega * root).sin_cos();
    let decay = (-damping * omega * elapsed).exp();
    (
        decay * (cos + damping / root * sin),
        (omega / root * decay * sin).abs(),
    )
}

fn fly(elapsed: f32, exit: bool, height: Pixels, blur: f32) -> Pose {
    let (q, velocity) = step(elapsed, if exit { EXIT } else { FLY });
    let motion = smooth(velocity / 12.);
    let amount = if exit { 1. - q } else { q };
    let alpha = 1. - smooth((amount.abs() - 0.5) / 0.35);
    let scale = if exit {
        1. / (1. + 0.35 * amount)
    } else {
        1. / (1. - 0.45 * amount)
    };
    Pose {
        alpha: if exit {
            alpha
        } else {
            alpha * (1. - 0.45 * motion)
        },
        scale,
        y: height * amount * scale * if exit { -0.55 } else { 0.45 },
        blur: blur * motion.min(smooth(7. / 12.)),
    }
}

impl RenderOnce for StreamingText {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let now = Instant::now();
        let reduced = cx.reduce_motion() || window.is_a11y_active();
        let state = window.use_keyed_state(self.id.clone(), cx, |_, _| RefCell::new(Stream::new()));
        let mut stream = state.read(cx).borrow_mut();
        stream.update(self.source.clone(), now, reduced);

        let style = window.text_style();
        let font = style.font_size.to_pixels(window.rem_size());
        let height = window.line_height();
        let blur = f32::from(ui_length(SPACE_S1).to_pixels(window.rem_size()));
        let text: String = stream.shown.iter().map(|g| g.text.as_ref()).collect();
        let layout = window.text_system().layout_line(
            SharedString::from(text.clone()),
            font,
            &[style.to_run(text.len())],
            None,
        );
        let width = stream.width;
        let target = f32::from((layout.width - width).max(px(0.)));
        if reduced || stream.initial {
            stream.scroll = Spring::rest(target);
            stream.initial = width <= px(0.);
        } else {
            stream
                .scroll
                .advance(now, target, TAU / 800_f32.sqrt(), 0.9, 0.5);
        }
        let scroll = px(stream.scroll.frame.position);
        let mut body = div()
            .id(self.id)
            .relative()
            .w_full()
            .min_w_0()
            .h(height)
            .overflow_hidden()
            .aria_label(self.source);
        let mut offset = 0;
        let mut settled = 0;
        for glyph in &mut stream.shown {
            glyph.left = layout.x_for_index(offset);
            offset += glyph.text.len();
            glyph.width = layout.x_for_index(offset) - glyph.left;
            if let Some(start) = glyph.started
                && now.duration_since(start).as_secs_f32() >= 0.93
            {
                glyph.started = None;
            }
            let Some(start) = glyph.started else {
                settled = offset;
                continue;
            };
            let pose = fly(now.duration_since(start).as_secs_f32(), false, height, blur);
            if pose.alpha > 0.001 {
                body = body.child(
                    div()
                        .absolute()
                        .left(glyph.left - scroll)
                        .top_0()
                        .w(glyph.width)
                        .h(height)
                        .child(ink(glyph.text.clone(), pose, true)),
                );
            }
        }
        if settled > 0 {
            body = body.child(
                div()
                    .absolute()
                    .left(-scroll)
                    .top_0()
                    .h(height)
                    .w(layout.x_for_index(settled))
                    .child(ink(
                        text[..settled].to_owned().into(),
                        Pose::default(),
                        false,
                    )),
            );
        }
        for ghost in &stream.ghosts {
            let elapsed = now.duration_since(ghost.removed).as_secs_f32();
            let pose = if let Some(start) = ghost.glyph.started {
                let mut p = fly(now.duration_since(start).as_secs_f32(), false, height, blur);
                p.alpha *= (1. - elapsed / 0.14).max(0.);
                p
            } else {
                fly(elapsed, true, height, blur)
            };
            if pose.alpha > 0.001 {
                body = body.child(
                    div()
                        .absolute()
                        .left(ghost.glyph.left)
                        .top_0()
                        .w(ghost.glyph.width)
                        .h(height)
                        .child(ink(ghost.glyph.text.clone(), pose, true)),
                );
            }
        }
        if stream.cursor.pending
            || settled < text.len()
            || stream.scroll.running()
            || !stream.ghosts.is_empty()
        {
            window.request_animation_frame();
        }
        drop(stream);
        body.on_prepaint(move |bounds, window, cx| {
            let mut state = state.read(cx).borrow_mut();
            if state.width != bounds.size.width {
                state.width = bounds.size.width;
                window.request_animation_frame();
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_preserve_compound_graphemes_and_wait_for_joins() {
        let chunks = groups("a\u{301}👩🏽‍🚀🇯🇵\r\n中\u{200d}");
        assert_eq!(chunks.len(), 5);
        assert_eq!(&*chunks[1], "👩🏽‍🚀");
        assert_eq!(&*chunks[4], "中");
    }

    #[test]
    fn idle_time_does_not_release_a_burst_and_corrections_keep_the_clock() {
        let t = Instant::now();
        let mut cursor = Cursor::default();
        cursor.advance(Some(groups("abcde")), t, false);
        cursor.advance(Some(groups("aXcde")), t + INTERVAL / 2, false);
        assert_eq!(cursor.released, 1);
        cursor.advance(None, t + INTERVAL * 2, false);
        assert_eq!(cursor.released, 3);
        cursor.advance(Some(groups("aX")), t + INTERVAL * 3, false);
        cursor.advance(Some(groups("aXyz")), t + INTERVAL * 15, false);
        assert_eq!(cursor.released, 3);
        cursor.advance(None, t + INTERVAL * 15, true);
        assert_eq!(cursor.released, 4);
        cursor.advance(Some(Vec::new()), t + INTERVAL * 16, false);
        assert_eq!(cursor.released, 0);
    }
}
