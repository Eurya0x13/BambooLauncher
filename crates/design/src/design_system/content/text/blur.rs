// Copyright 2026, mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
//! MochiBlurTransition.kt and MochiCachedBlur.kt (8cecc3d1), full-resolution text path.
use crate::design_system::smooth;

/// GPUI's Gaussian kernel takes a standard deviation in device pixels. TextLayer
/// applies the display density when painting, so return the equivalent logical sigma.
fn sigma(radius: f32, density: f32) -> f32 {
    let pixels = radius * density;
    if density <= 0. || !pixels.is_finite() || pixels < 0.15 {
        return 0.;
    }

    // The native backend cannot interpolate a quantized radius with a sharp glyph.
    // Taper the half-pixel bias continuously over the last physical pixel.
    if pixels < 1. {
        return (0.57735 * pixels + 0.5 * smooth(pixels)) / density;
    }
    // Match continuousPlan's finer steps near sharp focus. Unlike a panel,
    // a text line stays at native resolution throughout the transition.
    let steps = if pixels < 2. { 8. } else { 4. };
    let quantized = (pixels * steps).round() / steps;
    (0.57735 * quantized + 0.5) / density
}

/// Keep the mask's 3σ padding constant across all frames of this transition.
pub(super) fn max_sigma(radius_dp: f32, unit: f32, density: f32) -> f32 {
    sigma(radius_dp * unit, density)
}

/// Alpha and focus always follow the same spring sample. Keep thin strokes
/// opaque for the last part of the focus change, including after a reversal.
pub(super) fn sample(p: f32, radius_dp: f32, unit: f32, density: f32) -> (f32, f32) {
    let p = p.clamp(0., 1.);
    let alpha = smooth(p / 0.86);
    let blur = if alpha < 0.01 || p >= 0.997 {
        0.
    } else {
        sigma(radius_dp * unit * (1. - p.powf(1.6)), density)
    };
    (alpha, blur)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_blur_uses_physical_radius_and_logical_sigma() {
        assert_eq!(sigma(0., 1.), 0.);
        assert_eq!(sigma(0.149, 1.), 0.);
        assert!(sigma(0.15, 1.) < 0.15);
        assert_eq!(sigma(1.13, 1.), 0.57735 * 1.125 + 0.5);
        assert_eq!(sigma(2.13, 1.), 0.57735 * 2.25 + 0.5);
        assert_eq!(sigma(0.1, 2.) * 2., sigma(0.2, 1.));
        assert_eq!(sigma(7., 0.), 0.);
        assert_eq!(sigma(f32::NAN, 2.), 0.);
    }

    #[test]
    fn final_pixel_converges_without_a_half_pixel_blur_floor() {
        for density in [1., 1.25, 2.] {
            let mut previous = 0.;
            for i in 15..=100 {
                let radius = i as f32 / 100.;
                let physical = sigma(radius / density, density) * density;
                if i > 16 {
                    assert!((0.0..0.015).contains(&(physical - previous)));
                }
                previous = physical;
            }
        }
    }

    #[test]
    fn text_blur_protects_thin_strokes_and_stops_at_rest() {
        assert_eq!(sample(-0.1, 7., 1., 1.), (0., 0.));
        assert_eq!(sample(0.43, 7., 1., 1.).0, 0.5);
        let (alpha, detail) = sample(0.86, 3.5, 1., 1.);
        let (_, normal) = sample(0.86, 7., 1., 1.);
        assert_eq!(alpha, 1.);
        assert!(detail > 0. && detail < normal);
        assert_eq!(sample(0.997, 7., 2., 4.), (1., 0.));
        assert_eq!(sample(1.1, 7., 1., 1.), (1., 0.));
    }

    #[test]
    fn text_blur_never_outgrows_the_cached_mask_at_fractional_scale() {
        for density in [1., 1.25, 1.5, 2., 3.] {
            for radius in [3.5, 5., 7.] {
                let limit = max_sigma(radius, 1.2, density);
                let mut previous = limit;
                for step in 6..=100 {
                    let (_, sigma) = sample(step as f32 / 100., radius, 1.2, density);
                    assert!(sigma <= previous);
                    previous = sigma;
                }
            }
        }
    }
}
