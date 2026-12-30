//! Actions anchored to a result row, detail heading or footer.
use crate::design_system::{
    Button, ButtonState, Continuous as _, ControlSize, Curve, IconName, animated_icon, tokens::*,
};
use crate::row;
use crate::staging::{icon_ink, stage_hover, units};
use gpui_kit::{ElementId, FontWeight, ParentElement as _, SharedString, Styled as _, div, px};

#[derive(Clone, Copy)]
pub enum QuickAction {
    Ready(&'static str),
    Done(&'static str),
}

impl QuickAction {
    /// Keep the same horizontal slot as the action progresses.
    pub fn button(
        self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        width: f32,
        c: Palette,
    ) -> Button {
        Button::animated(id, label, 160, move |f| {
            let bg = c.state_layer(c.control_surface(), f.hover, f.depth);
            row()
                .relative()
                .top(px(f.depth))
                .justify_center()
                .w(units(width))
                .h(ui_length(BUTTON_MEDIUM))
                .bg(bg)
                .g2(Curve::Control)
                .text_color(c.text)
                .child(
                    TEXT_BODY
                        .label(
                            div(),
                            match self {
                                Self::Ready(text) | Self::Done(text) => text,
                            },
                        )
                        .font_weight(FontWeight::SEMIBOLD),
                )
        })
        .state(ButtonState::disabled_if(!matches!(self, Self::Ready(_))))
    }
}

pub fn back(id: impl Into<ElementId>, label: &'static str, c: Palette) -> Button {
    Button::animated(id, label, 200, move |f| {
        row()
            .justify_center()
            .size(ui_length(BUTTON_MEDIUM))
            .mr(ui_length(SPACE_COMPACT))
            .bg(c.surface.blend(stage_hover(c, f.hover)))
            .g2(Curve::Control)
            .text_color(icon_ink(c, f.hover))
            .child(animated_icon(IconName::ArrowLeft, ICON_SMALL, f))
    })
}

pub fn disclosure(
    id: impl Into<ElementId>,
    arrow: &'static str,
    label: String,
    expanded: bool,
    c: Palette,
) -> Button {
    Button::animated(id, label.clone(), 160, move |f| {
        row()
            .flex_none()
            .whitespace_nowrap()
            .gap(ui_length(SPACE_S1))
            .h(ui_length(BUTTON_SMALL))
            .px(ui_length(SPACE_S2))
            .bg(stage_hover(c, f.hover.max(f.tint)))
            .g2(Curve::Control)
            .text_color(c.text)
            .child(TEXT_BODY.label(div(), label))
            .child(crate::menu::Arrow {
                id: arrow,
                open: expanded,
                size: ICON_INLINE,
                scale: f.icon_scale(),
            })
    })
    .size(ControlSize::Small)
    .focus_curve(Curve::Control)
}
