use std::borrow::Cow;

use gpui_kit::component::scroll::ScrollbarMode;
use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::{App, Global, Hsla, transparent_black};

#[cfg(target_os = "android")]
use super::tokens::{COMPACT_PAGE_PADDING, LINEAR_TRACK_HEIGHT};
use super::tokens::{Palette, RADIUS_NONE, TEXT_BODY};

const UI_FONT: &str = "Google Sans";
const MONO_FONT: &str = "Google Sans Code";

#[cfg(target_os = "android")]
pub fn init_android_theme(cx: &mut App) {
    use gpui_kit::component::ThemeRegistry;

    // Kit probes its desktop mono family during init, before Appearance::apply.
    // Android may have none of GPUI's fallback families, so seed both fonts first.
    register_fonts(cx);
    let mut theme = Theme::default();
    theme.font_family = UI_FONT.into();
    theme.mono_font_family = MONO_FONT.into();
    cx.set_global(theme);
    gpui_kit::init(cx);

    // Pre-seeding skips the registry defaults normally installed by Theme::change.
    let registry = ThemeRegistry::global(cx);
    let light = registry.default_light_theme().clone();
    let dark = registry.default_dark_theme().clone();
    let theme = Theme::global_mut(cx);
    theme.light_theme = light;
    theme.dark_theme = dark;
    Appearance::Dark.apply(cx);
}

/// A host compositing over another Surface needs a clear kit root. Components
/// still use the active palette for their own panels and foregrounds.
#[cfg(target_os = "android")]
pub fn use_overlay_background(cx: &mut App) {
    Theme::update(cx, |theme| {
        theme.colors.background = transparent_black();
    });
}

pub fn register_fonts(cx: &App) {
    cx.text_system()
        .add_fonts(vec![
            Cow::Borrowed(include_bytes!(
                "../../../../ui/assets/fonts/google-sans/GoogleSans-Regular.ttf"
            )),
            Cow::Borrowed(include_bytes!(
                "../../../../ui/assets/fonts/google-sans/GoogleSans-Medium.ttf"
            )),
            Cow::Borrowed(include_bytes!(
                "../../../../ui/assets/fonts/google-sans/GoogleSans-SemiBold.ttf"
            )),
            Cow::Borrowed(include_bytes!(
                "../../../../ui/assets/fonts/google-sans-code/GoogleSansCode[wght].ttf"
            )),
            Cow::Borrowed(include_bytes!(
                "../../../../ui/assets/fonts/noto-serif-sc/BambooTitleSerif-Regular.ttf"
            )),
            Cow::Borrowed(include_bytes!(
                "../../../../ui/assets/fonts/noto-serif-sc/BambooTitleSerif-Bold.ttf"
            )),
        ])
        .expect("register bundled interface fonts");
}

#[derive(Clone, Copy)]
pub enum Appearance {
    Dark,
    Light,
}

impl Appearance {
    pub fn current(cx: &App) -> Self {
        match Theme::global(cx).mode {
            ThemeMode::Dark => Self::Dark,
            ThemeMode::Light => Self::Light,
        }
    }

    pub fn apply(self, cx: &mut App) {
        self.apply_palette(self.default_palette(), cx);
    }

    #[cfg(target_os = "android")]
    pub fn sync_native(cx: &App) {
        let colors = palette(cx);
        crate::android::set_native_appearance(
            cx,
            crate::android::StartupAppearance {
                colors: [
                    colors.canvas,
                    colors.surface,
                    colors.border,
                    colors.border_control,
                    colors.text,
                    colors.text_muted,
                    colors.accent,
                    colors.surface_pressed,
                    colors.surface_selected,
                    colors.on_selected,
                    colors.on_accent,
                    colors.danger,
                    colors.surface_raised,
                ]
                .map(android_argb),
                page_padding_dp: COMPACT_PAGE_PADDING.into(),
                track_height_dp: LINEAR_TRACK_HEIGHT.into(),
                reduce_motion: cx.reduce_motion(),
            },
        );
    }

    pub fn apply_palette(self, colors: Palette, cx: &mut App) {
        let mode = match self {
            Self::Dark => ThemeMode::Dark,
            Self::Light => ThemeMode::Light,
        };
        cx.set_global(colors);
        #[cfg(target_os = "android")]
        Self::sync_native(cx);
        Theme::change(mode, None, cx);
        Theme::update(cx, |theme| {
            theme.font_family = UI_FONT.into();
            theme.mono_font_family = MONO_FONT.into();
            theme.font_size = TEXT_BODY.metrics().0;
            // Kit uses a single radius for both the popup and its highlighted row.
            theme.radius = super::tokens::control_radius();
            theme.radius_lg = RADIUS_NONE;
            theme.shadow = false;
            theme.scrollbar_mode = ScrollbarMode::Hover;

            let kit = &mut theme.colors;
            kit.background = colors.canvas;
            kit.foreground = colors.text;
            kit.muted = colors.surface_disabled;
            kit.muted_foreground = colors.text_muted;
            kit.border = colors.border;
            kit.input = colors.border_control;
            kit.caret = colors.text;
            kit.selection = colors.surface_selected;
            kit.accent = colors.surface_selected;
            kit.accent_foreground = colors.on_selected;
            kit.ring = colors.focus_ring;
            kit.popover = colors.floating_surface();
            kit.popover_foreground = colors.text;
            kit.list = colors.floating_surface();
            kit.list_hover = colors.surface_hover;
            kit.list_active = colors.surface_selected;
            kit.list_active_border = colors.accent_ink;
            kit.list_highlight_foreground = colors.accent_ink;
            kit.primary = colors.accent;
            kit.primary_hover = colors.accent_hover;
            kit.primary_active = colors.accent_pressed;
            kit.primary_foreground = colors.on_accent;
            kit.secondary = colors.control_surface();
            kit.secondary_foreground = colors.text;
            kit.scrollbar = transparent_black();
            kit.scrollbar_thumb = colors.border_control;
            kit.scrollbar_thumb_hover = colors.text_muted;
            kit.tab_active = gpui_kit::transparent_black();
            kit.tab_active_foreground = colors.on_selected;
            kit.tab_bar = colors.canvas;
            kit.tab_foreground = colors.secondary_label;
            kit.switch = colors.border_control;
            kit.switch_thumb = gpui_kit::white();
        });
    }

    pub fn default_palette(self) -> Palette {
        match self {
            Self::Dark => Palette::dark(),
            Self::Light => Palette::light(),
        }
    }
}

impl Global for Palette {}

#[cfg(target_os = "android")]
fn android_argb(color: gpui_kit::Hsla) -> i32 {
    u32::from(gpui_kit::Rgba::from(color)).rotate_right(8) as i32
}

mod accent;

/// A dark accent on a dark card, or a pale one on white, cannot carry a small icon.
#[cfg(any(test, not(target_os = "android")))]
pub(super) fn icon_accent(colors: Palette) -> Hsla {
    let surfaces = [colors.canvas, colors.surface, colors.surface_selected];
    let visible = surfaces
        .into_iter()
        .all(|surface| contrast(colors.accent, surface) >= 3.);
    if visible { colors.accent } else { colors.text }
}

pub fn luminance(color: Hsla) -> f32 {
    let rgb = color.to_rgb();
    let linear = |v: f32| {
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };

    linear(rgb.r) * 0.2126 + linear(rgb.g) * 0.7152 + linear(rgb.b) * 0.0722
}

pub(super) fn contrast(a: Hsla, b: Hsla) -> f32 {
    let (a, b) = (luminance(a) + 0.05, luminance(b) + 0.05);
    a.max(b) / a.min(b)
}

pub fn panel_selection_fill(surface: Hsla, colors: Palette) -> Hsla {
    if surface.a < 1. {
        colors.text.opacity(0.12)
    } else {
        colors.surface_selected
    }
}

pub fn palette(cx: &App) -> Palette {
    *cx.global::<Palette>()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selected_content_uses_accent_ink_on_a_neutral_surface() {
        for c in [Palette::light(), Palette::dark()] {
            assert_eq!(c.surface_selected.s, 0.);
            assert_ne!(c.surface_selected, c.surface);
            assert_ne!(c.surface_selected, c.canvas);
            assert!(contrast(c.on_selected, c.surface_selected) >= 4.5);
            assert!(contrast(c.accent_ink, c.surface_selected) >= 4.5);
        }
    }

    #[test]
    fn custom_colors_keep_text_readable_on_controls_and_section_headers() {
        for mode in [Appearance::Light, Appearance::Dark] {
            for r in (0..=255).step_by(51) {
                for g in (0..=255).step_by(51) {
                    for b in (0..=255).step_by(51) {
                        let c = mode.palette_for(Some(r << 16 | g << 8 | b));
                        assert!(contrast(c.accent, c.surface) >= 3.);
                        for fill in [c.accent, c.accent_hover, c.accent_pressed] {
                            assert!(contrast(c.on_accent, fill) >= 4.5);
                        }
                        for bg in [
                            c.shell,
                            c.canvas,
                            c.surface,
                            c.surface_raised,
                            c.surface_hover,
                            c.surface_pressed,
                            c.surface_selected,
                        ] {
                            assert!(contrast(c.accent_ink, bg) >= 4.5);
                            assert!(contrast(c.focus_ring, bg) >= 3.);
                            assert!(contrast(c.text_muted, bg) >= 4.5);
                        }
                        assert!(contrast(c.on_selected, c.surface_selected) >= 4.5);
                    }
                }
            }
        }
    }

    #[test]
    fn the_default_tokens_follow_the_same_rule_as_a_chosen_accent() {
        for mode in [Appearance::Light, Appearance::Dark] {
            let base = mode.palette_for(None);
            let same = mode.palette_for(Some(super::super::tokens::DEFAULT_THEME_SEED));
            assert_eq!(same.accent, base.accent);
            assert_eq!(same.accent_ink, base.accent_ink);
            assert_eq!(same.on_accent, base.on_accent);
            assert_eq!(same.focus_ring, base.focus_ring);
        }
    }
}
