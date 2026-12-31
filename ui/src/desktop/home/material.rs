//! Scene lighting and contrast over the active application palette.
pub(in crate::desktop) use crate::design_system::palette;
use crate::design_system::{
    Spring, luminance,
    tokens::{Palette, mix_color},
};
use bamboo_ui_widgets::action::primary::ActionInk;
use gpui_kit::{App, Hsla};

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

const PAPER_MS: f32 = 240.;
const TEXT_MS: f32 = 180.;
const CONTROL_MS: f32 = 160.;
const TURN_MS: f32 = 260.;
const SKY_MS: u64 = 260;

/// All controls in a frame sample the same clock. Capture displayed colors on
/// reversal so a second click never flashes the far end of either palette.
#[derive(Clone, Copy)]
pub(super) struct LightFrame {
    pub colors: Palette,
    pub ink: ActionInk,
    pub thumbnail: f32,
    pub turn: f32,
}

impl LightFrame {
    pub(super) fn new(colors: Palette, night: bool) -> Self {
        Self {
            colors,
            ink: ActionInk::new(colors),
            thumbnail: f32::from(night),
            turn: 1.,
        }
    }

    /// The shell and canvas cross the light/dark ink threshold at different times.
    fn sidebar_colors(self) -> Palette {
        let mut c = self.colors;
        let shell = luminance(c.shell);
        let selected = luminance(c.surface_selected);
        c.text = readable(c.text, shell);
        c.text_muted = readable(c.text_muted, shell);
        c.on_selected = readable(c.on_selected, selected);
        c.accent_ink = readable(c.accent_ink, selected);
        c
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
                colors.$field = mix_color(self.colors.$field, to.colors.$field, $t);
            )+};
        }

        blend!(
            paper,
            shell,
            canvas,
            border,
            border_control,
            surface,
            surface_raised,
            surface_bright,
            outline,
            surface_highest,
            secondary_container
        );
        blend!(
            text,
            text,
            text_muted,
            secondary_label,
            text_disabled,
            on_accent,
            on_primary_container,
            on_selected
        );
        blend!(
            control,
            accent,
            accent_ink,
            accent_pressed,
            accent_hover,
            warning,
            danger,
            surface_hover,
            surface_pressed,
            surface_selected,
            tertiary_fill
        );

        let ink = self.ink.mix(to.ink, control);

        if ms > 0. && ms < PAPER_MS {
            let paper = luminance(colors.canvas);
            colors.text = readable(colors.text, paper);
            colors.text_muted = readable(colors.text_muted, paper);
            colors.warning = readable(colors.warning, paper);
            colors.danger = readable(colors.danger, paper);
            colors.on_accent = readable(colors.on_accent, luminance(ink.fill));
        }

        // When the glyph is still turning, carry its current angle and size
        // into the next turn instead of shrinking it to half size again.
        let start = if self.turn < 1. { self.turn } else { 0. };
        Self {
            colors,
            ink,
            thumbnail: self.thumbnail
                + (to.thumbnail - self.thumbnail) * spring_phase(ms / SKY_MS as f32),
            turn: start + (1. - start) * rise(ms / TURN_MS),
        }
    }
}

pub(super) struct Lighting {
    dark: bool,
    pub frame: LightFrame,
    pub sidebar: Palette,
    change: Option<(std::time::Instant, LightFrame)>,
    /// The sky blends independently of the shorter text transition.
    sky: Spring,
}

impl Lighting {
    pub fn new(cx: &App) -> Self {
        let dark = super::night(cx);
        let colors = palette(cx);
        Self {
            sky: Spring::rest(f32::from(dark), std::time::Instant::now()),
            dark,
            frame: LightFrame::new(colors, dark),
            sidebar: colors,
            change: None,
        }
    }

    pub fn update(&mut self, night: bool, window: &gpui_kit::Window, cx: &App) {
        self.blend(window, cx);
        self.sidebar = if self.change.is_some() {
            self.frame.sidebar_colors()
        } else {
            self.frame.colors
        };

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

    use crate::design_system::Appearance;

    #[test]
    fn scene_panels_follow_the_theme_and_keep_text_readable() {
        for mode in [Appearance::Light, Appearance::Dark] {
            let c = mode.default_palette();
            assert_eq!(c.canvas.l < 0.5, matches!(mode, Appearance::Dark));

            for (ink, bg) in [
                (c.text, c.surface),
                (c.text_muted, c.surface_raised),
                (c.on_accent, c.accent),
                (c.on_selected, c.surface_selected),
            ] {
                let a = luminance(ink) + 0.05;
                let b = luminance(bg) + 0.05;
                assert!(a.max(b) / a.min(b) >= 4.5);
            }
        }
    }

    #[test]
    fn secondary_labels_and_control_fills_reverse_from_the_visible_frame() {
        let roles = |frame: LightFrame| {
            let c = frame.colors;
            [
                c.secondary_label,
                c.tertiary_fill,
                c.surface_bright,
                c.outline,
                c.surface_highest,
                c.secondary_container,
            ]
        };
        let light = LightFrame::new(Appearance::Light.default_palette(), false);
        let dark = LightFrame::new(Appearance::Dark.default_palette(), true);
        for (from, to) in [(light, dark), (dark, light)] {
            let middle = from.transition(to, CONTROL_MS * 0.5);
            for (i, color) in roles(middle).into_iter().enumerate() {
                assert_ne!(color, roles(from)[i]);
                assert_ne!(color, roles(to)[i]);
            }
            let expected = (from.colors.tertiary_fill.a + to.colors.tertiary_fill.a) * 0.5;
            assert!((middle.colors.tertiary_fill.a - expected).abs() < 0.00001);
            assert_eq!(roles(middle.transition(from, 0.)), roles(middle));
            assert_eq!(roles(middle.transition(from, TURN_MS)), roles(from));
        }
    }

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
                let nav = frame.sidebar_colors();
                assert!(c.shell.l < c.canvas.l);
                for (ink, bg) in [
                    (nav.text, nav.shell),
                    (nav.text_muted, nav.shell),
                    (nav.on_selected, nav.surface_selected),
                    (nav.accent_ink, nav.surface_selected),
                    (c.text, c.canvas),
                    (c.text_muted, c.canvas),
                    (c.on_accent, frame.ink.fill),
                ] {
                    let a = luminance(ink) + 0.05;
                    let b = luminance(bg) + 0.05;
                    assert!(a.max(b) / a.min(b) >= 4.49, "low contrast at {ms}ms");
                }
            }
        }
    }
}
