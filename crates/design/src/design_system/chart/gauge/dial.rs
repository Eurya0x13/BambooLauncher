// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
//! Round strokes and tick geometry from MochiGauge.kt and MochiProgressRing.kt.
use super::*;
use gpui_kit::{LineCap, PathBuilder, PathStyle, Point, point, px};
use std::f32::consts::PI;

const TICKS: usize = 11;
const SWEEP: f32 = PI * 1.5;
const START: f32 = PI * 0.75;

fn direction(fraction: f32) -> (f32, f32) {
    let (sin, cos) = (START + SWEEP * fraction).sin_cos();
    (cos, sin)
}

fn stroke(width: Pixels) -> PathBuilder {
    let mut path = PathBuilder::stroke(width);
    if let PathStyle::Stroke(style) = &mut path.style {
        style.line_cap = LineCap::Round;
    }
    path
}

pub(super) fn paint(
    bounds: Bounds<Pixels>,
    width: Pixels,
    fraction: f32,
    color: Hsla,
    ticks: Hsla,
    window: &mut Window,
) {
    let rem = window.rem_size();
    let scaled = |logical| ui_length(logical).to_pixels(rem);
    let width = scaled(width);
    let half = bounds.size.width.min(bounds.size.height) * 0.5;
    let radius = half - width * 0.5;
    if radius <= Pixels::ZERO || width <= Pixels::ZERO {
        return;
    }
    let center = bounds.center();
    let at = |(x, y): (f32, f32), r: Pixels| -> Point<Pixels> { center + point(r * x, r * y) };
    let start = at(direction(0.), radius);
    for (amount, ink) in [(1., color.opacity(TRACK_ALPHA)), (fraction, color)] {
        if amount <= 0. {
            continue;
        }
        let mut path = stroke(width);
        path.move_to(start);
        path.arc_to(
            point(radius, radius),
            px(0.),
            SWEEP * amount > PI,
            true,
            at(direction(amount), radius),
        );
        if let Ok(path) = path.build() {
            window.paint_path(path, ink);
        }
    }

    let outer = half - width - scaled(SPACE_TIGHT);
    if outer <= Pixels::ZERO {
        return;
    }
    // Batch marks of equal width into one stroke. Ends and midpoint are major ticks.
    let mut major = stroke(scaled(METRIC_GAUGE_MAJOR_WIDTH));
    let mut minor = stroke(scaled(STROKE_CONTROL));
    for index in 0..TICKS {
        let (path, length) = if index % 5 == 0 {
            (&mut major, METRIC_GAUGE_MAJOR_LENGTH)
        } else {
            (&mut minor, METRIC_GAUGE_MINOR_LENGTH)
        };
        let vector = direction(index as f32 / (TICKS - 1) as f32);
        path.move_to(at(vector, (outer - scaled(length)).max(Pixels::ZERO)));
        path.line_to(at(vector, outer));
    }
    for path in [major, minor] {
        if let Ok(path) = path.build() {
            window.paint_path(path, ticks.opacity(0.45));
        }
    }
}

#[test]
fn dial_opens_at_the_bottom_with_midpoint_at_the_top() {
    let (left, start) = direction(0.);
    let (right, end) = direction(1.);
    let (x, y) = direction(0.5);
    assert!(left < 0. && right > 0. && start > 0.);
    assert!((start - end).abs() < 1e-6);
    assert!((left + right).abs() < 1e-6);
    assert!(x.abs() < 1e-6 && (y + 1.).abs() < 1e-6);
}
