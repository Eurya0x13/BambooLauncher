// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
//! M3Switch / M3Slider use the thumb's speed for a horizontal 0..3 dp blur.
//! Integrate the 1D kernel across the handle, keeping the rail and focus ring sharp.
use super::super::{Continuous as _, Curve};
use gpui_kit::{Bounds, Div, Hsla, ParentElement as _, Styled, canvas, div, point, px, size};

const BANDS: usize = 12;

/// Standard normal CDF. A smooth approximation avoids a texture and a readback.
fn cdf(x: f32) -> f32 {
    0.5 + 0.5 * (0.7978846 * x * (1. + 0.044715 * x * x)).tanh()
}

/// Integrate both edges. A fast 2 dp slider handle should become translucent
/// through its center, whereas the middle of a 24 dp switch thumb stays solid.
fn bands(half: f32, sigma: f32) -> [(f32, f32); BANDS] {
    let far = half + 3. * sigma;
    let near = (half - 3. * sigma).max(0.);
    let step = (far - near) / BANDS as f32;
    let mut covered = 0.;
    std::array::from_fn(|index| {
        let extent = far - (index as f32 + 0.5) * step;
        // The last band covers the whole core, including the center of wide thumbs.
        let x = if index + 1 == BANDS {
            0.
        } else {
            extent - 0.5 * step
        };
        let alpha = cdf((half - x) / sigma) - cdf((-half - x) / sigma);
        // Invert src-over so that the nested bands add up to this coverage.
        let layer = ((alpha - covered) / (1.0_f32 - covered).max(0.00001)).clamp(0., 1.);
        covered = alpha;
        (extent, layer)
    })
}

pub(crate) fn moving_thumb(color: Hsla, rate: f32) -> Div {
    let face = div().relative();
    if rate <= 0.01 {
        return face.bg(color).g2(Curve::Pill);
    }

    face.child(
        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                let radius = 3. * rate.min(1.) * f32::from(window.rem_size()) / 16.;
                let sigma = 0.57735 * radius + 0.5 / window.scale_factor();
                let half = f32::from(bounds.size.width) * 0.5;
                let height = bounds.size.height;
                for (extent, alpha) in bands(half, sigma) {
                    let rect = Bounds::new(
                        point(bounds.center().x - px(extent), bounds.top()),
                        size(px(extent * 2.), height),
                    );
                    let edge = px(extent.min(half)).min(height * 0.5);
                    Curve::Uniform(edge).paint(rect, color.opacity(alpha), window);
                }
            },
        )
        .absolute()
        .inset_0(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thin_handles_fade_but_switch_centers_remain_opaque() {
        for half in [1., 2., 8., 12.] {
            let samples = bands(half, 2.);
            let mut covered = 0.;
            let mut previous = f32::INFINITY;
            for (extent, layer) in samples {
                assert!(extent > 0. && extent < previous);
                assert!((0. ..=1.).contains(&layer));
                previous = extent;
                covered += (1. - covered) * layer;
            }
            assert!((covered - (2. * cdf(half / 2.) - 1.)).abs() < 0.001);
        }
    }
}
