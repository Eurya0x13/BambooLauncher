//! Choice controls with animated samples. Callers draw the preview and own the selection.
use crate::design_system::{
    Button, ButtonMotion, Continuous as _, Curve, IconName, action_glyph, tokens::*,
};
use crate::staging::units;
use crate::{column, row};
use gpui_kit::{
    Div, ElementId, FontWeight, Hsla, ParentElement as _, Styled as _, div,
    prelude::FluentBuilder as _, px, rgb,
};

fn choice_colors(c: Palette, selected: bool, f: ButtonMotion) -> (Hsla, Hsla) {
    let ink = if selected { c.accent_ink } else { c.text };
    (c.state_layer(c.canvas, f.hover, f.depth), ink)
}

pub fn preview_choice(
    id: impl Into<ElementId>,
    label: &'static str,
    glyph: IconName,
    selected: bool,
    width: f32,
    colors: Palette,
    preview: impl FnOnce(ButtonMotion) -> Div + 'static,
) -> Button {
    Button::animated(id, label, 220, move |f| {
        let (fill, ink) = choice_colors(colors, selected, f);
        let symbol = if selected { IconName::Check } else { glyph };

        column()
            .relative()
            .top(px(f.icon_depth))
            .w_full()
            .gap_0()
            .p(ui_length(SPACE_S1))
            .pb_0()
            .child(super::outlined_face(colors, fill, Curve::Control, selected))
            .child(preview(f))
            .child(
                row()
                    .w_full()
                    .justify_center()
                    .h(ui_length(TOOLBAR_FIELD_HEIGHT))
                    .gap(ui_length(SPACE_TIGHT))
                    .text_size(ui_length(TEXT_BODY.size))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(ink)
                    .when(width >= BREAKPOINT_THEME_PREVIEW_ICON || selected, |row| {
                        row.child(action_glyph(symbol, ui_length(ICON_INLINE), f))
                    })
                    .child(label),
            )
    })
    .full_width()
    .focus_curve(Curve::Control)
    .selected_in_content(selected)
}

pub fn swatch(
    id: impl Into<ElementId>,
    label: &'static str,
    seed: u32,
    selected: bool,
    compact: bool,
    colors: Palette,
) -> Button {
    Button::animated(id, label, 180, move |f| {
        let size = logical::METRIC_COLOR_SAMPLE + 4. * f.icon_hover - 3. * f.icon_depth;
        let chip = row()
            .relative()
            .size(units(if selected {
                logical::METRIC_COLOR_SAMPLE
            } else {
                size
            }))
            .rounded_full()
            .justify_center()
            .bg(rgb(seed))
            .text_color(swatch_tick(seed))
            .when(selected, |row| {
                row.child(action_glyph(IconName::Check, ui_length(ICON_COMPACT), f))
            });

        row()
            .w(ui_length(METRIC_SHORTCUT_WIDTH))
            .h(ui_length(TOOLBAR_FIELD_HEIGHT))
            .justify_center()
            .child(
                row()
                    .size(ui_length(METRIC_COLOR_PREVIEW))
                    .rounded_full()
                    .justify_center()
                    .when(selected, |ring| {
                        ring.border(ui_length(STROKE_FOCUS))
                            .border_color(colors.accent_ink)
                    })
                    .child(chip),
            )
    })
    .selected_in_content(selected)
    .when(compact, |button| {
        button.fill_height(CONTROL_TOUCH_MIN_TARGET)
    })
}

pub fn custom_color(
    id: impl Into<ElementId>,
    label: &'static str,
    caption: &'static str,
    custom: Option<u32>,
    colors: Palette,
) -> Button {
    Button::animated(id, label, 180, move |f| {
        let (fill, ink) = choice_colors(colors, custom.is_some(), f);

        row()
            .relative()
            .top(px(f.icon_depth))
            .h(ui_length(TOOLBAR_FIELD_HEIGHT))
            .px(ui_length(BUTTON_PADDING))
            .gap(ui_length(SPACE_S2))
            .bg(fill)
            .g2(Curve::Control)
            .text_size(ui_length(TEXT_ACTION.size))
            .font_weight(FontWeight::MEDIUM)
            .text_color(ink)
            .when_some(custom, |row, seed| {
                row.child(color_chip(seed).size(ui_length(METRIC_COLOR_SAMPLE_SMALL)))
            })
            .when(custom.is_none(), |row| {
                row.child(action_glyph(IconName::Plus, ui_length(ICON_SMALL), f))
            })
            .child(caption)
    })
    .focus_curve(Curve::Control)
    .selected_in_content(custom.is_some())
}

pub fn color_chip(seed: u32) -> Div {
    div()
        .size(ui_length(METRIC_COLOR_SAMPLE))
        .rounded_full()
        .bg(rgb(seed))
}

fn swatch_tick(seed: u32) -> gpui_kit::Rgba {
    let fill = rgb(seed);
    let linear = |channel: f32| {
        if channel <= 0.04045 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    };

    let luminance = linear(fill.r) * 0.2126 + linear(fill.g) * 0.7152 + linear(fill.b) * 0.0722;
    rgb(if luminance > 0.179 {
        0x101612
    } else {
        0xffffff
    })
}
