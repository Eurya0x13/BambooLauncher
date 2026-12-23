use std::time::Duration;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, App, Div, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, StatefulInteractiveElement as _, Styled as _, div, px, relative,
};

use super::{column, palette, row};
use crate::design_system::{spring_phase, tokens::*};

// Animate each region once, never each bar or list item.
fn pulse(id: &'static str, content: Div, cx: &App) -> AnyElement {
    if cx.reduce_motion() {
        return content.into_any_element();
    }

    content
        .with_animation(
            id,
            Animation::new(Duration::from_millis(1500)).repeat(),
            |group, t| group.opacity(0.6 + 0.4 * spring_phase((2. * t - 1.).abs())),
        )
        .into_any_element()
}

fn bar(width: f32, height: f32, cx: &App) -> Div {
    div()
        .w(relative(width))
        .h(ui_length(px(height)))
        .flex_shrink_0()
        .rounded(RADIUS_CHIP)
        .bg(palette(cx).text.opacity(0.13))
}

fn thumbnail(cx: &App) -> Div {
    div()
        .size(RESOURCE_RESULT_THUMBNAIL_SIZE)
        .flex_shrink_0()
        .rounded(RADIUS_CONTROL)
        .bg(palette(cx).text.opacity(0.11))
}

pub fn results(message: &'static str, compact: bool, cx: &App) -> Div {
    let rows = column().gap_0().children(
        [
            0.43, 0.66, 0.54, 0.71, 0.38, 0.58, 0.48, 0.63, 0.42, 0.56, 0.68, 0.47,
        ]
        .into_iter()
        .enumerate()
        .map(|(index, width)| {
            row()
                .flex_shrink_0()
                .px(SPACE_S3)
                .py(SPACE_S3)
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
                .when(!compact, |line| {
                    line.child(div().w(px(80.)).child(bar(0.7, 10., cx)))
                })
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

fn fields(cx: &App) -> Div {
    column()
        .child(bar(0.2, 12., cx))
        .child(bar(1., 36., cx))
        .children([0.26, 0.18, 0.34, 0.21].into_iter().map(|width| {
            row()
                .justify_between()
                .h(ui_length(px(28.)))
                .child(bar(0.32, 10., cx))
                .child(bar(width, 10., cx))
        }))
}

pub fn detail(cx: &App) -> AnyElement {
    let preview = column()
        .gap(SPACE_S4)
        .child(
            row().child(thumbnail(cx)).child(
                column()
                    .flex_1()
                    .gap(SPACE_S2)
                    .child(bar(0.86, 16., cx))
                    .child(bar(0.6, 16., cx)),
            ),
        )
        .child(bar(0.45, 16., cx))
        .child(bar(0.76, 10., cx))
        .child(
            column()
                .gap(SPACE_S2)
                .child(bar(0.96, 10., cx))
                .child(bar(0.9, 10., cx))
                .child(bar(0.56, 10., cx)),
        )
        .child(fields(cx));
    pulse("resource-detail-pulse", preview, cx)
}

pub fn versions(cx: &App) -> impl IntoElement {
    div()
        .id("resource-version-status")
        .role(Role::Status)
        .aria_label(tr!("正在读取可用版本…"))
        .child(pulse("resource-version-pulse", fields(cx), cx))
}
