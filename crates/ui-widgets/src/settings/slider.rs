// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
//! TitledSliderRow in MochiListSliderRow.kt. Section owns horizontal insets.
use super::SettingRow;
use crate::{
    column,
    design_system::{SquareSlider, palette, tokens::*},
    row,
};
use gpui_kit::{
    App, Div, FontFeatures, IntoElement, ParentElement as _, Pixels, Styled as _, Window, div,
};

impl SettingRow {
    /// The height of a single-line readout and track, used when stacking wallpaper controls.
    pub fn slider_height(window: &Window) -> Pixels {
        let (_, padding) = Self::dimensions("");
        ui_length(padding + TEXT_SETTINGS_BODY.line_height + METRIC_SLIDER_BOTTOM)
            .to_pixels(window.rem_size())
            + SquareSlider::height(window)
    }

    pub fn slider(
        title: &'static str,
        hint: &str,
        value: String,
        slider: SquareSlider,
        cx: &App,
    ) -> Div {
        let digits = FontFeatures(std::sync::Arc::new(vec![("tnum".into(), 1)]));
        let label = TEXT_SETTINGS_BODY.label_group(div(), &value);
        let readout = TEXT_SETTINGS_BODY
            .apply(label)
            .text_color(palette(cx).text_muted)
            .font_features(digits)
            .whitespace_nowrap()
            .flex_none()
            .child(slider.readout(value, cx));
        Self::slider_with_control(title, hint, readout, slider, cx)
    }

    /// Also accepts an exact-value picker in place of a plain readout.
    pub fn slider_with_control(
        title: &'static str,
        hint: &str,
        control: impl IntoElement,
        slider: SquareSlider,
        cx: &App,
    ) -> Div {
        let (_, padding) = Self::dimensions(hint);
        let bottom = if hint.is_empty() {
            METRIC_SLIDER_BOTTOM
        } else {
            padding
        };
        let alpha = if slider.is_disabled() { 0.38 } else { 1. };
        let header = row()
            .w_full()
            .gap(ui_length(SPACE_S4))
            .opacity(alpha)
            .child(Self::label(title, cx).flex_1().min_w_0().truncate())
            .child(control);

        column()
            .gap_0()
            .pt(ui_length(padding))
            .pb(ui_length(bottom))
            .child(header)
            .child(slider)
            .children((!hint.is_empty()).then(|| {
                TEXT_SETTINGS_FOOTNOTE.label(
                    div()
                        .text_color(palette(cx).text_muted)
                        .opacity(alpha)
                        .line_clamp(3),
                    hint.to_owned(),
                )
            }))
    }
}
