use gpui_kit::{App, IntoElement, ParentElement as _, Styled as _, div, img};

use super::tokens::{BUTTON_SMALL, ICON_LARGE, RADIUS_NONE};
use super::{Appearance, palette};

pub(crate) fn bamboo_mark(cx: &App) -> impl IntoElement {
    scaled_bamboo_mark(cx, 1.0)
}

pub(crate) fn scaled_bamboo_mark(cx: &App, scale: f32) -> impl IntoElement {
    let asset = match Appearance::current(cx) {
        Appearance::Light => "desktop/bamboo-light.png",
        Appearance::Dark => "desktop/bamboo-dark.png",
    };
    div()
        .size(BUTTON_SMALL * scale)
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(RADIUS_NONE)
        .bg(palette(cx).surface)
        .child(img(asset).size(ICON_LARGE * scale))
}
