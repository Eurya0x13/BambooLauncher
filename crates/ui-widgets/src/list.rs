mod actions;
mod choice;
mod links;

use crate::design_system::{
    Button, ButtonMotion, Continuous as _, Curve, IconName, palette, sized_icon, tokens::*,
};
use crate::settings::{Section, SettingRow};
use crate::{column, row};
pub use actions::{QuickAction, back, disclosure};
pub use choice::{ChoiceCard, PickerOption};
use gpui_kit::{
    App, Div, ElementId, InteractiveElement as _, ParentElement as _, Role, Stateful,
    StatefulInteractiveElement as _, Styled as _, div, px,
};
use gpui_kit::{Hsla, IntoElement, Pixels, SharedString};
pub use links::ActionRow;

const STAGE_ROW_INSET: f32 = logical::SPACE_TIGHT;
const ROW_PADDING: Pixels = SPACE_S1;

pub fn panel_rule(cx: &App) -> Div {
    div()
        .flex_shrink_0()
        .h(STROKE_DIVIDER)
        .bg(palette(cx).divider())
}

/// A list item keeps its accessibility identity even when its body changes.
pub struct ListRow;

impl ListRow {
    pub fn item(id: impl Into<ElementId>, content: Div) -> Stateful<Div> {
        content.id(id).role(Role::ListItem).w_full()
    }

    /// Navigation rows use the same section geometry as settings. The action's
    /// inset belongs to its hit target, so only apply it once.
    pub fn group(rows: impl IntoIterator<Item = Button>, cx: &App) -> Section {
        let rows = rows.into_iter().map(|button| {
            div()
                .mx(ui_length(-px(STAGE_ROW_INSET)))
                .child(button.full_width().grouped_row())
        });
        Section::on(palette(cx).paper()).children(rows)
    }

    /// Leave height unconstrained so translated hints can wrap.
    pub fn navigation(
        id: impl Into<ElementId>,
        label: impl Into<gpui_kit::SharedString>,
        active: bool,
        glyph: Option<IconName>,
        text: Div,
        c: Palette,
    ) -> Button {
        Button::animated(id, label, 180, move |f| {
            Self::face(c, f, active, glyph, text, IconName::ChevronRight)
        })
        .focus_inside(Curve::Control)
    }

    pub fn face(
        c: Palette,
        f: ButtonMotion,
        active: bool,
        glyph: Option<IconName>,
        text: Div,
        trailing: IconName,
    ) -> Div {
        let fill = if active {
            c.surface_selected
        } else {
            c.surface_hover.opacity(f.tint.max(f.depth.clamp(0., 1.)))
        };

        row()
            .w_full()
            .min_h(ui_length(METRIC_PANEL_ROW))
            .px(ui_length(px(STAGE_ROW_INSET)))
            .py(ui_length(ROW_PADDING))
            .gap(ui_length(SPACE_S4))
            .bg(fill)
            .g2(Curve::Control)
            .children(glyph.map(|icon| SettingRow::icon_tile(icon, c)))
            .child(text.flex_1().min_w_0())
            .child(
                div()
                    .flex_shrink_0()
                    .text_color(c.text_muted)
                    .child(sized_icon(trailing, ICON_COMPACT)),
            )
    }

    /// Match settings row heights, allowing either line to wrap in narrow lists.
    pub fn navigation_labels(title: impl Into<SharedString>, hint: &str, cx: &App) -> Div {
        let (height, padding) = SettingRow::dimensions(hint);
        // The navigation face already pads both edges of the content.
        SettingRow::labels(title, hint, cx)
            .min_h(ui_length(height - ROW_PADDING * 2.))
            .py(ui_length(padding - ROW_PADDING))
    }

    /// A supporting line can contain a status marker as well as text.
    pub fn label_group(title: Option<Div>, detail: Option<Div>) -> Div {
        column()
            .justify_center()
            .gap(ui_length(SPACE_S1))
            .children(title)
            .children(detail)
    }

    /// Either line can be absent, without reserving space for it.
    pub fn summary(
        title: Option<impl Into<SharedString>>,
        detail: Option<impl Into<SharedString>>,
        tone: Hsla,
    ) -> Div {
        Self::label_group(
            title.map(|text| TEXT_SETTINGS_BODY.label(div().truncate(), text)),
            detail.map(|text| {
                TEXT_SETTINGS_SUPPORTING.label(div().truncate().text_color(tone), text)
            }),
        )
    }

    pub fn with_artwork(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        selected: bool,
        artwork: impl IntoElement + 'static,
        text: Div,
        height: Pixels,
        c: Palette,
    ) -> Button {
        Button::animated(id, label, 160, move |f| {
            row()
                .w_full()
                .h(ui_length(height))
                .px(ui_length(SPACE_COMPACT))
                .gap(ui_length(SPACE_S3))
                .bg(c.surface_hover.opacity(f.hover))
                .g2(Curve::Control)
                .child(div().flex_shrink_0().child(artwork))
                .child(text.flex_1().min_w_0())
        })
        .full_width()
        .selected_in_content(selected)
    }
}
