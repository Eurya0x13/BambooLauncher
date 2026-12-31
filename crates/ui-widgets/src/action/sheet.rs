//! Auxiliary sheet actions leave the primary control visually dominant.
use super::*;

pub fn cancel(id: &'static str, label: &'static str, compact: bool, c: Palette) -> Button {
    Button::animated(id, label, 220, move |f| {
        let style = if compact { TEXT_LABEL } else { TEXT_BODY };
        row()
            .relative()
            .top(px(f.depth))
            .h(BUTTON_MEDIUM)
            .px(ui_length(if compact { SPACE_S1 } else { SPACE_TIGHT }))
            .bg(c.surface_hover.opacity(f.tint))
            .g2(Curve::Control)
            .text_color(c.text.blend(c.accent_ink.opacity(f.tint)))
            .child(style.label(div(), label))
    })
}

pub fn dismiss(id: &'static str, label: &'static str, c: Palette) -> Button {
    Button::animated(id, label, 330, move |f| {
        row()
            .size(BUTTON_SMALL)
            .justify_center()
            .bg(c.surface_hover.opacity(f.tint))
            .g2(Curve::Control)
            .text_color(c.text.blend(c.accent_ink.opacity(f.tint)))
            .child(glyph(IconName::X, 19., 90. * f.icon_hover, f.icon_scale()))
    })
    .touch_target()
    .layout_scale(0.89)
}
