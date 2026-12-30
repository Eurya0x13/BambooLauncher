// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// Adapted from MochiMorphIcon.kt and MochiBounce.kt for GPUI canvas paths.
mod shape;

use crate::design_system::{IconName, cubic_bezier, motion::response::Spring, tokens::ui_length};
use gpui_kit::{
    App, ElementId, Hsla, IntoElement, Length, LineCap, LineJoin, PathBuilder, PathStyle, Pixels,
    RenderOnce, Styled as _, Window, canvas, point,
};
use shape::{Contour, N, PathPair};
use std::{cell::RefCell, time::Instant};

#[derive(Clone, Copy, PartialEq)]
enum Effect {
    Morph,
    Draw(bool),
    Bounce(u64),
}

#[derive(IntoElement)]
struct Glyph {
    id: ElementId,
    icon: IconName,
    side: Length,
    color: Option<Hsla>,
    effect: Effect,
}

pub fn morph(
    id: impl Into<ElementId>,
    icon: IconName,
    side: Pixels,
    color: Hsla,
) -> impl IntoElement {
    Glyph {
        id: id.into(),
        icon,
        side: ui_length(side).into(),
        color: Some(color),
        effect: Effect::Morph,
    }
}

/// Action buttons already resolve their icon size and foreground, including UI scale.
pub(crate) fn morph_action(icon: IconName, side: Length) -> impl IntoElement {
    Glyph {
        id: "action-morph".into(),
        icon,
        side,
        color: None,
        effect: Effect::Morph,
    }
}

pub fn draw(
    id: impl Into<ElementId>,
    icon: IconName,
    drawn: bool,
    side: Pixels,
    color: Hsla,
) -> impl IntoElement {
    Glyph {
        id: id.into(),
        icon,
        side: ui_length(side).into(),
        color: Some(color),
        effect: Effect::Draw(drawn),
    }
}

/// Increment the trigger on each activation. Initial attachment does not bounce.
pub fn bounce(
    id: impl Into<ElementId>,
    icon: IconName,
    trigger: u64,
    side: Pixels,
    color: Hsla,
) -> impl IntoElement {
    Glyph {
        id: id.into(),
        icon,
        side: ui_length(side).into(),
        color: Some(color),
        effect: Effect::Bounce(trigger),
    }
}

struct State {
    target: IconName,
    source: Option<IconName>,
    effect: Effect,
    pairs: Vec<PathPair>,
    progress: Spring,
    goal: f32,
    press: Option<(Instant, f32)>,
    start_blur: f32,
    blur: f32,
}

impl State {
    fn rest(glyph: &Glyph, paths: &[Contour]) -> Self {
        let goal = f32::from(glyph.effect != Effect::Draw(false));
        Self {
            target: glyph.icon,
            source: None,
            effect: glyph.effect,
            pairs: paths.iter().map(|p| (p.clone(), p.clone())).collect(),
            progress: Spring::rest(goal),
            goal,
            press: None,
            start_blur: 0.,
            blur: 0.,
        }
    }

    fn step(&mut self, glyph: &Glyph, paths: &[Contour], now: Instant) -> bool {
        if std::mem::discriminant(&self.effect) != std::mem::discriminant(&glyph.effect)
            || (glyph.icon != self.target && glyph.effect != Effect::Morph)
        {
            *self = Self::rest(glyph, paths);
        }
        match glyph.effect {
            Effect::Draw(on) => {
                self.goal = f32::from(on);
                self.progress.advance(now, self.goal, 0.7, 1., 0.001);
            }
            Effect::Bounce(_) => {
                if self.effect != glyph.effect {
                    self.press = Some((now, self.progress.frame.position));
                }
                if let Some((start, from)) = self.press {
                    let t = now.saturating_duration_since(start).as_secs_f32() / 0.07;
                    let p = cubic_bezier(t, [0.4, 0., 0.2, 1.]);
                    self.progress = Spring::rest(from + p * (0.8 - from));
                    if t >= 1. {
                        self.press = None;
                        self.progress.advance(now, 1., 0.34, 0.55, 0.0005);
                    }
                } else {
                    self.progress.advance(now, 1., 0.34, 0.55, 0.0005);
                }
            }
            Effect::Morph => {
                let t = self.progress.frame.position;
                if self.target == glyph.icon {
                    self.goal = 1.;
                } else if self.source == Some(glyph.icon) {
                    self.goal = 0.;
                } else {
                    let (pairs, projection) = shape::pair(&self.pairs, t, paths);
                    self.source = if t == 1. {
                        Some(self.target)
                    } else if t == 0. {
                        self.source
                    } else {
                        None
                    };
                    self.target = glyph.icon;
                    self.pairs = pairs;
                    let velocity = self.progress.frame.velocity * projection;
                    self.progress = Spring::rest(0.);
                    self.progress.frame.velocity = velocity;
                    self.start_blur = self.blur;
                    self.goal = 1.;
                }
                let frame = self.progress.advance(now, self.goal, 0.44, 0.9, 0.001);
                let x = frame.position.clamp(0., 1.);
                self.blur = (std::f32::consts::PI * x)
                    .sin()
                    .max(self.start_blur * (1. - x));
            }
        }
        self.effect = glyph.effect;
        if self.press.is_none() && !self.progress.running() {
            self.blur = 0.;
            self.start_blur = 0.;
            return false;
        }
        true
    }

    fn paint(&self, bounds: gpui_kit::Bounds<Pixels>, ink: Hsla, window: &mut Window) {
        let progress = self.progress.frame.position;
        let scale = if matches!(self.effect, Effect::Bounce(_)) {
            progress
        } else {
            1.
        };
        let unit = bounds.size.width * (scale / 24.);
        let origin = bounds.center();
        let count = self.pairs.len();
        let stagger = 0.12_f32.min(0.9 / count.max(1) as f32);
        let span = 1. - stagger * count.saturating_sub(1) as f32;
        for (i, (a, b)) in self.pairs.iter().enumerate() {
            let amount = match self.effect {
                Effect::Draw(_) => ((progress - stagger * i as f32) / span).clamp(0., 1.),
                _ => 1.,
            };
            if amount == 0. {
                continue;
            }
            let contour = a.blend(b, progress);
            if contour.width <= 0. {
                continue;
            }
            let n = if contour.closed { N } else { N - 1 };
            let end = if contour.filled {
                n as f32
            } else {
                amount * n as f32
            };
            let path = |size: f32| {
                let mut p = if contour.filled {
                    PathBuilder::fill()
                } else {
                    PathBuilder::stroke(unit * size)
                };
                if let PathStyle::Stroke(style) = &mut p.style {
                    style.line_cap = LineCap::Round;
                    style.line_join = LineJoin::Round;
                }
                let at = |index: usize| {
                    let v = contour.points[index % N];
                    origin + point(unit * (v.x - 12.), unit * (v.y - 12.))
                };
                p.move_to(at(0));
                for j in 1..=end as usize {
                    p.line_to(at(j));
                }
                if end.fract() > 0. {
                    let j = end as usize;
                    let v =
                        shape::lerp(contour.points[j], contour.points[(j + 1) % N], end.fract());
                    p.line_to(origin + point(unit * (v.x - 12.), unit * (v.y - 12.)));
                }
                if end == N as f32 {
                    p.close();
                }
                p.build()
            };
            // Approximate the soft stroke profile in vector space without reading back the GPU.
            let blur = self.blur.max(0.);
            if !contour.filled && blur > 0.01 {
                for (spread, alpha) in [(3.5, 0.10), (1.75, 0.22)] {
                    if let Ok(layer) = path(contour.width + spread * blur) {
                        window.paint_path(layer, ink.opacity(alpha * blur));
                    }
                }
            }
            let alpha = if contour.filled {
                amount * contour.width
            } else {
                1. - 0.48 * blur
            };
            if let Ok(path) = path(contour.width) {
                window.paint_path(path, ink.opacity(alpha.clamp(0., 1.)));
            }
        }
    }
}

impl RenderOnce for Glyph {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let paths = shape::shape(self.icon, cx);
        let now = Instant::now();
        let state = window.use_keyed_state(self.id.clone(), cx, |_, _| {
            RefCell::new(State::rest(&self, &paths))
        });
        let moving = {
            let mut s = state.read(cx).borrow_mut();
            if cx.reduce_motion()
                || window.is_a11y_active()
                || !window.is_window_active()
                || !window.is_visible()
            {
                *s = State::rest(&self, &paths);
                false
            } else {
                s.step(&self, &paths, now)
            }
        };
        canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                if moving {
                    crate::design_system::motion::repaint_visible(bounds, window);
                }
                let ink = self.color.unwrap_or_else(|| window.text_style().color);
                state.read(cx).borrow().paint(bounds, ink, window);
            },
        )
        .size(self.side)
        .flex_none()
    }
}
