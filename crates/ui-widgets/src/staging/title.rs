// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// Adapted MochiLargeTitle.kt and MochiTitleBar.kt to a fixed GPUI toolbar.
use super::*;
use gpui_kit::base::LayoutDirection;

use crate::design_system::content::text::BlurTextState;

#[derive(Clone, Default)]
pub struct StageTitle(BlurTextState);

impl StageTitle {
    pub fn reset(&self) {
        self.0.reset();
    }

    /// Use the same destination width before the toolbar chooses its row count.
    pub fn width(&self, text: &'static str, window: &Window) -> f32 {
        title_metrics(text, window).2
    }

    /// Retiring toolbars keep their exact geometry but never write to the shared ink.
    pub fn slot(&self, text: &'static str, active: bool, window: &Window, cx: &App) -> (Div, f32) {
        title(text, active.then(|| self.0.text(text)), window, cx)
    }
}

pub fn measured_stage_title(text: &'static str, window: &Window, cx: &App) -> (Div, f32) {
    title(text, Some(text), window, cx)
}

fn title_metrics(
    text: &'static str,
    window: &Window,
) -> (bool, crate::design_system::tokens::TextStyle, f32) {
    let scale = f32::from(window.rem_size()) / 16.;
    let short = f32::from(window.viewport_size().height) / scale < 480.;
    let style = if short { TEXT_NAV_TITLE } else { TEXT_HERO };
    let font = title_text_style(window, FontWeight::BOLD);
    let width = line_width(text, style.size * scale, &font, window).ceil() / scale;
    (short, style, width)
}

/// Reserve the destination width immediately so changing ink never moves adjacent controls.
fn title(
    text: &'static str,
    ink: Option<impl IntoElement>,
    window: &Window,
    cx: &App,
) -> (Div, f32) {
    let (short, style, width) = title_metrics(text, window);
    let slot = div()
        .relative()
        .flex_none()
        .w(units(width))
        .h(ui_length(BUTTON_LARGE));
    let Some(ink) = ink else {
        return (slot, width);
    };
    let leading = (BUTTON_LARGE - style.line_height) * 0.5;
    let rtl = LayoutDirection::global(cx).is_rtl();
    let inset = ui_length(-style.size * 0.04);
    let heading = style
        .apply_title(div().absolute())
        .id("stage-title")
        .role(Role::Heading)
        .aria_level(1)
        .aria_label(text)
        .top(ui_length(leading))
        .text_color(palette(cx).text)
        .whitespace_nowrap()
        .when(short, |el| el.left_0().right_0().text_center())
        .when(!short && rtl, |el| el.right(inset))
        .when(!short && !rtl, |el| el.left(inset))
        .child(ink);

    (slot.child(heading), width)
}
