use gpui_kit::{
    App, IntoElement, ParentElement as _, PathBuilder, Styled as _, canvas, div, point,
};

use super::palette;
use super::tokens::{BUTTON_SMALL, ICON_LARGE, RADIUS_NONE};

pub(crate) fn bamboo_mark(cx: &App) -> impl IntoElement {
    scaled_bamboo_mark(cx, 1.0)
}

pub(crate) fn scaled_bamboo_mark(cx: &App, scale: f32) -> impl IntoElement {
    let colors = palette(cx);
    let mark = canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            let at = |x, y| bounds.origin + point(bounds.size.width * x, bounds.size.height * y);
            let mut bamboo = PathBuilder::fill();

            // The breaks between the three sections read as bamboo nodes at 24 px.
            let stem = |y| 0.25 + (0.91 - y) * 0.28;
            for (top, bottom) in [(0.12, 0.29), (0.34, 0.53), (0.58, 0.91)] {
                bamboo.move_to(at(stem(top), top));
                bamboo.line_to(at(stem(top) + 0.11, top));
                bamboo.line_to(at(stem(bottom) + 0.11, bottom));
                bamboo.line_to(at(stem(bottom), bottom));
                bamboo.close();
            }

            bamboo.move_to(at(0.47, 0.43));
            bamboo.curve_to(at(0.09, 0.23), at(0.30, 0.20));
            bamboo.curve_to(at(0.47, 0.43), at(0.20, 0.45));
            bamboo.close();

            bamboo.move_to(at(0.45, 0.51));
            bamboo.curve_to(at(0.91, 0.28), at(0.63, 0.30));
            bamboo.curve_to(at(0.45, 0.51), at(0.80, 0.56));
            bamboo.close();

            bamboo.move_to(at(0.39, 0.69));
            bamboo.curve_to(at(0.74, 0.62), at(0.56, 0.52));
            bamboo.curve_to(at(0.39, 0.69), at(0.59, 0.76));
            bamboo.close();

            if let Ok(path) = bamboo.build() {
                window.paint_path(path, colors.accent);
            }
        },
    )
    .size(ICON_LARGE * scale);

    div()
        .size(BUTTON_SMALL * scale)
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(RADIUS_NONE)
        .bg(colors.surface)
        .child(mark)
}
