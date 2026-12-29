//! List links with stable hit targets, even when the entry's action or status changes.
use super::ListRow;
use crate::design_system::{
    Button, Continuous as _, Curve, IconName, PickerBar, animated_icon, sized_icon, tokens::*,
};
use crate::row;
use crate::staging::{icon_ink, units};
use gpui_kit::{
    Div, ElementId, IntoElement, ParentElement as _, SharedString, Styled as _, div,
    prelude::FluentBuilder as _, px,
};

impl ListRow {
    pub fn picker(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        active: bool,
        line: Div,
        status: Div,
        c: Palette,
    ) -> Button {
        PickerBar::item(
            Button::animated(id, label, 150, move |f| {
                let fill = if active {
                    c.surface_selected
                } else {
                    c.floating_surface()
                };
                row()
                    .w_full()
                    .h(ui_length(TOOLBAR_FIELD_HEIGHT))
                    .px(ui_length(SPACE_S3))
                    .justify_between()
                    .bg(c.state_layer(fill, f.hover, f.depth))
                    .g2(Curve::Control)
                    .child(line)
                    .child(row().gap(ui_length(SPACE_S2)).child(status))
            })
            .selected_in_content(active),
        )
    }

    /// Inactive items remain navigable. The caller controls whether the link is actionable.
    pub fn artwork_link(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        mark: impl IntoElement + 'static,
        details: Div,
        note: Option<Div>,
        height: f32,
        enabled: bool,
        c: Palette,
    ) -> Button {
        Button::animated(id, label, 160, move |motion| {
            row()
                .w_full()
                .min_w_0()
                .gap(ui_length(SPACE_COMPACT))
                .h(units(height - logical::SPACE_S1))
                .child(
                    div()
                        .relative()
                        .flex_shrink_0()
                        .top(px(motion.icon_depth) - SPACE_MICRO * motion.icon_hover)
                        .opacity(if enabled { 1. } else { 0.55 })
                        .child(mark),
                )
                .child(details.when(!enabled, |text| text.text_color(c.text_muted)))
                .children(note)
        })
        .full_width()
        .focus_inside(Curve::Control)
    }
}

pub struct ActionRow {
    pub title: String,
    pub caption: Option<String>,
    pub icon: IconName,
    pub action: &'static str,
    pub glyph: IconName,
}

impl ActionRow {
    /// Keep the action in the accessible name when the compact row hides its trailing label.
    pub fn button(
        self,
        id: impl Into<ElementId>,
        stage: bool,
        row_height: f32,
        c: Palette,
    ) -> Button {
        let Self {
            title,
            caption,
            icon,
            action,
            glyph,
        } = self;
        Button::animated(id, format!("{action} · {title}"), 190, move |f| {
            let ink = icon_ink(c, f.hover);

            if stage {
                // A 46-unit face leaves 38 for the two lines and their gap.
                let text = ListRow::label_group(
                    Some(TEXT_LABEL.label(div().truncate(), title)),
                    caption.map(|caption| {
                        TEXT_CAPTION.label(div().text_color(c.text_muted).truncate(), caption)
                    }),
                )
                .gap(ui_length(SPACE_MICRO));
                return ListRow::face(c, f, false, Some(icon), text, glyph)
                    .h(units(row_height - logical::SPACE_MICRO))
                    .overflow_hidden();
            }
            row()
                .w_full()
                .h(units(row_height - logical::SPACE_S1))
                .px(ui_length(SPACE_TIGHT))
                .gap(ui_length(SPACE_COMPACT))
                .bg(c.state_layer(c.surface, f.hover, f.depth))
                .g2(Curve::Control)
                .child(
                    div()
                        .size(ui_length(BUTTON_MEDIUM))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(c.control_surface())
                        .text_color(c.accent_ink)
                        .g2(Curve::Control)
                        .child(animated_icon(icon, ICON_MEDIUM, f)),
                )
                .child(
                    ListRow::label_group(
                        Some(TEXT_ACTION.label(div().truncate().text_color(ink), title)),
                        caption.map(|caption| {
                            TEXT_CAPTION.label(
                                div()
                                    .truncate()
                                    .text_ellipsis_start()
                                    .text_color(c.text_muted),
                                caption,
                            )
                        }),
                    )
                    .flex_1(),
                )
                .child(
                    row()
                        .flex_shrink_0()
                        .gap(ui_length(SPACE_S1))
                        .text_color(c.text_muted)
                        .child(TEXT_DETAIL.label(div(), action))
                        .child(sized_icon(glyph, ICON_INLINE)),
                )
        })
        .full_width()
        .focus_inside(Curve::Control)
    }
}
