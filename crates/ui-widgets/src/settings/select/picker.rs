// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// MochiListExtras.kt picker chip, MochiGlyphs.UpDown and MochiBlurText's
// non-blur fallback. The existing GPUI menu owns focus and selection.

use crate::design_system::{
    Button, Continuous, ControlSize, Curve, FollowSpring, palette, tokens::*,
};
use crate::row;
use gpui_kit::{
    App, FocusHandle, FontWeight, Hsla, IntoElement, LineLayout, ParentElement as _, PathBuilder,
    Pixels, ShapedLine, SharedString, Styled as _, TextAlign, TruncateFrom, Window, canvas, div,
    point, prelude::FluentBuilder as _,
};
use std::{cell::RefCell, f32::consts::TAU, rc::Rc, sync::Arc, time::Instant};

pub(super) fn padding() -> Pixels {
    SPACE_S3 + SPACE_COMPACT + SPACE_TIGHT + ICON_PICKER * 0.7
}

#[derive(Default)]
pub(super) struct Style {
    pub focus: Option<FocusHandle>,
    pub inherited: bool,
    pub disabled: bool,
}

pub(super) fn face(
    id: &'static str,
    title: SharedString,
    frame: Frame,
    style: Style,
    cx: &App,
) -> impl FnOnce(bool, f32) -> Button + 'static {
    let c = palette(cx);
    let Style {
        focus,
        inherited,
        disabled,
    } = style;
    let ink = if disabled {
        c.text_disabled
    } else if inherited {
        c.text_muted
    } else {
        c.text
    };
    move |open, press| {
        let button = Button::animated(
            id,
            format!("{title} {}", frame.labels.current),
            MOTION_FAST.as_millis() as u64,
            move |f| {
                // The open popover owns the whole surface, including the anchor.
                // Keep this button's typography, focus and gestures in both states.
                let base = c.control_surface();
                let fill = if f.touch || f.held {
                    base
                } else {
                    c.state_layer(base, f.tint, 0.)
                };
                row()
                    .w_full()
                    .min_w_0()
                    .h(ui_length(METRIC_SETTINGS_PICKER))
                    .relative()
                    .when(!open, |face| face.bg(fill).g2(Curve::Pill))
                    .text_color(ink)
                    .child(frame.content(press, if disabled { ink } else { c.text_muted }))
            },
        )
        .full_width()
        .size(ControlSize::Small)
        .focus_curve(Curve::Pill);
        match focus {
            Some(focus) => button.track_focus(&focus),
            None => button,
        }
    }
}

fn up_down(ink: Hsla, press: f32, unit: f32) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let height = ICON_PICKER * (unit * press);
            let stroke = height * (1.6 / 13.);
            let offset = (SPACE_COMPACT + ICON_PICKER * 0.35) * unit;
            let x = ink_x(bounds.center().x, bounds.right() - offset, press);
            let half = (height * 0.35 - stroke * 0.55).max(STROKE_CONTROL);
            let y = bounds.center().y - height * 0.5;
            let mut path = PathBuilder::stroke(stroke);
            for (edge, tip) in [(0.36, 0.15), (0.64, 0.85)] {
                path.move_to(point(x - half, y + height * edge));
                path.line_to(point(x, y + height * tip));
                path.line_to(point(x + half, y + height * edge));
            }
            if let Ok(path) = path.build() {
                window.paint_path(path, ink);
            }
        },
    )
    .absolute()
    .inset_0()
}

#[derive(Clone)]
pub(super) struct Labels {
    current: SharedString,
    layers: Rc<Vec<(SharedString, FollowSpring)>>,
    last: Instant,
}

impl Labels {
    // The trigger and text must sample the same springs once per frame.
    pub(super) fn frame(
        id: &'static str,
        label: SharedString,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let now = Instant::now();
        let key = (gpui_kit::ElementId::from(id), "picker-text");
        let state = window.use_keyed_state(key, cx, |_, _| {
            RefCell::new(Labels::rest(label.clone(), now))
        });
        let mut labels = state.read(cx).borrow_mut();
        if labels.update(label, now, cx.reduce_motion() || window.is_a11y_active()) {
            window.request_animation_frame();
        }
        labels.clone()
    }

    // MochiBlurCrossfade weights measured widths by visibility, before opacity easing.
    pub(super) fn width(&self, measure: impl Fn(&str) -> f32) -> f32 {
        if self.layers.len() == 1 {
            return measure(&self.current);
        }
        let mut weighted = 0.;
        let mut total = 0.;
        for (text, spring) in self.layers.iter() {
            let visibility = spring.position.clamp(0., 1.);
            weighted += measure(text) * visibility;
            total += visibility;
        }
        if total > 0.001 {
            weighted / total
        } else {
            measure(&self.current)
        }
    }

    fn rest(text: SharedString, now: Instant) -> Self {
        Self {
            layers: Rc::new(vec![(text.clone(), FollowSpring::rest(1.))]),
            current: text,
            last: now,
        }
    }

    fn update(&mut self, label: SharedString, now: Instant, reduced: bool) -> bool {
        let dt = now.saturating_duration_since(self.last).as_secs_f32();
        self.last = now;
        if self.current == label && self.settled() {
            return false;
        }
        if reduced {
            *self = Self::rest(label, now);
            return false;
        }

        // Advance to the event time with the previous targets. A new value must not
        // consume the idle interval, nor restart layers that are already fading out.
        let layers = Rc::make_mut(&mut self.layers);
        layers.retain_mut(|(text, spring)| {
            let entering = *text == self.current;
            advance(spring, entering, dt);
            *text == label || *spring != FollowSpring::rest(0.)
        });
        if self.current != label {
            // Reverse in place, preserving velocity, opacity and paint order.
            if !layers.iter().any(|(text, _)| *text == label) {
                layers.push((label.clone(), FollowSpring::rest(0.)));
            }
            self.current = label;
        }
        !self.settled()
    }

    fn settled(&self) -> bool {
        self.layers.len() == 1 && self.layers[0].1 == FollowSpring::rest(1.)
    }
}

// Exact critically damped response, including elapsed time between sparse frames.
fn advance(spring: &mut FollowSpring, entering: bool, dt: f32) {
    let (target, response) = if entering {
        (1., MOTION_CONTENT_ENTER)
    } else {
        (0., MOTION_SETTLE)
    };
    if dt == 0. || *spring == FollowSpring::rest(target) {
        return;
    }
    let omega = TAU / response.as_secs_f32();
    let decay = (-omega * dt).exp();
    let offset = spring.position - target;
    let drift = (spring.velocity + omega * offset) * dt;
    spring.position = target + (offset + drift) * decay;
    spring.velocity = (spring.velocity - omega * drift) * decay;
    if (spring.position - target).abs() < 0.001 && spring.velocity.abs() < 0.01 {
        *spring = FollowSpring::rest(target);
    }
}

fn text_frame(progress: f32) -> (f32, f32) {
    let amount = progress.clamp(0., 1.);
    let t = (amount / 0.86).min(1.);
    (0.86 + 0.14 * amount, t * t * (3. - 2. * t))
}

// Like DropdownOverlay's graphicsLayer, keep the text layout independent of press scale.
pub(super) struct Frame {
    labels: Labels,
    rem: Pixels,
    limit: Option<Pixels>,
}

impl Frame {
    pub(super) fn new(labels: Labels, rem: Pixels, limit: Option<Pixels>) -> Self {
        Self { labels, rem, limit }
    }
}

fn scaled_layout(line: &LineLayout, scale: f32) -> LineLayout {
    let mut runs = line.runs.clone();
    for run in &mut runs {
        let mut glyphs = std::mem::take(&mut run.glyphs).into_vec();
        for glyph in &mut glyphs {
            glyph.position.x *= scale;
            glyph.position.y *= scale;
        }
        run.glyphs = gpui_kit::ShapedGlyphs::from_vec(glyphs);
    }
    LineLayout {
        font_size: line.font_size * scale,
        width: line.width * scale,
        ascent: line.ascent * scale,
        descent: line.descent * scale,
        len: line.len,
        runs,
    }
}

fn fit_line(text: SharedString, size: Pixels, limit: Pixels, window: &Window) -> ShapedLine {
    let mut style = window.text_style();
    style.font_weight = FontWeight::NORMAL;
    let system = window.text_system();
    let runs = [style.to_run(text.len())];
    let line = system.shape_line(text.clone(), size, &runs, None);
    if line.width <= limit {
        return line;
    }
    let mut wrapper = system.line_wrapper(style.font(), size);
    let (text, runs) = wrapper.truncate_line(text, limit, "…", &runs, TruncateFrom::End);
    system.shape_line(text, size, &runs, None)
}

// MochiDropdown.graphicsLayer scales around the center after layout. Use
// the same unsnapped transform for the label and chevrons as for the surface.
fn ink_x(center: Pixels, rest: Pixels, press: f32) -> Pixels {
    center + (rest - center) * press
}

impl Frame {
    fn content(self, press: f32, arrow: Hsla) -> impl IntoElement {
        let unit = f32::from(self.rem) / 16.;
        let size = ui_length(TEXT_SETTINGS_BODY.size).to_pixels(self.rem);
        let label = |(text, spring): &(SharedString, FollowSpring)| {
            let (scale, alpha) = text_frame(spring.position);
            let offset = TEXT_SETTINGS_BODY.text_offset(text) * unit;
            let text = if text.contains(['\n', '\r']) {
                text.replace(['\n', '\r'], " ").into()
            } else {
                text.clone()
            };
            let limit = self.limit;
            let zoom = scale * press;
            let line = canvas(
                move |bounds, window, _| {
                    let limit = limit.unwrap_or_else(|| {
                        (bounds.size.width - padding() * unit).max(Pixels::ZERO)
                    });
                    let mut line = fit_line(text, size, limit, window);
                    if zoom != 1. {
                        *line = Arc::new(scaled_layout(&line, zoom));
                    }
                    line
                },
                move |bounds, line, window, cx| {
                    let start = bounds.left() + SPACE_S3 * unit;
                    let x = ink_x(bounds.center().x, start, press);
                    let height = TEXT_SETTINGS_BODY.line_height * (unit * zoom);
                    let y = bounds.center().y - height * 0.5 + offset * zoom;
                    let _ = line.paint(point(x, y), height, TextAlign::Left, None, window, cx);
                },
            )
            .absolute()
            .inset_0();
            div().absolute().inset_0().opacity(alpha).child(line)
        };
        div()
            .absolute()
            .inset_0()
            .children(self.labels.layers.iter().map(label))
            .child(up_down(arrow, press, unit))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn press_preserves_the_center_and_fractional_spacing_on_an_odd_width_field() {
        use gpui_kit::px;
        let center = px(166.5);
        let before = [px(112.), center, px(221.)];
        let mut previous = before;
        for step in 1..=60 {
            let scale = 1. + step as f32 * 0.001;
            let next = before.map(|x| ink_x(center, x, scale));
            assert!(next[0] < previous[0] && next[2] > previous[2]);
            assert_eq!(next[1], center);
            assert!((next[0] + next[2] - center * 2.).abs() < px(0.001));
            previous = next;
        }
    }

    #[test]
    fn pressing_scales_the_existing_glyph_positions_without_reflow() {
        use gpui_kit::{FontId, GlyphId, ShapedGlyph, ShapedRun, px};
        let text = "隔离所有模组实例";
        let size = TEXT_SETTINGS_BODY.size;
        let line = LineLayout {
            len: text.len(),
            font_size: size,
            width: size * text.chars().count() as f32,
            runs: vec![ShapedRun {
                font_id: FontId(0),
                glyphs: text
                    .char_indices()
                    .enumerate()
                    .map(|(n, (index, _))| ShapedGlyph {
                        id: GlyphId(n as u32),
                        index,
                        position: point(size * n as f32, px(0.)),
                        is_emoji: false,
                    })
                    .collect(),
            }],
            ..Default::default()
        };
        for zoom in [1., 1.013, 1.06, 0.99] {
            let pressed = scaled_layout(&line, zoom);
            assert_eq!(pressed.len, text.len());
            assert_eq!(pressed.width, line.width * zoom);
            assert_eq!(pressed.runs[0].glyphs.len(), text.chars().count());
            let last = pressed.runs[0].glyphs.last().unwrap();
            assert_eq!(&text[last.index..], "例");
            assert_eq!(
                last.position.x,
                line.runs[0].glyphs.last().unwrap().position.x * zoom
            );
        }
    }

    #[test]
    fn width_tracks_both_text_layers_and_settles_at_the_current_value() {
        let now = Instant::now();
        let mut labels = Labels::rest("A".into(), now);
        let measure = |label: &str| label.len() as f32;
        assert_eq!(labels.width(measure), 1.);
        labels.update("Long".into(), now, false);
        assert_eq!(labels.width(measure), 1.);
        let later = now + Duration::from_millis(40);
        labels.update("Long".into(), later, false);
        let width = labels.width(measure);
        assert!(width > 1. && width < 4.);
        labels.update("A".into(), later, false);
        assert!((labels.width(measure) - width).abs() < 0.001);
        labels.update("Long".into(), later, true);
        assert_eq!(labels.width(measure), 4.);
    }

    #[test]
    fn interrupting_with_a_third_value_keeps_every_layer_and_its_velocity() {
        let now = Instant::now();
        let measure = |text: &str| text.len() as f32;
        let mut labels = Labels::rest("A".into(), now);
        let start = now + Duration::from_secs(5);
        labels.update("Long".into(), start, false);
        assert_eq!(labels.width(measure), 1.);

        let interrupt = start + Duration::from_millis(60);
        labels.update("Long".into(), interrupt, false);
        let before = labels.clone();
        assert!(labels.update("Medium".into(), interrupt, false));
        assert_eq!(labels.layers.len(), 3);
        assert_eq!(&labels.layers[..2], before.layers.as_slice());
        assert_eq!(labels.width(measure), before.width(measure));

        let later = interrupt + Duration::from_millis(20);
        let mut uninterrupted = before;
        uninterrupted.update("Long".into(), later, false);
        labels.update("Medium".into(), later, false);
        assert_eq!(labels.layers[0], uninterrupted.layers[0]);
        let reversing = labels.clone();
        assert!(labels.update("A".into(), later, false));
        assert_eq!(labels.layers, reversing.layers);
        assert_eq!(labels.width(measure), reversing.width(measure));
        assert!(labels.layers[0].1.velocity < 0.);

        assert!(!labels.update("A".into(), later + Duration::from_secs(2), false));
        assert_eq!(labels.layers.len(), 1);
        assert_eq!(labels.width(measure), 1.);
    }

    #[test]
    fn immediate_reversal_and_reduced_motion_leave_only_the_target() {
        let now = Instant::now();
        let mut labels = Labels::rest("Auto".into(), now);
        assert!(!labels.update("Auto".into(), now, false));
        assert!(labels.update("Manual".into(), now, false));
        assert!(!labels.update("Auto".into(), now, false));
        assert!(labels.update("Manual".into(), now, false));
        let later = now + Duration::from_millis(30);
        assert!(labels.update("Third".into(), later, false));
        assert_eq!(labels.layers.len(), 3);
        assert!(!labels.update("Manual".into(), later, true));
        assert_eq!(labels.layers.len(), 1);
        assert_eq!(labels.layers[0].0.as_ref(), "Manual");
        assert_eq!(text_frame(labels.layers[0].1.position), (1., 1.));
    }
}
