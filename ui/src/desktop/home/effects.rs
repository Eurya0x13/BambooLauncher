//! Motion lives inside fixed rectangles so hit testing never depends on a transform.
use super::*;
use gpui_kit::{PathBuilder, canvas};

pub(in crate::desktop) use bamboo_ui_widgets::{glyph, motion::panel_shadow};

pub(super) fn check(side: f32, amount: f32) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            if amount <= 0. {
                return;
            }

            let unit = side / 24.;
            let xy = |x: f32, y: f32| bounds.origin + point(px(unit * x), px(unit * y));
            let mut path = PathBuilder::stroke(px(unit * 2.5));
            let length = amount * 14.;
            let a = length.min(4.5);
            let b = (length - 4.5).max(0.);
            path.move_to(xy(5., 12.));
            path.line_to(xy(5. + a, 12. + a));
            if b > 0. {
                path.line_to(xy(9.5 + b, 16.5 - b));
            }

            if let Ok(path) = path.build() {
                window.paint_path(path, window.text_style().color);
            }
        },
    )
    .size(px(side))
}
