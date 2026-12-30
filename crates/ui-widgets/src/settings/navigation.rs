//! A settings destination keeps its icon and title when moving from the tabs to search.
use crate::design_system::{Button, Continuous as _, Curve, IconName, sized_icon, tokens::*};
use crate::row;
use gpui_kit::{Div, ElementId, ParentElement as _, Styled as _, div};

pub struct Destination {
    pub title: &'static str,
    pub icon: IconName,
}

fn result_row() -> Div {
    row()
        .w_full()
        .min_h(ui_length(METRIC_MENU_ROW))
        .px(ui_length(SPACE_S4))
        .py(ui_length(SPACE_S2))
        .gap(ui_length(SPACE_S3))
}

// Keep both icons outside the wrapping text. The category shares the first
// line only when both labels fit at their natural width.
fn result_labels(title: &'static str, category: &'static str) -> Div {
    let label = || div().min_w_0().max_w_full().whitespace_normal();
    row()
        .flex_1()
        .min_w_0()
        .flex_wrap()
        .justify_between()
        .gap_x(ui_length(SPACE_S3))
        .gap_y(ui_length(SPACE_S1))
        .child(TEXT_ACTION.label(label(), title))
        .child(TEXT_LABEL.label(label(), category))
}

impl Destination {
    pub fn result(
        self,
        id: impl Into<ElementId>,
        title: &'static str,
        active: bool,
        c: Palette,
    ) -> Button {
        let label = self.title;
        let aria = format!("{title} · {label}");
        Button::animated(id, aria, MOTION_FAST.as_millis() as u64, move |f| {
            let fill = if active {
                c.surface_selected
            } else {
                c.surface
            };
            let ink = if active { c.on_selected } else { c.text };
            result_row()
                .bg(fill.blend(c.surface_hover.opacity(f.hover)))
                .g2(Curve::Control)
                .text_color(ink)
                .child(sized_icon(self.icon, ICON_SMALL))
                .child(result_labels(title, label))
                .child(sized_icon(IconName::ArrowRight, ICON_SMALL))
        })
        .full_width()
        .selected_in_content(active)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::FlexWrap;

    #[test]
    fn long_search_results_wrap_inside_a_growing_hit_target() {
        let mut face = result_row();
        assert!(face.style().size.height.is_none());
        assert_eq!(
            face.style().min_size.height,
            Some(ui_length(METRIC_MENU_ROW).into())
        );
        let mut text = result_labels("Horizontal Sensitivity (X)", "Controls & Layout");
        assert_eq!(text.style().flex_wrap, Some(FlexWrap::Wrap));
        assert!(text.style().size.height.is_none());
    }
}
