use gpui_kit::{
    BoxShadow, Div, FontWeight, Hsla, ParentElement as _, Pixels, Rems, SharedString, Size, Styled,
    point, px, rems, rgb, rgba, size,
};

pub fn ui_length(length: Pixels) -> Rems {
    rems(f32::from(length) / 16.)
}

/// Desktop content edges in unscaled layout units, measured inside the safe area.
pub fn desktop_gutter(width: f32) -> f32 {
    let minimum = (width * 0.04).clamp(logical::SPACE_S3, MEASURE_GUTTER_MAX);
    minimum.max((width - MEASURE_CONTENT_MAX) * 0.5)
}

/// A phone held sideways. Takes the safe viewport in dp, before any UI scale.
pub fn short_landscape(width: f32, height: f32) -> bool {
    width > height && height <= f32::from(COMPACT_HEADER_HEIGHT)
}

/// The density of a touch window. The user's own scale multiplies it.
pub fn landscape_density(width: f32, height: f32) -> f32 {
    if short_landscape(width, height) {
        SHORT_LANDSCAPE_DENSITY
    } else {
        1.
    }
}

/// What the safe area still lacks to keep touch content above the home indicator.
pub fn indicator_clearance(safe_bottom: Pixels) -> Pixels {
    (px(MEASURE_HOME_INDICATOR) - safe_bottom).max(Pixels::ZERO)
}

pub struct TextStyle {
    pub size: Pixels,
    pub line_height: Pixels,
    weight: FontWeight,
}

impl TextStyle {
    pub fn apply<T: Styled>(&self, element: T) -> T {
        self.apply_scaled(element, 1.0)
    }

    pub fn apply_scaled<T: Styled>(&self, element: T, scale: f32) -> T {
        element
            .text_size(ui_length(self.size * scale))
            .line_height(ui_length(self.line_height * scale))
            .font_weight(self.weight)
    }

    pub fn centered_label(&self, element: Div, label: impl Into<SharedString>, scale: f32) -> Div {
        let label = label.into();

        let lift = inline_label_lift(&label);
        self.apply_scaled(element.relative().top(-(self.size * scale * lift)), scale)
            .child(label)
    }
}

/// Optical correction in em for labels beside centered icons.
pub fn inline_label_lift(label: &str) -> f32 {
    // A single line's font metrics include space outside the visible glyphs.
    // CJK fallback fonts need a larger correction than Google Sans.
    let cjk = label.chars().any(|character| {
        matches!(
            character,
            '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}' | '\u{ac00}'..='\u{d7af}'
                | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{323af}'
        )
    });

    if cjk {
        INLINE_CENTER_CJK_EM
    } else {
        INLINE_CENTER_LATIN_EM
    }
}

include!(concat!(env!("OUT_DIR"), "/design_tokens.rs"));

/// Toolbar fields align with the adjacent standard buttons on every platform.
pub const TOOLBAR_FIELD_HEIGHT: Pixels = BUTTON_MEDIUM;

impl Palette {
    /// Keep the same spacing on desktop without painting a decorative line.
    pub fn divider(self) -> Hsla {
        if cfg!(target_os = "android") {
            self.border
        } else {
            gpui_kit::transparent_black()
        }
    }

    /// The outline of a raised touch surface. It follows the border role of each palette.
    pub fn hairline(self) -> Hsla {
        self.border.opacity(0.7)
    }

    /// Menus and controls over scenery share a bright, opaque surface.
    pub fn floating_surface(self) -> Hsla {
        if self.canvas.l < 0.5 {
            self.surface_raised
        } else {
            self.surface.blend(gpui_kit::white().opacity(0.8))
        }
    }

    /// Reserve the accent for selected controls and interaction feedback.
    pub fn control_surface(self) -> Hsla {
        self.surface_raised
    }

    /// Preserve explicit colors and wallpaper opacity when resolving a field background.
    pub fn field_surface(self, background: Option<Hsla>) -> Hsla {
        let base = background.unwrap_or(self.surface);
        if base.a == 0. {
            return base;
        }

        if base == self.surface.opacity(base.a) || base == self.surface_raised.opacity(base.a) {
            self.control_surface().opacity(base.a)
        } else {
            base
        }
    }

    /// Neutral controls settle on exactly the same colors as the navigation strip.
    pub fn state_layer(self, base: Hsla, hover: f32, pressed: f32) -> Hsla {
        let mut fill = base
            .blend(self.surface_hover.opacity(hover))
            .blend(self.surface_pressed.opacity(pressed));
        fill.a = base.a;
        fill
    }

    /// Keep the selected tint visible under pointer feedback.
    pub fn accent_layer(self, base: Hsla, hover: f32, pressed: f32) -> Hsla {
        let hover = 0.08 * hover.clamp(0., 1.);
        let amount = hover + (0.12 - hover) * pressed.clamp(0., 1.);

        base.blend(self.accent.opacity(amount))
    }
}

#[cfg(all(test, not(target_os = "android")))]
mod tests {
    use super::*;

    #[test]
    fn neutral_fields_use_the_raised_surface_without_accent_tint() {
        for colors in [Palette::light(), Palette::dark()] {
            let rest = colors.surface_raised;
            assert_eq!(colors.control_surface(), rest);
            assert_eq!(colors.field_surface(None), rest);
            assert_eq!(colors.field_surface(Some(colors.surface)), rest);
            assert_eq!(
                colors.field_surface(Some(colors.surface_raised.opacity(0.6))),
                rest.opacity(0.6)
            );
            assert_eq!(colors.field_surface(Some(colors.accent)), colors.accent);
            for base in [rest, colors.floating_surface(), colors.surface] {
                assert_eq!(colors.state_layer(base, 1., 0.), colors.surface_hover);
                assert_eq!(colors.state_layer(base, 1., 1.), colors.surface_pressed);
                assert_eq!(
                    colors.state_layer(base.opacity(0.6), 1., 0.),
                    colors.surface_hover.opacity(0.6)
                );
            }
            let active = colors.accent_layer(colors.surface_selected, 1., 0.);
            assert_ne!(active, colors.surface_hover);
        }
    }

    #[test]
    fn only_short_landscape_windows_are_denser() {
        let limit = f32::from(COMPACT_HEADER_HEIGHT);
        assert_eq!(landscape_density(773., 360.), SHORT_LANDSCAPE_DENSITY);
        assert_eq!(landscape_density(900., limit), SHORT_LANDSCAPE_DENSITY);
        assert_eq!(landscape_density(900., limit + 1.), 1.);
        assert_eq!(landscape_density(1280., 800.), 1.);
        assert_eq!(landscape_density(360., 773.), 1.);
        assert_eq!(landscape_density(360., 360.), 1.);
    }

    #[test]
    fn the_dense_phone_window_still_fits_every_landscape_stage() {
        let width = 773. / landscape_density(773., 360.);
        let height = 360. / landscape_density(773., 360.);
        assert!(width >= BREAKPOINT_LANDSCAPE_WIDTH && height >= BREAKPOINT_LANDSCAPE_HEIGHT);
        assert!(width >= BREAKPOINT_DETAIL_WIDTH && height >= BREAKPOINT_DETAIL_HEIGHT);
        // The wider logical window must not leave the short account and resource layouts.
        assert!(height < BREAKPOINT_ACCOUNT_SHORT);
        assert!(height <= BREAKPOINT_RESOURCE_HEIGHT);
    }

    #[test]
    fn indicator_clearance_never_adds_to_a_physical_inset() {
        let total = |safe: Pixels| safe + indicator_clearance(safe);
        assert_eq!(total(Pixels::ZERO), px(MEASURE_HOME_INDICATOR));
        assert_eq!(total(px(3.)), px(MEASURE_HOME_INDICATOR));
        assert_eq!(total(px(24.)), px(24.));
        // The indicator starts 353 dp down the 360 dp reference phone.
        assert!(360. - MEASURE_HOME_INDICATOR < 353.);
        assert!(MEASURE_TOUCH_CONTENT_FLOOR > MEASURE_HOME_INDICATOR);
    }

    #[test]
    fn raised_surfaces_stay_quieter_than_menus() {
        for colors in [Palette::light(), Palette::dark()] {
            let ambient = ambient_shadow(colors.shadow);
            let popover = popover_shadow(colors.shadow);
            assert!(ambient.blur_radius < popover.blur_radius);
            assert!(ambient.offset.y < popover.offset.y);
            assert!(colors.hairline().a < colors.border.a);
            assert!(colors.hairline().a > 0.);
        }
    }

    #[test]
    fn panel_controls_are_distinct_from_floating_menus_in_day_mode() {
        let day = Palette::light();
        let night = Palette::dark();
        assert!(day.floating_surface().l >= day.surface.l);
        assert!(day.surface.l - day.control_surface().l > 0.04);
        assert_ne!(
            day.field_surface(Some(day.floating_surface())),
            day.control_surface()
        );
        assert_eq!(night.control_surface(), night.surface_raised);
        assert_eq!(night.floating_surface(), night.surface_raised);
    }
}
