//! A settings destination keeps its icon and title when moving from the tabs to search.
use crate::design_system::{Button, Continuous as _, Curve, IconName, sized_icon, tokens::*};
use crate::row;
use gpui_kit::{ElementId, ParentElement as _, Styled as _, div};

pub struct Destination {
    pub title: &'static str,
    pub icon: IconName,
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
            row()
                .w_full()
                .h(ui_length(METRIC_MENU_ROW))
                .px(ui_length(SPACE_S4))
                .gap(ui_length(SPACE_S3))
                .bg(fill.blend(c.surface_hover.opacity(f.hover)))
                .g2(Curve::Control)
                .text_color(ink)
                .child(sized_icon(self.icon, ICON_SMALL))
                .child(TEXT_ACTION.label(div().flex_1().min_w_0().truncate(), title))
                .child(TEXT_LABEL.label(div(), label))
                .child(sized_icon(IconName::ArrowRight, ICON_SMALL))
        })
        .full_width()
        .selected_in_content(active)
    }
}
