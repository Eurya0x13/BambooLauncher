//! M3SwitchDefaults uses fixed disabled colors and Compose's Oklab interpolation.
use super::*;
use crate::design_system::theme::contrast;
use gpui_kit::Rgba;

pub(super) struct Ink {
    pub track: Hsla,
    pub border: Hsla,
    pub thumb: Hsla,
    pub icon: Hsla,
}

impl Ink {
    pub fn new(c: Palette, disabled: bool, checked: bool, t: f32, show_icon: bool) -> Self {
        let off = c.switch_off();
        if disabled {
            let on = c.surface.blend(c.text.opacity(0.12));
            let mark = c.surface.blend(c.text.opacity(0.38));
            return Self {
                track: if checked {
                    on
                } else {
                    c.surface.blend(off.opacity(0.12))
                },
                border: on.opacity(f32::from(!checked)),
                thumb: if checked { c.surface } else { mark },
                icon: mark,
            };
        }

        // Avoid contrast calculations for unused endpoint colors and optional glyphs.
        let off_thumb = if t < 1. {
            switch_off_ink(c, off)
        } else {
            c.on_accent
        };
        let icon = if show_icon {
            let off_icon = readable(off, off_thumb, c.text);
            let on_icon = readable(c.on_primary_container, c.on_accent, c.accent);
            oklab(off_icon, on_icon, t)
        } else {
            c.text
        };
        Self {
            track: oklab(off, c.accent, t),
            border: c.outline.opacity(1. - t),
            thumb: oklab(off_thumb, c.on_accent, t),
            icon,
        }
    }
}

fn readable(color: Hsla, base: Hsla, fallback: Hsla) -> Hsla {
    let ink = base.blend(color);
    if contrast(ink, base) >= 3. {
        ink
    } else {
        fallback
    }
}

// Oklab is a linear transform of the cube roots of LMS. Interpolating those roots
// directly cancels the transform with its inverse. Coefficients match shaders.wgsl.
fn oklab(from: Hsla, to: Hsla, t: f32) -> Hsla {
    if t <= 0. || from == to {
        return from;
    }
    if t >= 1. {
        return to;
    }
    let linear = |v: f32| {
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    let srgb = |v: f32| {
        let v = v.clamp(0., 1.);
        if v <= 0.0031308 {
            v * 12.92
        } else {
            1.055 * v.powf(1. / 2.4) - 0.055
        }
    };
    let lms = |color: Hsla| {
        let rgb = color.to_rgb();
        let [r, g, b] = [rgb.r, rgb.g, rgb.b].map(linear);
        [
            0.41222146 * r + 0.53633255 * g + 0.051445995 * b,
            0.2119035 * r + 0.6806995 * g + 0.10739696 * b,
            0.08830246 * r + 0.28171885 * g + 0.6299787 * b,
        ]
        .map(f32::cbrt)
    };
    let a = lms(from);
    let b = lms(to);
    let [l, m, s] = std::array::from_fn(|i| (a[i] + (b[i] - a[i]) * t).powi(3));
    Rgba {
        r: srgb(4.0767417 * l - 3.3077116 * m + 0.23096994 * s),
        g: srgb(-1.268438 * l + 2.6097574 * m - 0.3413194 * s),
        b: srgb(-0.0041960863 * l - 0.7034186 * m + 1.7076147 * s),
        a: from.a + (to.a - from.a) * t,
    }
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn midpoint_interpolates_perceptual_lightness() {
        let grey = oklab(gpui_kit::black(), gpui_kit::white(), 0.5).to_rgb();
        for v in [grey.r, grey.g, grey.b] {
            assert!((v - 0.38857).abs() < 1e-4);
        }
    }

    #[test]
    fn enabled_and_disabled_endpoints_follow_the_palette() {
        for colors in [Palette::light(), Palette::dark()] {
            let on = Ink::new(colors, false, true, 1., false);
            assert_eq!(on.thumb, colors.on_accent);
            assert_eq!(on.track, colors.accent);
            assert_eq!(on.border.a, 0.);
            let off = Ink::new(colors, false, false, 0., false);
            assert!(contrast(off.thumb, off.track) >= 3.);
            let muted = Ink::new(colors, true, true, 0., false);
            assert_eq!(muted.thumb, colors.surface);
            assert_eq!(muted.border.a, 0.);
        }
    }
}
