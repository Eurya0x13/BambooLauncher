// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
//! CPU-side kernels for MochiAxisBlur and MochiBlurTransitions.Subtle.
//! Only a moving handle or a fading glyph needs multiple vector contours.

use super::*;
use gpui_kit::{Background, LineCap, LineJoin, PathStyle};

fn sigma(radius: f32, dpi: f32) -> f32 {
    let pixels = radius * dpi;
    if pixels < 0.75 {
        return 0.;
    }
    (0.57735 * (pixels * 2.).round() * 0.5 + 0.5) / dpi
}

pub(super) fn thumb(cap: Capsule, ink: Background, rate: f32, scale: f32, window: &mut Window) {
    let deviation = sigma(3. * rate * scale, window.scale_factor());
    if deviation == 0. {
        cap.paint_thumb(ink, window);
        return;
    }

    // Integrate a horizontal Gaussian as nested contours. Each step adds its
    // probability mass to the previous coverage, keeping the opaque core solid.
    let mut coverage = 0.;
    for i in (-5..=5).rev() {
        let z = i as f32 * 0.5;
        let x = 0.25 - z;
        let cdf = 0.5 + 0.5 * (0.7978846 * x * (1. + 0.044715 * x * x)).tanh();
        let next = if i == -5 { 1. } else { cdf };
        let alpha = (next - coverage) / (1. - coverage);
        coverage = next;

        let width = cap.width + 2. * z * deviation;
        if width > 0. {
            let band = Capsule {
                width: width.max(cap.height),
                sx: cap.sx * (width / cap.height).min(1.),
                ..cap
            };
            band.paint_thumb(ink.opacity(alpha), window);
        }
    }
}

pub(super) fn check(cap: Capsule, color: Hsla, progress: f32, scale: f32, window: &mut Window) {
    let p = progress.clamp(0., 1.);
    let unit = f32::from(ICON_SMALL) * scale * (0.96 + 0.04 * p) / 24.;

    // Same 24-unit view box as IconName::Check. Keep the icon independent of the
    // handle's speed stretch and soften its stroke only during the Subtle transition.
    subtle_stroke(
        2. * unit,
        p,
        scale,
        window.scale_factor(),
        |width, alpha| {
            let mut path = PathBuilder::stroke(px(width));
            if let PathStyle::Stroke(style) = &mut path.style {
                style.line_cap = LineCap::Round;
                style.line_join = LineJoin::Round;
            }
            path.move_to(cap.at(8. * unit, -6. * unit));
            path.line_to(cap.at(-3. * unit, 5. * unit));
            path.line_to(cap.at(-8. * unit, 0.));
            if let Ok(shape) = path.build() {
                window.paint_path(shape, color.opacity(alpha));
            }
        },
    );
}

// Both M3 controls reveal their checkmark with MochiBlurTransitions.Subtle.
pub(in crate::design_system::controls) fn subtle_stroke(
    width: f32,
    p: f32,
    scale: f32,
    dpi: f32,
    mut stroke: impl FnMut(f32, f32),
) {
    let unit = width * 0.5;
    let opacity = smooth(p / 0.86);
    let blur = sigma(3.5 * (1. - p.powf(1.6)) * scale, dpi);
    if blur == 0. || opacity < 0.01 || p >= 0.997 {
        stroke(2. * unit, opacity);
    } else {
        let peak = opacity * unit / (unit * unit + blur * blur).sqrt();
        stroke(2. * unit + 4. * blur, peak * 0.16);
        stroke(2. * unit + 2. * blur, peak * 0.42);
        stroke(2. * unit, peak * 0.55);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn axis_blur_starts_at_three_quarters_of_a_device_pixel() {
        assert_eq!(sigma(0.37, 2.), 0.);
        assert_eq!(sigma(0.375, 2.), sigma(0.5, 2.));
        assert!((sigma(3., 1.) - 2.23205).abs() < 1e-5);
    }
}
