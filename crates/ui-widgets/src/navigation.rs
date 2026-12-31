//! Shared detail navigation, compact icon surfaces and counted destinations.
pub mod viewer;

use crate::design_system::{
    Button, ButtonState, Continuous as _, Curve, IconName, action_glyph, animated_icon, palette,
    sized_icon, tokens::*,
};
use crate::staging::{icon_ink, selected_detail, stage_hover, units};
use crate::{column, row};
use gpui_kit::{
    App, ElementId, FontWeight, Hsla, ParentElement as _, Rems, SharedString, Styled as _, div,
    prelude::FluentBuilder as _, px,
};

pub fn icon_button(
    id: &'static str,
    label: impl Into<SharedString>,
    glyph: IconName,
    size: Rems,
    base: Hsla,
    ink: Option<Hsla>,
    c: Palette,
) -> Button {
    Button::animated(id, label, 180, move |f| {
        row()
            .justify_center()
            .size(size)
            .bg(base.blend(c.surface_hover.opacity(f.tint)))
            .g2(Curve::Control)
            .when_some(ink, |face, color| face.text_color(color))
            .child(sized_icon(glyph, ICON_INLINE))
    })
    .touch_target()
}

pub struct Destination {
    pub label: &'static str,
    pub number: String,
    pub notice: Option<String>,
    pub selected: bool,
}

impl Destination {
    pub fn button(
        self,
        id: impl Into<ElementId>,
        name: String,
        size: (f32, f32),
        stacked: bool,
        c: Palette,
    ) -> Button {
        let Self {
            label,
            number,
            notice,
            selected,
        } = self;
        Button::animated(id, name, 180, move |f| {
            let press = f.tint.max(f.depth.clamp(0., 1.));
            let (fill, ink, dim) = if selected {
                (
                    c.surface_selected,
                    c.on_selected,
                    selected_detail(c.on_selected),
                )
            } else {
                let fill = c.surface.blend(c.surface_hover.opacity(press));
                (fill, c.text, c.text_muted)
            };
            let style = if stacked { TEXT_CAPTION } else { TEXT_LABEL };
            let number = style
                .label(div().flex_shrink_0().text_color(dim), number)
                .font_weight(FontWeight::MEDIUM);
            let text = style
                .label(div().min_w_0().truncate(), label)
                .font_weight(FontWeight::MEDIUM);
            // The rounded fill is a layer of its own, so it must precede the text.
            let face = if stacked { column() } else { row() }
                .w(units(size.0))
                .h(units(size.1))
                .px(ui_length(SPACE_S2))
                .bg(fill)
                .g2(Curve::Control)
                .text_color(ink);

            if stacked {
                face.gap_0().justify_center().child(text).child(number)
            } else {
                face.gap(ui_length(SPACE_S1))
                    // A long update notice gives way before the category name does.
                    .child(if notice.is_some() {
                        text.flex_shrink_0()
                    } else {
                        text.flex_1()
                    })
                    .children(notice.map(|notice| {
                        TEXT_CAPTION
                            .label(div().flex_1().min_w_0().truncate().text_right(), notice)
                            .text_color(dim)
                            .font_weight(FontWeight::MEDIUM)
                    }))
                    .child(number)
            }
        })
        .focus_curve(Curve::Control)
        .selected_in_content(selected)
    }
}

pub fn square(
    id: &'static str,
    label: &'static str,
    glyph: IconName,
    enabled: bool,
    height: f32,
    inner: Curve,
    c: Palette,
) -> Button {
    Button::animated(id, label, 180, move |f| {
        let ink = if !enabled {
            c.text_disabled
        } else {
            icon_ink(c, f.hover)
        };

        row()
            .size(units(height))
            .justify_center()
            .bg(c.surface_raised.blend(stage_hover(c, f.hover)))
            .g2(inner)
            .text_color(ink)
            .child(animated_icon(glyph, ICON_MEDIUM, f))
    })
    .state(ButtonState::disabled_if(!enabled))
}

pub fn toolbar_action(
    id: impl Into<gpui_kit::ElementId>,
    label: &'static str,
    glyph: IconName,
    disabled: bool,
    cx: &App,
) -> Button {
    let c = palette(cx);
    Button::animated(id, label, 200, move |motion| {
        row()
            .h(ui_length(BUTTON_MEDIUM))
            .gap(ui_length(SPACE_S2))
            .px(ui_length(SPACE_S2))
            .bg(c.surface_hover.opacity(motion.hover))
            .g2(Curve::Control)
            .text_color(if disabled { c.text_disabled } else { c.text })
            .whitespace_nowrap()
            .child(action_glyph(glyph, ui_length(ICON_SMALL), motion))
            .child(
                TEXT_BODY
                    .label(div(), label)
                    .font_weight(FontWeight::MEDIUM),
            )
    })
    .state(ButtonState::disabled_if(disabled))
}
