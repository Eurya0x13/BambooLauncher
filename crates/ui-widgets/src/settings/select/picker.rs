// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// MochiListExtras.kt picker chip and MochiGlyphs.UpDown with shared selection motion.

use crate::design_system::{
    Button, Continuous, ControlSize, Curve, content::text::SelectionFrame, palette, tokens::*,
};
use crate::row;
use gpui_kit::{
    App, Bounds, ContentMask, FocusHandle, FontWeight, Hsla, IntoElement, LineLayout,
    ParentElement as _, PathBuilder, Pixels, ShapedLine, SharedString, Styled as _, TruncateFrom,
    Window, canvas, div, point, prelude::FluentBuilder as _,
};
use std::sync::Arc;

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
            format!("{title} {}", frame.labels.current()),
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

// Like DropdownOverlay's graphicsLayer, keep the text layout independent of press scale.
pub(super) struct Frame {
    labels: SelectionFrame,
    rem: Pixels,
    limit: Option<Pixels>,
}

impl Frame {
    pub(super) fn new(labels: SelectionFrame, rem: Pixels, limit: Option<Pixels>) -> Self {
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
        let height = TEXT_SETTINGS_BODY.line_height * (unit * press);
        let lines = self.labels.lines(height, unit).map(|layer| {
            let text = &layer.text;
            let alpha = layer.opacity();
            let offset = TEXT_SETTINGS_BODY.text_offset(text) * unit;
            let text = if text.contains(['\n', '\r']) {
                text.replace(['\n', '\r'], " ").into()
            } else {
                text.clone()
            };
            let limit = self.limit;
            let zoom = press;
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
                    let y = bounds.center().y - height * 0.5 + offset * zoom;
                    // A shrinking trigger can briefly be narrower than the outgoing
                    // line. Clip the ink before the chevrons without re-shaping it.
                    let end = bounds.right() - (SPACE_COMPACT + ICON_PICKER * 0.7) * unit;
                    let mut clip = bounds;
                    clip.size.width =
                        (ink_x(bounds.center().x, end, press) - bounds.left()).max(Pixels::ZERO);
                    let slot = Bounds::new(point(x, y), gpui_kit::size(line.width, height));
                    window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
                        layer.paint(line, slot, window, cx);
                    });
                },
            )
            .absolute()
            .inset_0();
            div().absolute().inset_0().opacity(alpha).child(line)
        });
        div()
            .absolute()
            .inset_0()
            .overflow_hidden()
            .children(lines)
            .children(self.labels.tick())
            .child(up_down(arrow, press, unit))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
