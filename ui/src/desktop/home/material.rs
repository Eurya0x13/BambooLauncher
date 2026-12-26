//! The landscape palette stays local to the home chrome. A user-supplied
//! accent and custom themes take precedence over the blueprint's green inks.
use crate::design_system::{self, Appearance, Spring, tokens::Palette};
use gpui_kit::{App, Hsla, rgb};

/// The phone's darker pressed fills need a deeper green for accent labels.
const DAY_ACCENT: u32 = if cfg!(target_os = "android") {
    0x005f45
} else {
    0x006b4f
};
const PHONE_NIGHT_SELECTED: u32 = 0x20533f;

pub(in crate::desktop) fn palette(cx: &App) -> Palette {
    let c = design_system::palette(cx);
    let mode = Appearance::current(cx);
    let stock = mode.default_palette();

    if c.canvas != stock.canvas || c.text != stock.text {
        return c;
    }

    landscape_palette(mode, c)
}

fn landscape_palette(mode: Appearance, mut c: Palette) -> Palette {
    let night = matches!(mode, Appearance::Dark);
    let tone = |day, dusk| rgb(if night { dusk } else { day }).into();
    if !night {
        c.text = rgb(0x141c1b).into();
        c.text_muted = rgb(0x596662).into();
        c.surface = rgb(0xffffff).into();
        c.surface_raised = c.surface;
        c.scrim = Hsla::from(rgb(0x0c1916)).opacity(1. / 3.);
        c.border = rgb(0xd7dfda).into();
        c.border_control = rgb(0xbec8c1).into();
    }
    if cfg!(target_os = "android") {
        separate_phone_surfaces(night, &mut c);
    }

    if c.accent == mode.default_palette().accent {
        c.accent = tone(DAY_ACCENT, 0x8be7c4);
        c.accent_pressed = tone(0x00523f, 0xb9f4df);
        c.on_accent = c.canvas;
        if cfg!(target_os = "android") {
            c.surface_selected = tone(0xc2e4d4, PHONE_NIGHT_SELECTED);
            c.on_selected = tone(0x00523f, 0xc4f5dd);
        } else {
            c.surface_selected = tone(0xe5f0ea, 0x1b332f);
        }
    }

    c
}

/// Phone controls sit both on cards and directly on the page. By day their fill
/// is darker than either one; at night each layer gets lighter as it rises.
fn separate_phone_surfaces(night: bool, c: &mut Palette) {
    if night {
        let base = c.canvas.l;
        let grey = |step: f32| gpui_kit::hsla(0., 0., base + step, 1.);
        c.surface = grey(0.06);
        c.surface_raised = grey(0.12);
        c.surface_hover = grey(0.165);
        c.surface_pressed = grey(0.21);
        c.text_muted.l = c.text_muted.l.max(0.7);
        return;
    }

    c.canvas = rgb(0xe9ece9).into();
    c.surface_raised = rgb(0xd9e1dc).into();
    c.surface_hover = rgb(0xcdd7d1).into();
    c.surface_pressed = rgb(0xc0ccc5).into();
    c.border = rgb(0xc6d0ca).into();

    // Inks clear 4.5:1, and control strokes 3:1, even on the pressed fill.
    c.text_muted = rgb(0x46534e).into();
    c.border_control = rgb(0x626e68).into();
    c.success = rgb(0x2a5a2b).into();
    c.info = rgb(0x005783).into();
    c.danger = rgb(0xa31515).into();
    c.danger_hover = rgb(0xab1f1f).into();
    c.danger_pressed = rgb(0xb32a2a).into();
}

/// Resolve the accent before tinting the scene's light neutral surfaces.
pub(in crate::desktop) fn stage_palette(mode: Appearance, accent: Option<u32>) -> Palette {
    let mut c = scene_base(mode);
    if let Some(seed) = accent {
        c = design_system::accent_palette(mode, c, seed);
    }

    if matches!(mode, Appearance::Light) {
        let grey = |lightness| gpui_kit::hsla(c.accent.h, c.accent.s.min(0.075), lightness, 1.);
        c.surface = grey(0.985);
        let (raised, hover, pressed) = if cfg!(target_os = "android") {
            (0.867, 0.825, 0.785)
        } else {
            (0.924, 0.882, 0.845)
        };
        c.surface_raised = grey(raised);
        c.surface_hover = grey(hover);
        c.surface_pressed = grey(pressed);
    }

    c
}

fn scene_base(mode: Appearance) -> Palette {
    let mut c = mode.default_palette();
    if matches!(mode, Appearance::Light) {
        return landscape_palette(mode, c);
    }

    // Keep the neutral dark scale shared with regular pages.
    let tone = |value| Hsla::from(rgb(value));
    c.accent = tone(0x7fdcaf);
    c.accent_hover = tone(0x94e6bf);
    c.accent_pressed = tone(0xa8efcd);
    c.on_accent = tone(0x05281a);
    c.surface_selected = tone(0x1f4837);
    c.on_selected = tone(0xc4f5dd);
    if cfg!(target_os = "android") {
        separate_phone_surfaces(true, &mut c);
        c.surface_selected = tone(PHONE_NIGHT_SELECTED);
    }
    c
}

#[derive(Clone, Copy)]
pub(super) struct ActionInk {
    pub start: Hsla,
    pub end: Hsla,
    pub edge: Hsla,
    pub split: Hsla,
    pub shadow: Hsla,
    pub deep: Hsla,
    pub angle: f32,
}

impl ActionInk {
    pub fn new(c: Palette) -> Self {
        let night = c.canvas.l < 0.5;
        let (start, end, edge) = if night {
            (0x93f0cd, 0x74dbb4, 0x4a957e)
        } else {
            (0x04775a, 0x00684b, 0x004c39)
        };
        let stock = if night { 0x8be7c4 } else { DAY_ACCENT };
        let custom = c.accent != Hsla::from(rgb(stock));
        let surface = if custom {
            let mut base = c.accent;
            let mut shade = c.accent;
            base.l = (base.l + 0.018).min(1.);
            shade.l *= if night { 0.71 } else { 0.72 };
            (base, c.accent, shade)
        } else {
            (rgb(start).into(), rgb(end).into(), rgb(edge).into())
        };

        Self {
            start: surface.0,
            end: surface.1,
            edge: surface.2,
            split: if custom {
                surface.2
            } else {
                rgb(if night { 0x125b42 } else { 0x084934 }).into()
            },
            shadow: if custom {
                surface.2
            } else {
                rgb(if night { 0x030b0b } else { 0x0c482c }).into()
            },
            deep: if custom {
                surface.2
            } else {
                rgb(if night { 0 } else { 0x022916 }).into()
            },
            angle: if night { 110. } else { 120. },
        }
    }
}

fn luminance(color: Hsla) -> f32 {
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

/// The landscape keeps its own colors, even when a custom accent changes the label color.
pub(super) fn landscape_label(ink: Hsla, sky: u32) -> Hsla {
    readable(ink, luminance(rgb(sky).into()))
}

/// Ink and paper change polarity at different times. Keep their interpolated
/// colors unless the label would disappear on a middle frame.
fn readable(color: Hsla, paper: f32) -> Hsla {
    let paper = paper + 0.05;
    let passes = |ink| {
        let level = luminance(ink) + 0.05;
        level.max(paper) >= 4.5 * level.min(paper)
    };
    if passes(color) {
        return color;
    }

    let end = if paper * paper > 0.0525 {
        gpui_kit::black()
    } else {
        gpui_kit::white()
    };
    let (mut low, mut high) = (0., 1.);
    for _ in 0..7 {
        let t = (high + low) * 0.5;
        if passes(color.blend(end.opacity(t))) {
            high = t;
        } else {
            low = t;
        }
    }

    color.blend(end.opacity(high))
}

const PAPER_MS: f32 = if cfg!(target_os = "android") {
    550.
} else {
    240.
};
const TEXT_MS: f32 = if cfg!(target_os = "android") {
    350.
} else {
    180.
};
const CONTROL_MS: f32 = if cfg!(target_os = "android") {
    320.
} else {
    160.
};
const TURN_MS: f32 = if cfg!(target_os = "android") {
    510.
} else {
    260.
};
const SKY_MS: u64 = if cfg!(target_os = "android") {
    440
} else {
    260
};

/// All controls in a frame sample the same clock. Capture displayed colors on
/// reversal so a second click never flashes the far end of either palette.
#[derive(Clone, Copy)]
pub(super) struct LightFrame {
    pub colors: Palette,
    pub ink: ActionInk,
    pub thumbnail: f32,
    pub turn: f32,
    pub amount: f32,
}

impl LightFrame {
    pub(super) fn new(colors: Palette, night: bool) -> Self {
        Self {
            colors,
            ink: ActionInk::new(colors),
            thumbnail: f32::from(night),
            turn: 1.,
            amount: f32::from(night),
        }
    }

    fn transition(self, to: Self, ms: f32) -> Self {
        use crate::design_system::spring_phase;
        use bamboo_ui_home::motion::rise;

        let paper = spring_phase(ms / PAPER_MS);
        let text = spring_phase(ms / TEXT_MS);
        let control = spring_phase(ms / CONTROL_MS);
        let mut colors = to.colors;

        macro_rules! blend {
            ($t:expr, $($field:ident),+) => {$(
                colors.$field = self.colors.$field.blend(to.colors.$field.opacity($t));
            )+};
        }

        blend!(
            paper,
            canvas,
            border,
            border_control,
            surface,
            surface_raised
        );
        blend!(
            text,
            text,
            text_muted,
            text_disabled,
            on_accent,
            on_selected
        );
        blend!(
            control,
            accent,
            accent_pressed,
            accent_hover,
            warning,
            danger,
            surface_hover,
            surface_pressed
        );
        blend!(control, surface_selected);

        let mix = |a: Hsla, b: Hsla| a.blend(b.opacity(control));
        let a = self.ink;
        let b = to.ink;
        let ink = ActionInk {
            start: mix(a.start, b.start),
            end: mix(a.end, b.end),
            edge: mix(a.edge, b.edge),
            split: mix(a.split, b.split),
            shadow: mix(a.shadow, b.shadow),
            deep: mix(a.deep, b.deep),
            angle: a.angle + (b.angle - a.angle) * control,
        };

        if ms > 0. && ms < PAPER_MS {
            let paper = luminance(colors.canvas);
            colors.text = readable(colors.text, paper);
            colors.text_muted = readable(colors.text_muted, paper);
            colors.accent = readable(colors.accent, paper);
            colors.warning = readable(colors.warning, paper);
            colors.danger = readable(colors.danger, paper);
            colors.on_accent = readable(colors.on_accent, luminance(ink.end));
        }

        // When the glyph is still turning, carry its current angle and size
        // into the next turn instead of shrinking it to half size again.
        let start = if !cfg!(target_os = "android") && self.turn < 1. {
            self.turn
        } else {
            0.
        };
        Self {
            colors,
            ink,
            amount: self.amount + (to.amount - self.amount) * control,
            thumbnail: self.thumbnail
                + (to.thumbnail - self.thumbnail) * spring_phase(ms / SKY_MS as f32),
            turn: start + (1. - start) * rise(ms / TURN_MS),
        }
    }
}

pub(super) struct Lighting {
    dark: bool,
    pub frame: LightFrame,
    change: Option<(std::time::Instant, LightFrame)>,
    /// The sky blends independently of the shorter text transition.
    sky: Spring,
}

impl Lighting {
    pub fn new(cx: &App) -> Self {
        let dark = super::night(cx);
        Self {
            sky: Spring::rest(f32::from(dark), std::time::Instant::now()),
            dark,
            frame: LightFrame::new(palette(cx), dark),
            change: None,
        }
    }

    pub fn update(&mut self, night: bool, window: &gpui_kit::Window, cx: &App) {
        self.blend(window, cx);

        let now = std::time::Instant::now();
        let duration = if cx.reduce_motion() { 0 } else { SKY_MS };
        let duration = std::time::Duration::from_millis(duration);
        self.sky = self.sky.aim(f32::from(night), now, duration);
        self.frame.thumbnail = self.sky.position(now);

        if self.sky.moving(now) {
            window.request_animation_frame();
        }
    }

    fn blend(&mut self, window: &gpui_kit::Window, cx: &App) {
        let dark = super::night(cx);
        let now = std::time::Instant::now();
        if self.dark != dark {
            self.dark = dark;
            self.change = Some((now, self.frame));
        }

        let target = LightFrame::new(palette(cx), dark);
        if let Some((start, from)) = self.change {
            let ms = now.duration_since(start).as_secs_f32() * 1000.;
            if ms < PAPER_MS.max(TURN_MS) && !cx.reduce_motion() {
                self.frame = from.transition(target, ms);
                window.request_animation_frame();
                return;
            }
        }

        self.change = None;
        self.frame = target;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn landscape_preserves_the_theme_ink_unless_it_loses_contrast() {
        use crate::design_system::tokens::RECENT_SELECTED_DAY;

        let mode = Appearance::Light;
        let ink = landscape_palette(mode, mode.default_palette()).on_accent;
        for &sky in &RECENT_SELECTED_DAY[..2] {
            assert_eq!(landscape_label(ink, sky), ink);
            let adjusted = landscape_label(gpui_kit::black(), sky);
            assert!(luminance(adjusted) + 0.05 >= 4.5 * (luminance(rgb(sky).into()) + 0.05));
        }
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn desktop_pages_share_one_neutral_canvas_below_the_cards() {
        for mode in [Appearance::Light, Appearance::Dark] {
            let base = mode.default_palette();
            assert_eq!(base.canvas.s, 0.);
            assert!(base.canvas.l < base.surface.l);

            for colors in [
                landscape_palette(mode, base),
                stage_palette(mode, None),
                stage_palette(mode, Some(0xe65249)),
            ] {
                assert_eq!(colors.canvas, base.canvas);
                assert!(colors.canvas.l < colors.surface.l);
            }
        }

        assert_eq!(
            Appearance::Light.default_palette().canvas,
            rgb(0xeeeeee).into()
        );
    }

    #[test]
    fn dark_scene_and_home_keep_neutral_surfaces() {
        let mode = Appearance::Dark;
        for c in [
            stage_palette(mode, None),
            landscape_palette(mode, mode.default_palette()),
        ] {
            for color in [
                c.canvas,
                c.surface,
                c.surface_raised,
                c.surface_hover,
                c.surface_pressed,
                c.surface_disabled,
                c.border,
                c.border_control,
                c.text,
                c.text_muted,
            ] {
                assert_eq!(color.s, 0.);
            }
        }
    }

    #[test]
    fn light_control_greys_follow_the_accent_without_changing_brightness() {
        let green = stage_palette(Appearance::Light, None);
        let blue = stage_palette(Appearance::Light, Some(0x1765ab));
        let grey = stage_palette(Appearance::Light, Some(0x808080));

        assert_ne!(green.surface_raised.h, blue.surface_raised.h);
        assert_eq!(green.surface_raised.l, blue.surface_raised.l);
        assert_eq!(grey.surface_raised.s, 0.);
        assert_eq!(blue.surface_raised.h, blue.accent.h);
        assert!(blue.surface_raised.s < 0.1);
        assert_eq!(blue.surface_raised.a, 1.);
        assert!(blue.surface.l > blue.surface_raised.l);
        assert!(blue.surface_raised.l > blue.surface_hover.l);
        assert!(blue.surface_hover.l > blue.surface_pressed.l);
    }

    #[test]
    fn scene_panels_follow_the_theme_and_keep_text_readable() {
        for mode in [Appearance::Light, Appearance::Dark] {
            let c = stage_palette(mode, None);
            assert_eq!(c.canvas.l < 0.5, matches!(mode, Appearance::Dark));

            for (ink, bg) in [
                (c.text, c.surface),
                (c.text_muted, c.surface_raised),
                (c.accent, c.canvas),
                (c.on_accent, c.accent),
                (c.on_selected, c.surface_selected),
            ] {
                let a = luminance(ink) + 0.05;
                let b = luminance(bg) + 0.05;
                assert!(a.max(b) / a.min(b) >= 4.5);
            }
        }
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn reversing_theme_keeps_the_current_paper_and_glyph_pose() {
        let light = LightFrame::new(Appearance::Light.default_palette(), false);
        let dark = LightFrame::new(Appearance::Dark.default_palette(), true);
        let visible = light.transition(dark, 54.);
        let reversed = visible.transition(light, 0.);
        assert_eq!(reversed.colors.canvas, visible.colors.canvas);
        assert_eq!(reversed.colors.text, visible.colors.text);
        assert_eq!(reversed.turn, visible.turn);
        assert!(reversed.turn > 0. && reversed.turn < 1.);
        let end = visible.transition(light, TURN_MS);
        assert_eq!(end.colors.canvas, light.colors.canvas);
        assert_eq!(end.turn, 1.);
    }

    #[test]
    fn switching_day_and_night_keeps_labels_readable_even_on_reversal() {
        let light = LightFrame::new(Appearance::Light.default_palette(), false);
        let dark = LightFrame::new(Appearance::Dark.default_palette(), true);
        let interrupted = light.transition(dark, PAPER_MS * 0.4);

        for (from, to) in [(light, dark), (dark, light), (interrupted, light)] {
            for ms in 0..=PAPER_MS.max(TURN_MS) as u32 {
                let frame = from.transition(to, ms as f32);
                let c = frame.colors;
                for (ink, bg) in [
                    (c.text, c.canvas),
                    (c.text_muted, c.canvas),
                    (c.accent, c.canvas),
                    (c.on_accent, frame.ink.end),
                ] {
                    let a = luminance(ink) + 0.05;
                    let b = luminance(bg) + 0.05;
                    assert!(a.max(b) / a.min(b) >= 4.49, "low contrast at {ms}ms");
                }
            }
        }
    }
}
