//! Non-interactive placeholders. The browser supplies the same slots as the live rows.
use super::{column, palette, row};
use crate::design_system::{Continuous as _, Curve, skeleton_pulse, tokens::*};
use bamboo_ui_widgets::feedback;
use gpui_kit::{App, Div, ParentElement as _, Pixels, Styled as _, div, relative};

pub fn block(cx: &App) -> Div {
    div()
        .flex_none()
        .bg(palette(cx).text.opacity(0.11))
        .g2(Curve::Control)
}

pub fn line(width: f32, height: Pixels, cx: &App) -> Div {
    row().h(ui_length(height)).child(
        block(cx)
            .w(relative(width))
            .h(ui_length(METRIC_PLACEHOLDER_LINE)),
    )
}

pub fn results(message: &'static str, rows: impl IntoIterator<Item = Div>, cx: &App) -> Div {
    let items = column().gap_0().children(rows);
    div()
        .flex_1()
        .min_h_0()
        .overflow_hidden()
        .child(feedback::skeleton(
            "resource-search-status",
            "resource-results-pulse",
            message,
            items,
            cx,
        ))
}

pub fn pagination(cx: &App) -> Div {
    let arrow = || block(cx).size(ui_length(BUTTON_MEDIUM));
    let controls = row()
        .gap(ui_length(SPACE_S3))
        .child(arrow())
        .child(
            block(cx)
                .w(ui_length(METRIC_PLACEHOLDER_VALUE))
                .h(ui_length(METRIC_PLACEHOLDER_LINE)),
        )
        .child(arrow());
    div().child(skeleton_pulse("resource-pages-pulse", controls, cx))
}
