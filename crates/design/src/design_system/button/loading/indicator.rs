// Copyright 2026, mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// MochiIndicators.kt: eight continuous capsules brighten clockwise over one second.
use super::*;
use std::f32::consts::{FRAC_PI_2, TAU};

fn alpha(phase: f32) -> f32 {
    if phase < 0.1 {
        0.3 + 0.7 * phase / 0.1
    } else if phase < 0.5 {
        1. - 0.7 * (phase - 0.1) / 0.4
    } else {
        0.3
    }
}

pub(super) fn indicator(side: Pixels, ink: Hsla) -> impl IntoElement {
    canvas(
        |_, window, cx| {
            let start = window.use_keyed_state("activity-phase", cx, |_, _| Instant::now());
            start.read(cx).elapsed().as_secs_f64().fract() as f32
        },
        move |bounds, phase, window, cx| {
            let r = f32::from(bounds.size.width.min(bounds.size.height)) * 0.5;
            if r <= 0. || !bounds.intersects(&window.content_mask().bounds) {
                return;
            }
            let phase = if !cx.reduce_motion() && window.is_window_active() {
                window.request_animation_frame();
                phase
            } else {
                0.
            };
            let center = bounds.center();
            for i in 0..8 {
                let t = i as f32 / 8.;
                let (sin, cos) = (t * TAU - FRAC_PI_2).sin_cos();
                let mut path = PathBuilder::fill();
                let mut first = true;
                Curve::trace_pill(r * 0.6, r * 0.25, |x, y| {
                    let x = x + r * 0.7;
                    let p = center + point(px(x * cos - y * sin), px(x * sin + y * cos));
                    if first {
                        path.move_to(p);
                        first = false;
                    } else {
                        path.line_to(p);
                    }
                });
                path.close();
                if let Ok(path) = path.build() {
                    window.paint_path(path, ink.opacity(alpha((phase - t).rem_euclid(1.))));
                }
            }
        },
    )
    .size(ui_length(side))
    .flex_none()
}

#[test]
fn a_spoke_brightens_then_rests_for_half_the_cycle() {
    assert_eq!(alpha(0.), 0.3);
    assert_eq!(alpha(0.1), 1.);
    assert!((alpha(0.3) - 0.65).abs() < 1e-5);
    assert_eq!(alpha(0.5), 0.3);
    assert_eq!(alpha(0.999), 0.3);
}
