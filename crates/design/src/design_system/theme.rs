use std::borrow::Cow;

use gpui_kit::component::scroll::ScrollbarMode;
use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::{App, Global, Hsla, hsla, rgb, transparent_black};

#[cfg(target_os = "android")]
use super::tokens::{DESKTOP_MAIN_PADDING, LINEAR_TRACK_HEIGHT};
use super::tokens::{Palette, RADIUS_NONE, TEXT_BODY};

const UI_FONT: &str = "Google Sans";
const MONO_FONT: &str = "Google Sans Code";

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
        ])
        .expect("register bundled Google Sans fonts");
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
            [
                colors.surface_raised,
                colors.text,
                colors.text_muted,
                colors.accent,
            ]
            .map(android_argb),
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
                page_padding_dp: DESKTOP_MAIN_PADDING.into(),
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
            theme.font_size = TEXT_BODY.size;
            // Kit uses a single radius for both the popup and its highlighted row.
            theme.radius = if cfg!(target_os = "android") {
                RADIUS_NONE
            } else {
                super::tokens::RADIUS_CONTROL
            };
            theme.radius_lg = RADIUS_NONE;
            theme.shadow = false;
            theme.scrollbar_mode = scrollbar_mode(gpui_kit::base::is_mobile());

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
            kit.list_active_border = colors.accent;
            kit.list_highlight_foreground = colors.accent;
            kit.primary = colors.accent;
            kit.primary_hover = colors.accent_hover;
            kit.primary_active = colors.accent_pressed;
            kit.primary_foreground = colors.on_accent;
            kit.secondary = if cfg!(target_os = "android") {
                colors.surface_hover
            } else {
                colors.control_surface()
            };
            kit.secondary_foreground = colors.text;
            kit.scrollbar = transparent_black();
            kit.scrollbar_thumb = colors.border_control;
            kit.scrollbar_thumb_hover = colors.accent;
            kit.tab_active = colors.surface_selected;
            kit.tab_active_foreground = colors.on_selected;
            kit.tab_bar = colors.canvas;
            kit.tab_foreground = colors.text_muted;
            kit.switch = colors.border_control;
            kit.switch_thumb = colors.canvas;
        });
    }

    pub fn default_palette(self) -> Palette {
        match self {
            Self::Dark => Palette::dark(),
            Self::Light if !cfg!(target_os = "android") => Palette {
                canvas: rgb(0xeeeeee).into(),
                surface_hover: rgb(0xeaece9).into(),
                ..Palette::light()
            },
            Self::Light => Palette::light(),
        }
    }
}

impl Global for Palette {}

// Both lists and viewports inherit Kit's overlay, drag handling and fade.
// Only a pointer can reveal a resting thumb by hovering over its track.
fn scrollbar_mode(touch: bool) -> ScrollbarMode {
    if touch {
        ScrollbarMode::Scrolling
    } else {
        ScrollbarMode::Hover
    }
}

#[cfg(test)]
#[test]
fn scrollbars_hide_at_rest_and_only_pointer_input_reveals_them_on_hover() {
    assert_eq!(scrollbar_mode(false), ScrollbarMode::Hover);
    assert_eq!(scrollbar_mode(true), ScrollbarMode::Scrolling);
}

#[cfg(target_os = "android")]
fn android_argb(color: gpui_kit::Hsla) -> i32 {
    u32::from(gpui_kit::Rgba::from(color)).rotate_right(8) as i32
}

pub fn accent_palette(appearance: Appearance, mut colors: Palette, accent: u32) -> Palette {
    let seed: Hsla = rgb(accent).into();
    let dark = matches!(appearance, Appearance::Dark);
    let tone = |lightness, saturation: f32| hsla(seed.h, seed.s.min(saturation), lightness, 1.);

    colors.accent = tone(if dark { 0.75 } else { 0.29 }, 0.63);
    colors.on_accent = if dark {
        tone(0.12, 0.30)
    } else {
        rgb(0xffffff).into()
    };
    colors.accent_hover = tone(if dark { 0.80 } else { 0.24 }, 0.63);
    colors.accent_pressed = tone(if dark { 0.83 } else { 0.21 }, 0.63);
    colors.surface_selected = tone(if dark { 0.25 } else { 0.91 }, 0.24);
    colors.on_selected = tone(if dark { 0.87 } else { 0.25 }, 0.52);
    colors.focus_ring = tone(if dark { 0.78 } else { 0.31 }, 0.67);
    colors.memory_used = colors.accent;
    colors.memory_allocated = tone(if dark { 0.87 } else { 0.62 }, 0.37);
    colors
}

pub fn panel_selection_fill(surface: Hsla, colors: Palette) -> Hsla {
    if surface.a < 1. {
        colors.accent.opacity(0.16)
    } else {
        colors.surface_selected
    }
}

pub fn palette(cx: &App) -> Palette {
    *cx.global::<Palette>()
}
