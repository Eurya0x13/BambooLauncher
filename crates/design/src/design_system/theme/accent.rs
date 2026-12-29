//! NothingColors.kt (mochi-compose 8cecc3d1) separates neutral surfaces from emphasis.
//! Bamboo uses the saved RGB in place of Nothing red. Only its lightness may need
//! adjustment, and foreground ink has different contrast requirements from a fill.
use super::{Appearance, Hsla, Palette, luminance};
use crate::design_system::tokens::DEFAULT_THEME_SEED;
use gpui_kit::rgb;

impl Appearance {
    /// A saved accent never recolors paper, ordinary labels, or status colors.
    pub fn palette_for(self, accent: Option<u32>) -> Palette {
        let mut c = self.default_palette();
        let Some(seed) = accent.filter(|&value| value != DEFAULT_THEME_SEED) else {
            return c;
        };
        let source = Hsla::from(rgb(seed));
        let dark = matches!(self, Self::Dark);

        // White lettering on the primary fill and a visible control on dark cards.
        let ceiling = (luminance(c.on_accent) + 0.05) / 4.5 - 0.05;
        let floor = if dark {
            (luminance(c.surface) + 0.05) * 3. - 0.05
        } else {
            0.
        };
        c.accent = fit(source, floor, ceiling);
        let level = luminance(c.accent);
        let end = if level - floor > ceiling - level {
            floor
        } else {
            ceiling
        };
        let state = |amount: f32| {
            let target = level + (end - level) * amount;
            fit(c.accent, target, target)
        };
        c.accent_hover = state(0.12);
        c.accent_pressed = state(0.24);
        c.memory_allocated = c.accent;

        // A pressed selection is the most demanding background for small text.
        let pressed = c.accent_layer(c.surface_selected, 0., 1.);
        let background = luminance(pressed) + 0.05;
        c.accent_ink = if dark {
            fit(source, background * 4.5 - 0.05, 1.)
        } else {
            fit(source, 0., background / 4.5 - 0.05)
        };
        c.focus_ring = c.accent_ink;
        c.on_selected = c.accent_ink;
        c
    }
}

/// HSL lightness is monotonic in relative luminance at fixed hue and saturation.
/// Keep the passing side of the bracket even for colors right at a contrast limit.
fn fit(source: Hsla, low: f32, high: f32) -> Hsla {
    let level = luminance(source);
    if (low..=high).contains(&level) {
        return source;
    }
    let lighten = level < low;
    let mut pass = Hsla {
        l: f32::from(lighten),
        ..source
    };
    let mut fail = source;
    for _ in 0..14 {
        let mid = Hsla {
            l: (fail.l + pass.l) * 0.5,
            ..source
        };
        let y = luminance(mid);
        if (lighten && y >= low) || (!lighten && y <= high) {
            pass = mid;
        } else {
            fail = mid;
        }
    }
    pass
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::design_system::theme::contrast;

    #[test]
    fn custom_accents_leave_surfaces_and_semantic_colors_unchanged() {
        for mode in [Appearance::Light, Appearance::Dark] {
            let base = mode.default_palette();
            let neutral = |c: Palette| {
                [
                    c.canvas,
                    c.shell,
                    c.surface,
                    c.surface_raised,
                    c.surface_bright,
                    c.surface_highest,
                    c.surface_selected,
                    c.secondary_container,
                    c.surface_hover,
                    c.surface_pressed,
                    c.surface_disabled,
                    c.outline,
                    c.border,
                    c.text,
                    c.secondary_label,
                    c.text_muted,
                ]
            };
            for seed in [0, 0xffffff, 0x1e6ef4, 0xc94064, 0xffec00] {
                let c = mode.palette_for(Some(seed));
                assert_eq!(neutral(c), neutral(base));
                for color in neutral(c) {
                    assert_eq!(color.s, 0.);
                }
                assert_eq!(
                    [c.warning, c.danger, c.success],
                    [base.warning, base.danger, base.success]
                );
                assert_ne!(c.accent, base.accent);
                assert_eq!(c.memory_allocated, c.accent);
                assert_ne!(c.accent, c.accent_hover);
                assert_ne!(c.accent_hover, c.accent_pressed);
                assert!(contrast(c.on_selected, c.accent_layer(c.surface_selected, 0., 1.)) >= 4.5);
            }
        }
    }

    #[test]
    fn an_already_readable_source_is_preserved_exactly() {
        let seed = 0x287c66;
        for mode in [Appearance::Light, Appearance::Dark] {
            assert_eq!(mode.palette_for(Some(seed)).accent, rgb(seed).into());
        }
    }
}
