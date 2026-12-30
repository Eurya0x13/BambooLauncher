//! Viewer controls receive labels and selection progress from the owner of the camera.
use super::*;
use gpui_kit::{linear_color_stop, linear_gradient};

/// The highlight can still be moving while the accessibility selection is committed.
pub struct Presets {
    pub compact: bool,
    pub pocket: bool,
    pub width: f32,
    pub colors: Palette,
}

impl Presets {
    pub fn button(
        &self,
        id: impl Into<ElementId>,
        label: &'static str,
        active: bool,
        mark: f32,
    ) -> Button {
        let compact = self.compact;
        let pocket = self.pocket;
        let c = self.colors;
        let pad = if compact {
            7.
        } else {
            (self.width * 0.01).clamp(8., 16.)
        };
        Button::animated(id, label, 290, move |f| {
            let style = if compact { TEXT_LABEL } else { TEXT_BODY };
            let center = 0.5 * (1. - mark);
            row()
                .relative()
                .justify_center()
                .h(if pocket {
                    METRIC_LIST_DENSE
                } else {
                    BUTTON_MEDIUM
                })
                .px(px(pad))
                .text_color(c.text_muted.blend(c.text.opacity(mark)))
                .bg(c.surface_hover.opacity(f.tint * (1. - mark)))
                .child(div().absolute().inset_0().bg(linear_gradient(
                    180.,
                    linear_color_stop(c.surface_selected.opacity(0.), 0.04),
                    linear_color_stop(c.surface_selected.opacity(mark), 1.),
                )))
                .child(
                    div()
                        .relative()
                        .top(px(f.depth))
                        .child(style.label(div(), label).font_weight(FontWeight::MEDIUM)),
                )
                .child(
                    div()
                        .absolute()
                        .bottom_0()
                        .left(gpui_kit::relative(center))
                        .w(gpui_kit::relative(mark))
                        .h(STROKE_FOCUS)
                        .bg(c.accent),
                )
        })
        .selected_in_content(active)
    }
}
