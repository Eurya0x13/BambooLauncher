use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Div, InteractiveElement as _, ParentElement as _, Role, StatefulInteractiveElement as _,
    Styled as _, div, px, relative,
};

use super::{column, palette, row};
pub use crate::design_system::skeleton_pulse as pulse;
use crate::design_system::{Continuous as _, Curve, tokens::*};

fn bar(width: f32, height: f32, cx: &App) -> Div {
    div()
        .w(relative(width))
        .h(ui_length(px(height)))
        .flex_shrink_0()
        .bg(palette(cx).text.opacity(0.13))
        .g2(Curve::Chip)
}

fn thumbnail(cx: &App) -> Div {
    div()
        .flex_shrink_0()
        .bg(palette(cx).text.opacity(0.11))
        .size(ui_length(RESOURCE_RESULT_THUMBNAIL_SIZE))
        .g2(Curve::Control)
}

pub fn results(message: &'static str, cx: &App) -> Div {
    let rows = column().gap_0().children(
        [
            0.43, 0.66, 0.54, 0.71, 0.38, 0.58, 0.48, 0.63, 0.42, 0.56, 0.68, 0.47,
        ]
        .into_iter()
        .enumerate()
        .map(|(index, width)| {
            row()
                .flex_shrink_0()
                .p(ui_length(SPACE_S3))
                .border_b(STROKE_DIVIDER)
                .border_color(palette(cx).border)
                .child(thumbnail(cx))
                .child(
                    column()
                        .flex_1()
                        .gap(SPACE_S2)
                        .child(bar(width, 14., cx))
                        .child(bar(0.94, 9., cx))
                        .when(index % 3 != 1, |text| {
                            text.child(bar(0.8 - width * 0.5, 9., cx))
                        }),
                )
                .child(div().w(METRIC_PLACEHOLDER_ACTION).child(bar(0.7, 10., cx)))
        }),
    );

    column()
        .h_full()
        .min_h_0()
        .overflow_hidden()
        .gap(SPACE_S2)
        .child(
            row()
                .h(ui_length(BUTTON_SMALL))
                .flex_shrink_0()
                .justify_between()
                .child(
                    TEXT_CAPTION.apply(
                        div()
                            .id("resource-search-status")
                            .role(Role::Status)
                            .text_color(palette(cx).text_muted)
                            .child(message),
                    ),
                )
                .child(bar(0.22, 16., cx)),
        )
        .child(pulse("resource-results-pulse", rows, cx))
}
