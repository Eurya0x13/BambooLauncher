use gpui_kit::{
    BoxShadow, Div, Edges, FontWeight, Hsla, ParentElement as _, Pixels, Rems, SharedString, Size,
    Styled, point, px, rems, rgb, rgba, size,
};
use std::cell::Cell;

pub fn ui_length(length: Pixels) -> Rems {
    rems(f32::from(length) / 16.)
}

/// Interpolate all four channels, including translucent labels and control fills.
/// A layer blend would reuse the destination alpha as the animation progress.
pub fn mix_color(from: Hsla, to: Hsla, t: f32) -> Hsla {
    if t <= 0. || from == to {
        return from;
    }
    if t >= 1. {
        return to;
    }

    let start = from.to_rgb();
    let end = to.to_rgb();
    let channel = |a: f32, b: f32| a + (b - a) * t;
    gpui_kit::Rgba {
        r: channel(start.r, end.r),
        g: channel(start.g, end.g),
        b: channel(start.b, end.b),
        a: channel(start.a, end.a),
    }
    .into()
}

/// Inset measured in logical pixels inside the safe area, before applying UI scale.
pub fn compact_gutter(width: f32) -> f32 {
    (width * 0.033).clamp(14., 38.).floor()
}

/// Regular layout content edges in unscaled layout units, measured inside the safe area.
pub fn regular_gutter(width: f32) -> f32 {
    let minimum = (width * 0.04).clamp(logical::SPACE_S3, MEASURE_GUTTER_MAX);
    minimum.max((width - MEASURE_CONTENT_MAX) * 0.5)
}

/// Height below a stacked island, in unscaled layout units, including the art gap.
pub fn island_caption_height(compact: bool) -> f32 {
    let detail = f32::from(TEXT_CAPTION.line_height);
    if compact {
        detail * 2. + logical::SPACE_MICRO
    } else {
        f32::from(TEXT_LABEL.line_height) * 2. + detail + logical::SPACE_S2
    }
}

/// The workspace dimensions are in design units, after safe insets and UI scale.
pub fn compact_layout(width: f32, height: f32) -> bool {
    width < BREAKPOINT_COMPACT_WIDTH || height <= BREAKPOINT_COMPACT_HEIGHT
}

/// The resource list and its island share the same sheet height before header subtraction.
pub fn short_resource_page(height: f32, scale: f32) -> bool {
    height / scale <= BREAKPOINT_RESOURCE_SHORT
}

/// The top bar's safe area is needed before compact_window can be queried.
pub(crate) fn compact_area(size: Size<Pixels>, rem: Pixels) -> bool {
    let scale = f32::from(rem) / 16.;
    compact_layout(
        f32::from(size.width) / scale,
        f32::from(size.height) / scale,
    )
}

/// GPUI includes the frame in its viewport. Kit lays out our root inside that frame.
pub fn client_viewport(window: &gpui_kit::Window) -> Size<Pixels> {
    let outer = window.viewport_size();
    let gpui_kit::Decorations::Client { tiling } = window.window_decorations() else {
        return outer;
    };
    let padding = gpui_kit::component::window_paddings(window);
    // Kit 0.11 draws a one-pixel border inside the shadow on each untiled edge.
    let edge = |tiled: bool, shadow: Pixels| if tiled { Pixels::ZERO } else { shadow + px(1.) };
    let horizontal = edge(tiling.left, padding.left) + edge(tiling.right, padding.right);
    let vertical = edge(tiling.top, padding.top) + edge(tiling.bottom, padding.bottom);
    size(
        (outer.width - horizontal).max(px(1.)),
        (outer.height - vertical).max(px(1.)),
    )
}

thread_local! {
    static PAGE_FRAME: Cell<Edges<Pixels>> = const {
        Cell::new(Edges {
            top: px(0.),
            right: px(0.),
            bottom: px(0.),
            left: px(0.),
        })
    };
}

/// The shell reserves the sidebar, the sheet margins and the system insets on every frame.
/// Pages then measure themselves as if the sheet were the whole window.
pub fn set_page_frame(edges: Edges<Pixels>) {
    PAGE_FRAME.set(edges);
}

/// The size of the sheet that holds the page.
pub fn page_viewport(window: &gpui_kit::Window) -> Size<Pixels> {
    page_size(client_viewport(window), PAGE_FRAME.get())
}

/// Insets can temporarily exceed the client during a resize or orientation change.
pub fn page_size(client: Size<Pixels>, edges: Edges<Pixels>) -> Size<Pixels> {
    size(
        (client.width - edges.left - edges.right).max(px(1.)),
        (client.height - edges.top - edges.bottom).max(px(1.)),
    )
}

/// Use the page when rendering outside the page shell, including popup roots.
pub fn compact_window(window: &gpui_kit::Window) -> bool {
    compact_area(page_viewport(window), window.rem_size())
}

/// Takes the safe viewport in logical pixels, before any UI scale.
pub fn short_landscape(width: f32, height: f32) -> bool {
    width > height && height <= BREAKPOINT_SHORT_HEIGHT
}

/// The density of a short landscape window. The user's own scale multiplies it.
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

// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// Adapted DemoFonts.kt. Keep the serif face specific to display and navigation headings.
// Resolve names outside the bundled catalog subset with the platform's CJK families.
pub fn title_font(weight: FontWeight) -> gpui_kit::Font {
    static FALLBACKS: std::sync::LazyLock<gpui_kit::FontFallbacks> =
        std::sync::LazyLock::new(|| {
            gpui_kit::FontFallbacks::from_fonts(vec![
                "Noto Serif SC".into(),
                "Noto Serif CJK SC".into(),
                "Songti SC".into(),
                "SimSun".into(),
                "serif".into(),
            ])
        });

    gpui_kit::Font {
        weight,
        fallbacks: Some(FALLBACKS.clone()),
        ..gpui_kit::font("Bamboo Title Serif")
    }
}

/// Use the same face and fallbacks for width calculations and painting.
pub fn title_text_style(window: &gpui_kit::Window, weight: FontWeight) -> gpui_kit::TextStyle {
    let font = title_font(weight);
    let mut style = window.text_style();
    style.font_family = font.family;
    style.font_weight = font.weight;
    style.font_fallbacks = font.fallbacks;
    style
}

pub struct TextStyle {
    #[cfg(feature = "dev-shell")]
    role: &'static str,
    pub size: Pixels,
    pub line_height: Pixels,
    weight: FontWeight,
}

impl TextStyle {
    pub(crate) fn metrics(&self) -> (Pixels, Pixels, FontWeight) {
        #[cfg(feature = "dev-shell")]
        if let Some(metrics) = super::dev::typography(self.role) {
            return metrics;
        }
        (self.size, self.line_height, self.weight)
    }

    pub fn apply<T: Styled>(&self, element: T) -> T {
        self.apply_scaled(element, 1.0)
    }

    /// Mochi largeTitle and navTitle both resolve to the bundled bold face.
    pub fn apply_title<T: Styled>(&self, element: T) -> T {
        self.apply(element).font(title_font(FontWeight::BOLD))
    }

    pub fn apply_scaled<T: Styled>(&self, element: T, scale: f32) -> T {
        let (size, line, weight) = self.metrics();
        element
            .text_size(ui_length(size * scale))
            .line_height(ui_length(line * scale))
            .font_weight(weight)
    }

    /// Signed vertical offset in logical pixels, before UI or animation scaling.
    pub fn text_offset(&self, text: &str) -> Pixels {
        -self.metrics().0 * inline_label_lift(text)
    }

    /// Shift the whole text group together, preserving its typography and internal baselines.
    pub fn label_group<T: Styled>(&self, element: T, text: &str) -> T {
        self.label_group_scaled(element, text, 1.)
    }

    pub(super) fn label_group_scaled<T: Styled>(&self, element: T, text: &str, scale: f32) -> T {
        let offset = self.text_offset(text) * scale;
        if offset == Pixels::ZERO {
            return element;
        }
        element.relative().top(ui_length(offset))
    }

    /// The parent controls placement and wrapping. Only the label moves within its slot.
    pub fn label(&self, element: Div, label: impl Into<SharedString>) -> Div {
        self.label_scaled(element, label, 1.)
    }

    pub fn label_scaled(&self, element: Div, label: impl Into<SharedString>, scale: f32) -> Div {
        let label = label.into();
        let element = self.label_group_scaled(element, &label, scale);
        self.apply_scaled(element, scale).child(label)
    }
}

fn inline_label_lift(label: &str) -> f32 {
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

/// MochiListSectionHeader shares its 17/22 metrics with the compact navigation bar.
pub const TEXT_NAV_TITLE: TextStyle = TEXT_SETTINGS_TITLE;

pub(super) fn control_radius() -> Pixels {
    #[cfg(feature = "dev-shell")]
    return super::dev::geometry().control;

    #[cfg(not(feature = "dev-shell"))]
    RADIUS_CONTROL
}

/// Toolbar fields align with the adjacent standard buttons on every platform.
pub const TOOLBAR_FIELD_HEIGHT: Pixels = BUTTON_MEDIUM;

impl Palette {
    /// Use the theme border for separators on every surface.
    pub fn divider(self) -> Hsla {
        self.border
    }

    /// MochiDefaults.solidFill uses opaque paper even over scrolling content.
    pub fn solid_fill(self, tint: Hsla) -> Hsla {
        let base = if self.canvas.l < 0.5 {
            self.surface
        } else {
            self.canvas
        };
        base.blend(tint)
    }

    pub fn search_surface(self) -> Hsla {
        self.solid_fill(self.text.opacity(0.08))
    }

    /// The selected segment uses the brightest neutral surface.
    pub fn thumb(self) -> Hsla {
        self.surface_bright
    }

    /// The track of a switch that is off.
    pub fn switch_off(self) -> Hsla {
        self.surface_highest
    }

    /// The part of a slider, meter or progress bar that is not filled.
    pub fn track(self) -> Hsla {
        self.border
    }

    /// Cards and grouped rows on the sheet.
    pub fn paper(self) -> Hsla {
        self.surface
    }

    /// A group inside a card. Buttons on it stay a step brighter in the dark theme.
    pub fn inset_surface(self) -> Hsla {
        if self.canvas.l < 0.5 {
            self.surface.blend(self.surface_raised.opacity(0.4))
        } else {
            self.canvas
        }
    }

    /// Menus sit on the white sheet in light mode and the raised tier in dark mode.
    pub fn floating_surface(self) -> Hsla {
        if self.canvas.l < 0.5 {
            self.surface_raised
        } else {
            self.surface
        }
    }

    /// The raised end of the transition from a tonal icon to a dropdown.
    pub fn icon_menu_surface(self) -> Hsla {
        if self.canvas.l < 0.5 {
            self.surface_highest
        } else {
            self.surface_bright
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

    /// A selected fill darkens or lightens slightly under pointer feedback.
    pub fn accent_layer(self, base: Hsla, hover: f32, pressed: f32) -> Hsla {
        let hover = 0.08 * hover.clamp(0., 1.);
        let amount = hover + (0.12 - hover) * pressed.clamp(0., 1.);

        base.blend(self.text.opacity(amount))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixed_labels_share_the_cjk_offset_at_every_scale() {
        let role = TEXT_ACTION;
        let offset = -(role.size * INLINE_CENTER_CJK_EM);
        assert_eq!(
            role.text_offset("Play 12"),
            -(role.size * INLINE_CENTER_LATIN_EM)
        );
        for text in ["开始", "Java 21 启动", "遊ぶ", "실행", "𠀀"] {
            assert_eq!(role.text_offset(text), offset);
            for scale in [0.8, 1., 1.5] {
                let mut label = role.label_scaled(gpui_kit::div(), text, scale);
                assert_eq!(
                    label.style().inset.top,
                    Some(ui_length(offset * scale).into())
                );
                assert_eq!(
                    label.text_style().font_size,
                    Some(ui_length(role.size * scale).into())
                );
            }
        }
    }

    #[test]
    fn label_group_preserves_existing_typography() {
        let mut group = TEXT_BODY.apply(gpui_kit::div());
        let size = group.text_style().font_size;
        let mut group = TEXT_HERO.label_group(group, "实例 12");
        assert_eq!(group.text_style().font_size, size);
        assert_eq!(
            group.style().inset.top,
            Some(ui_length(TEXT_HERO.text_offset("实例")).into())
        );
    }

    #[test]
    fn settings_text_gets_smaller_from_heading_to_footnote() {
        assert!(TEXT_SETTINGS_TITLE.size > TEXT_SETTINGS_BODY.size);
        assert!(TEXT_SETTINGS_BODY.size > TEXT_SETTINGS_SUPPORTING.size);
        assert!(TEXT_SETTINGS_SUPPORTING.size > TEXT_SETTINGS_FOOTNOTE.size);
        assert_eq!(
            TEXT_SETTINGS_TITLE.line_height,
            TEXT_SETTINGS_BODY.line_height
        );
    }

    #[test]
    fn only_title_roles_request_the_bundled_serif_face() {
        for role in [TEXT_HERO, TEXT_NAV_TITLE, TEXT_SETTINGS_TITLE] {
            let mut title = role.apply_title(gpui_kit::div());
            let style = title.text_style();
            assert_eq!(style.font_family.as_deref(), Some("Bamboo Title Serif"));
            assert_eq!(style.font_weight, Some(FontWeight::BOLD));
            assert!(style.font_fallbacks.is_some());
        }
        let mut row = TEXT_SETTINGS_BODY.apply(gpui_kit::div());
        assert!(row.text_style().font_family.is_none());
    }

    #[test]
    fn color_interpolation_preserves_endpoints_and_uses_independent_alpha() {
        let from = Hsla::red().opacity(0.25);
        let to = Hsla::blue().opacity(0.75);
        for t in [-1., 0.] {
            assert_eq!(mix_color(from, to, t), from);
        }
        for t in [1., 2.] {
            assert_eq!(mix_color(from, to, t), to);
        }
        let middle = mix_color(from, to, 0.5).to_rgb();
        assert!((middle.r - 0.5).abs() < 0.00001);
        assert!(middle.g.abs() < 0.00001);
        assert!((middle.b - 0.5).abs() < 0.00001);
        assert_eq!(middle.a, 0.5);
        assert_eq!(mix_color(from, from, 0.5), from);
    }

    #[test]
    fn grouped_controls_match_nothing_surfaces() {
        let bytes = |color: Hsla| {
            let c = color.to_rgb();
            [c.r, c.g, c.b].map(|v| (v * 255.).round() as u8)
        };
        let light = Palette::light();
        let dark = Palette::dark();
        assert_eq!(light.thumb(), light.surface);
        assert_eq!(bytes(light.search_surface()), [0xe0; 3]);
        assert_eq!(bytes(dark.search_surface()), [0x32; 3]);
        for c in [light, dark] {
            let track = c.solid_fill(c.tertiary_fill);
            assert_eq!(track.a, 1.);
            assert_eq!(c.search_surface().a, 1.);
            assert_ne!(track, c.search_surface());
            assert_ne!(track, c.thumb());
        }
        assert_eq!(bytes(dark.thumb()), [0x3b; 3]);
        assert_eq!(bytes(light.switch_off()), [0xe0; 3]);
        assert_eq!(bytes(dark.switch_off()), [0x36; 3]);
        assert_eq!(bytes(light.secondary_container), [0xe9; 3]);
        assert_eq!(bytes(dark.secondary_container), [0x30; 3]);
    }

    #[test]
    fn compact_edges_stay_within_the_available_row() {
        assert_eq!(compact_gutter(320.), 14.);
        assert_eq!(compact_gutter(800.), 26.);
        assert_eq!(compact_gutter(1600.), 38.);
    }

    #[test]
    fn resource_spacing_tracks_scaled_sheet_height() {
        for scale in [0.75, 1., 1.25] {
            let edge = BREAKPOINT_RESOURCE_SHORT * scale;
            assert!(short_resource_page(edge - 1., scale));
            assert!(short_resource_page(edge, scale));
            assert!(!short_resource_page(edge + 1., scale));
        }
    }

    #[test]
    fn compact_layout_responds_to_either_dimension_and_reverses_after_resize() {
        let width = BREAKPOINT_COMPACT_WIDTH;
        let height = BREAKPOINT_COMPACT_HEIGHT;
        assert!(!compact_layout(width, height + 1.));
        assert!(compact_layout(width - 1., height + 1.));
        assert!(compact_layout(width + 1., height));
        assert!(compact_layout(1280., 480.));
        assert!(compact_layout(540., 900.));
        assert!(!compact_layout(1280., 720.));
    }

    #[test]
    fn safe_area_and_component_scale_agree_on_the_layout() {
        let safe = size(px(900.), px(620.));
        assert!(!compact_area(safe, px(16.)));
        assert!(compact_area(safe, px(20.)));
        assert!(compact_area(PHONE_VIEWPORT, px(16.)));
        assert!(compact_area(
            size(safe.width, px(BREAKPOINT_COMPACT_HEIGHT)),
            px(16.)
        ));
        assert_eq!(
            CONTROL_TOUCH_MIN_TARGET,
            px(logical::CONTROL_TOUCH_MIN_TARGET)
        );
        assert!(CONTROL_TOUCH_MIN_TARGET >= px(48.));
    }

    #[test]
    fn fields_follow_the_raised_surface_and_preserve_explicit_colors() {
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
        let limit = BREAKPOINT_SHORT_HEIGHT;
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
        assert!(MEASURE_COMPACT_CONTENT_FLOOR > MEASURE_HOME_INDICATOR);
    }

    #[test]
    fn shell_canvas_and_paper_form_distinct_neutral_layers() {
        for colors in [Palette::light(), Palette::dark()] {
            for layer in [colors.shell, colors.canvas, colors.paper()] {
                assert_eq!(layer.a, 1.);
                assert_eq!(layer.s, 0.);
            }

            assert!(colors.canvas.l - colors.shell.l > 0.03);
            assert!(colors.paper().l - colors.canvas.l > 0.03);
            assert!(colors.surface_selected.l - colors.shell.l > 0.03);
            assert_ne!(colors.surface_hover, colors.shell);
        }
    }

    #[test]
    fn menus_and_text_fields_resolve_to_their_grouped_surface_tiers() {
        let day = Palette::light();
        let night = Palette::dark();
        assert_eq!(day.floating_surface(), day.paper());
        assert_eq!(day.paper(), day.surface_bright);
        assert!(day.control_surface().l < day.floating_surface().l);
        assert_eq!(
            day.field_surface(Some(day.floating_surface())),
            day.control_surface()
        );
        assert!(night.control_surface().l > night.paper().l);
        assert_eq!(night.control_surface(), night.surface_raised);
        assert_eq!(night.floating_surface(), night.surface_raised);
    }
}
