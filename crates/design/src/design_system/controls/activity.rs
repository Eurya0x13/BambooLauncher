// Copyright 2026, mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// Adapted from M3LoadingIndicatorDefaults.kt and MochiMorphIndicator.kt for BambooLauncher.
// Use sampled radial profiles, GPUI paths and the launcher's spring in a fixed icon slot.

use std::{f32::consts::TAU, sync::LazyLock, time::Instant};

use gpui_kit::{Hsla, IntoElement, PathBuilder, Pixels, Styled as _, canvas, point};

use super::super::{spring_progress, tokens::*};

const SAMPLES: usize = 72;
const SHAPES: usize = 7;
type Profile = [[f32; 2]; SAMPLES];

// The same ray index identifies corresponding points on every outline. All seven outlines
// fit the unit circle, so neither interpolation nor rotation can resize the status row.
static PROFILES: LazyLock<[Profile; SHAPES]> = LazyLock::new(|| {
    std::array::from_fn(|shape| {
        std::array::from_fn(|i| {
            let angle = TAU * i as f32 / SAMPLES as f32;
            let (y, x) = angle.sin_cos();
            let lobes = |n: f32, d: f32| 1. - d * (1. - (angle * n).cos());
            let radius = match shape {
                0 => lobes(8., 0.13),
                1 => lobes(9., 0.055),
                2 => lobes(5., 0.08),
                3 => (x.powi(4) + (y / 0.58).powi(4)).powf(-0.25).min(1.),
                4 => lobes(12., 0.09),
                5 => lobes(4., 0.12),
                _ => (x * x + (y / 0.7).powi(2)).sqrt().recip(),
            };
            [x * radius, y * radius]
        })
    })
});

fn outline(seconds: f64) -> Profile {
    let step = seconds / MOTION_MORPH.as_secs_f64();
    let progress = spring_progress(step.fract() as f32);
    let index = step as usize % SHAPES;
    let turn = (seconds / MOTION_MORPH_ROTATION.as_secs_f64()).fract() as f32;
    let angle = TAU * (turn + (step.floor() as usize % 4) as f32 / 4. + progress / 4.);
    let (sin, cos) = angle.sin_cos();
    let from = &PROFILES[index];
    let to = &PROFILES[(index + 1) % SHAPES];

    std::array::from_fn(|i| {
        let [x, y] = from[i];
        let x = x + (to[i][0] - x) * progress;
        let y = y + (to[i][1] - y) * progress;
        [x * cos - y * sin, y * cos + x * sin]
    })
}

pub(in super::super) fn indicator(ink: Hsla) -> impl IntoElement + gpui_kit::Styled {
    canvas(
        |_, window, cx| {
            let start = window.use_keyed_state("loading-morph", cx, |_, _| Instant::now());
            start.read(cx).elapsed().as_secs_f64()
        },
        move |bounds, elapsed, window, cx| {
            let visible = bounds.intersect(&window.content_mask().bounds);
            if visible.size.width <= Pixels::ZERO || visible.size.height <= Pixels::ZERO {
                return;
            }
            let profile = if window.is_window_active() && !cx.reduce_motion() {
                window.request_animation_frame();
                outline(elapsed)
            } else {
                PROFILES[0]
            };
            let radius = bounds.size.width.min(bounds.size.height) / 2.;
            let center = bounds.center();
            let at = |[x, y]: [f32; 2]| center + point(radius * x, radius * y);
            let mut path = PathBuilder::fill();
            path.move_to(at(profile[0]));
            for p in &profile[1..] {
                path.line_to(at(*p));
            }
            path.close();
            if let Ok(shape) = path.build() {
                window.paint_path(shape, ink);
            }
        },
    )
    .flex_none()
}

#[test]
fn rotating_profiles_keep_the_slot_and_join_across_the_sequence_boundary() {
    for tick in 0..=SHAPES * 4 {
        let time = MOTION_MORPH.as_secs_f64() * tick as f64;
        let before = outline((time - 1e-6).max(0.));
        let after = outline(time + 1e-6);
        for ([a, b], [x, y]) in before.into_iter().zip(after) {
            assert!(x * x + y * y <= 1.00001);
            assert!((x - a).abs() + (y - b).abs() < 0.001);
        }
    }
}
