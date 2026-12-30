//! Settings surfaces and row presentations. Page state owns the search query and scroll handles.
// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// Adapted MochiListCard, its grouped separators and MochiListIconTile to GPUI.
mod appearance;
mod field;
mod highlight;
mod navigation;
mod select;
mod slider;
mod tracked;

pub use appearance::{color_chip, custom_color, preview_choice, swatch};
pub use field::select_field;
pub use navigation::Destination;
pub use select::Select;
pub use tracked::TrackedRow;

use crate::design_system::{
    Button, ButtonVariant, Continuous as _, Curve, IconName, Spring, disclosure_body, palette,
    sized_icon, tokens::*,
};
use crate::staging::units;
use crate::{column, list::ListRow, row};
use gpui_kit::{
    AnyElement, App, Div, ElementId, Hsla, IntoElement, ParentElement as _, Pixels, RenderOnce,
    SharedString, Styled as _, Window, div, px,
};
use std::{cell::Cell, time::Instant};

pub fn stack() -> Div {
    column().w_full().flex_none().gap(ui_length(SPACE_S7))
}

/// MochiListSectionHeader uses the navigation title face above regular row labels.
pub fn heading(title: &'static str, cx: &App) -> Div {
    TEXT_SETTINGS_TITLE
        .apply_title(div())
        .min_w_0()
        .truncate()
        .text_color(palette(cx).text_muted)
        .child(title)
}

#[derive(Clone, Copy)]
pub struct Panel {
    compact: bool,
}

// Paint inside the existing bounds so a thicker selection never moves the content.
fn outlined_face(colors: Palette, fill: Hsla, curve: Curve, selected: bool) -> Div {
    let (width, ink) = if selected {
        (STROKE_FOCUS, colors.accent)
    } else {
        let opacity = if colors.canvas.l < 0.5 { 0.16 } else { 0.13 };
        (STROKE_CONTROL, colors.text.opacity(opacity))
    };

    div()
        .absolute()
        .inset_0()
        .bg(fill)
        .border(width)
        .border_color(ink)
        .g2_stroke(curve, width)
}

impl Panel {
    const INSET: Pixels = SPACE_S4;

    pub fn new(compact: bool) -> Self {
        Self { compact }
    }

    pub fn inset(self) -> f32 {
        f32::from(Self::INSET)
    }

    pub fn inner_width(self, width: f32) -> f32 {
        (width - 2. * self.inset()).max(0.)
    }

    /// A single surface for free-form content, such as a chart or an editor.
    pub fn body(self, cx: &App) -> Div {
        column()
            .w_full()
            .flex_none()
            .relative()
            .px(units(self.inset()))
            .py(ui_length(if self.compact { SPACE_S2 } else { SPACE_S4 }))
            .gap(ui_length(SPACE_S4))
            .bg(palette(cx).surface)
            .g2(Curve::Panel)
    }

    pub fn section(self, cx: &App) -> Section {
        Section::on(palette(cx).surface)
    }

    pub fn group(self, title: &'static str, cx: &App) -> Section {
        self.section(cx).header(heading(title, cx))
    }

    fn action_outset(self) -> Pixels {
        px(self.inset()) - SPACE_S2
    }

    /// Leave a gutter for hover and keyboard focus. The button's transparent border
    /// counts towards the padding that aligns its content with the group heading.
    pub fn action_row(self, button: Button, vertical: Pixels) -> Div {
        let outset = self.action_outset();
        div().mx(ui_length(-outset)).child(
            button
                .full_width()
                .grouped_row()
                .tile()
                .variant(ButtonVariant::Ghost)
                .padding(outset - STROKE_CONTROL, vertical),
        )
    }
}

/// A single continuous card. The optional header sits outside its outline.
pub struct Section {
    fill: Hsla,
    divider_inset: Pixels,
    row_height: Pixels,
    header: Option<AnyElement>,
    rows: Vec<SectionRow>,
}

struct SectionRow {
    content: AnyElement,
    fold: Option<Fold>,
}

struct Fold {
    id: ElementId,
    open: bool,
    children: Vec<SectionRow>,
}

impl gpui_kit::ParentElement for Section {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.rows
            .extend(elements.into_iter().map(|content| SectionRow {
                content,
                fold: None,
            }));
    }
}

/// MochiListCard centers a half-unit stroke on the row boundary. GPUI snaps
/// quads to device pixels, so distribute the ink over both adjacent pixels.
struct SectionRule {
    inset: Pixels,
}

impl SectionRule {
    fn coverage(scale: f32) -> (Pixels, f32) {
        let half = STROKE_DIVIDER * 0.25;
        let extent = (f32::from(half) * scale).ceil() / scale;
        (px(extent), 0.6 * f32::from(half) / extent)
    }
}

/// A disclosure body follows its trigger, so even its first row owns a separator.
/// The clip and opacity that animate the body also apply to its separators.
fn separated<T>(
    rows: Vec<T>,
    inset: Pixels,
    follows_trigger: bool,
) -> impl Iterator<Item = (Option<SectionRule>, T)> {
    rows.into_iter().enumerate().map(move |(index, row)| {
        let rule = (follows_trigger || index > 0).then_some(SectionRule { inset });
        (rule, row)
    })
}

impl Section {
    pub fn on(fill: Hsla) -> Self {
        Self {
            fill,
            divider_inset: Panel::INSET,
            row_height: METRIC_SETTINGS_ROW,
            header: None,
            rows: Vec::new(),
        }
    }

    /// Use the panel list rhythm for short rows without setting controls.
    pub fn panel_rows(mut self) -> Self {
        self.row_height = METRIC_PANEL_ROW;
        self
    }

    /// All titles in this group follow the same leading symbol column.
    pub fn with_symbols(mut self) -> Self {
        self.divider_inset = Panel::INSET + SettingRow::symbol_column();
        self
    }

    pub fn header(mut self, header: impl IntoElement) -> Self {
        self.header = Some(header.into_any_element());
        self
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Keep child rows inside the same card while they expand or collapse.
    pub fn child_disclosure(
        mut self,
        id: impl Into<ElementId>,
        open: bool,
        trigger: impl IntoElement,
        children: Vec<AnyElement>,
    ) -> Self {
        self.rows.push(SectionRow {
            content: trigger.into_any_element(),
            fold: Some(Fold {
                id: id.into(),
                open,
                children: children
                    .into_iter()
                    .map(|content| SectionRow {
                        content,
                        fold: None,
                    })
                    .collect(),
            }),
        });
        self
    }

    /// Keep the trigger visible while the remaining rows expand together.
    pub fn disclosure(mut self, id: impl Into<ElementId>, open: bool) -> Div {
        if self.rows.len() > 1 {
            let children = self.rows.split_off(1);
            self.rows[0].fold = Some(Fold {
                id: id.into(),
                open,
                children,
            });
        }
        self.build()
    }

    fn surface(row_height: Pixels) -> Div {
        column()
            .relative()
            .flex_none()
            .w_full()
            .min_h(ui_length(row_height))
            .justify_center()
            .gap_0()
            .px(ui_length(Panel::INSET))
    }

    pub fn build(self) -> Div {
        let inset = ui_length(Panel::INSET);
        let card = highlight::Card::default();
        let rows = column()
            .w_full()
            .relative()
            .flex_none()
            .gap_0()
            .bg(self.fill)
            .g2(Curve::Group)
            .child(card.measure())
            .children(SectionRow::render_all(
                self.rows,
                self.divider_inset,
                self.row_height,
                false,
                card,
            ));

        if let Some(header) = self.header {
            column()
                .w_full()
                .flex_none()
                .gap(ui_length(SPACE_COMPACT))
                .child(div().px(inset).child(header))
                .child(rows)
        } else {
            rows
        }
    }
}

impl SectionRow {
    fn render_all(
        rows: Vec<Self>,
        inset: Pixels,
        row_height: Pixels,
        follows_trigger: bool,
        card: highlight::Card,
    ) -> impl Iterator<Item = Div> {
        separated(rows, inset, follows_trigger).map(move |(rule, row)| {
            let face = div()
                .w_full()
                .flex_none()
                .child(card.row(Section::surface(row_height).child(row.content), rule));
            let Some(fold) = row.fold else {
                return face;
            };

            let body = (!fold.children.is_empty()).then(|| {
                column()
                    .w_full()
                    .flex_none()
                    .gap_0()
                    .children(Self::render_all(
                        fold.children,
                        inset,
                        row_height,
                        true,
                        card.clone(),
                    ))
            });
            let disclosure = disclosure_body(fold.id, body)
                .expanded(fold.open)
                .header(move |_| face);

            div().w_full().flex_none().child(disclosure)
        })
    }
}

// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// MochiListDisclosure's quarter-turn chevron, redrawn as a GPUI vector glyph.
#[derive(IntoElement)]
struct DisclosureArrow {
    id: ElementId,
    open: bool,
}

impl RenderOnce for DisclosureArrow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let now = Instant::now();
        let target = f32::from(self.open);
        let state = window.use_keyed_state((self.id, "fold-angle"), cx, |_, _| {
            Cell::new(Spring::rest(target, now))
        });
        let spring = if cx.reduce_motion() {
            Spring::rest(target, now)
        } else {
            state.read(cx).get().aim(target, now, MOTION_SETTLE)
        };
        state.read(cx).set(spring);
        if spring.moving(now) {
            window.request_animation_frame();
        }
        let size = ui_length(ICON_COMPACT).to_pixels(window.rem_size());
        crate::glyph(
            IconName::ChevronRight,
            size.into(),
            90. * spring.position(now),
            1.,
        )
    }
}

/// One layout for the title, supporting copy and trailing control.
pub struct SettingRow;

impl SettingRow {
    fn symbol_column() -> Pixels {
        METRIC_SETTINGS_LEADING + SPACE_S4
    }

    pub fn arrow(id: impl Into<ElementId>, open: bool) -> impl IntoElement {
        DisclosureArrow {
            id: id.into(),
            open,
        }
    }

    pub fn content_width(width: f32, icon: Option<IconName>) -> f32 {
        if icon.is_some() {
            (width - f32::from(Self::symbol_column())).max(0.)
        } else {
            width
        }
    }

    /// MochiListIconTile uses the same corner-to-side ratio at every scale.
    pub fn icon_tile(icon: IconName, colors: Palette) -> Div {
        let side = METRIC_SETTINGS_LEADING;
        row()
            .flex_none()
            .size(ui_length(side))
            .justify_center()
            .bg(colors.control_surface())
            .g2(Curve::Uniform(side * 0.2237))
            .text_color(colors.text_muted)
            .child(sized_icon(icon, ICON_SMALL))
    }

    pub fn with_icon(icon: Option<IconName>, content: AnyElement, cx: &App) -> Div {
        let Some(icon) = icon else {
            return div().w_full().flex_none().child(content);
        };

        row()
            .w_full()
            .flex_none()
            .min_h(ui_length(METRIC_SETTINGS_ROW))
            .gap(ui_length(SPACE_S4))
            .child(Self::icon_tile(icon, palette(cx)))
            .child(div().flex_1().min_w_0().child(content))
    }

    pub fn line() -> Div {
        row()
            .w_full()
            .min_w_0()
            .min_h(ui_length(METRIC_SETTINGS_ROW))
            .gap(ui_length(SPACE_S4))
            .justify_between()
    }

    pub(crate) fn labels(title: impl Into<SharedString>, hint: &str, cx: &App) -> Div {
        ListRow::label_group(
            Some(Self::label(title, cx)),
            (!hint.is_empty()).then(|| {
                TEXT_SETTINGS_SUPPORTING
                    .label(div().text_color(palette(cx).text_muted), hint.to_owned())
            }),
        )
        .whitespace_normal()
    }

    pub(crate) fn dimensions(hint: &str) -> (Pixels, Pixels) {
        let padding = (METRIC_SETTINGS_ROW - TEXT_SETTINGS_BODY.line_height) * 0.5;
        let height = if hint.is_empty() {
            METRIC_SETTINGS_ROW
        } else {
            METRIC_SETTINGS_ROW_SUPPORTING
        };
        (height, padding)
    }

    pub fn entry(title: &'static str, description: &str, cx: &App) -> Div {
        let (height, padding) = Self::dimensions(description);
        Self::line()
            .min_h(ui_length(height))
            // A tall trailing control needs half the vertical clearance of the labels.
            .py(ui_length(padding * 0.5))
            .child(
                Self::labels(title, description, cx)
                    .py(ui_length(padding * 0.5))
                    .flex_1(),
            )
    }

    /// Keep a single hit target and keyboard focus for the label and checkmark.
    pub fn check(
        id: impl Into<ElementId>,
        label: &'static str,
        checked: bool,
        disabled: bool,
        change: impl Fn(&bool, &mut Window, &mut App) + 'static,
    ) -> impl IntoElement {
        crate::design_system::checkbox(id, label, checked, false, disabled, change)
            .w_full()
            .flex_row_reverse()
            .justify_between()
            .gap(ui_length(SPACE_S3))
            .min_h(ui_length(METRIC_SETTINGS_ROW))
            .child(TEXT_SETTINGS_BODY.label(div().min_w_0(), label))
    }

    pub fn control(
        title: &'static str,
        description: &str,
        control: impl IntoElement,
        cx: &App,
    ) -> Div {
        Self::entry(title, description, cx).child(control)
    }

    /// A long choice or a set of buttons gets the entire width below its labels.
    pub fn stacked(
        title: &'static str,
        description: &str,
        content: impl IntoElement,
        cx: &App,
    ) -> Div {
        column()
            .w_full()
            .py(ui_length(SPACE_S3))
            .gap(ui_length(SPACE_S2))
            .child(Self::labels(title, description, cx))
            .child(content)
    }

    // A variable number of buttons needs a bounded row before flex wrapping can work.
    pub fn actions(title: &'static str, description: &str, buttons: Div, cx: &App) -> Div {
        let buttons = buttons
            .w_full()
            .min_w_0()
            .flex_wrap()
            .gap(ui_length(SPACE_S2));
        Self::stacked(title, description, buttons, cx)
    }

    pub fn label(title: impl Into<SharedString>, cx: &App) -> Div {
        TEXT_SETTINGS_BODY.label(div().text_color(palette(cx).text), title)
    }

    pub fn value(value: String, cx: &App) -> Div {
        TEXT_SETTINGS_BODY.label(div().text_color(palette(cx).text_muted), value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visible_rows_have_one_rule_per_boundary_and_no_trailing_rule() {
        for rows in [vec![], vec![1], vec![1, 2], vec![1, 2, 3, 4]] {
            for follows_trigger in [false, true] {
                let visible = rows.iter().copied().filter(|i| i % 2 == 1).collect();
                let mut items = separated(visible, Panel::INSET, follows_trigger);
                if rows.is_empty() {
                    assert!(items.next().is_none());
                    continue;
                }
                let (rule, row) = items.next().unwrap();
                assert_eq!(row, 1);
                assert_eq!(rule.is_some(), follows_trigger);
                if rows.len() > 2 {
                    let (rule, row) = items.next().unwrap();
                    assert_eq!(row, 3);
                    assert_eq!(rule.unwrap().inset, Panel::INSET);
                }
                assert!(items.next().is_none());
            }
        }
    }

    #[test]
    fn rule_coverage_preserves_the_same_half_unit_of_ink_at_fractional_scale() {
        for scale in [1., 1.25, 1.5, 2., 3., 5.] {
            let (extent, alpha) = SectionRule::coverage(scale);
            let pixels = f32::from(extent) * scale;
            assert!(pixels >= 1.);
            assert!((pixels - pixels.round()).abs() < 0.0001);
            let ink = 2. * f32::from(extent) * alpha;
            assert!((ink - 0.6 * 0.5 * f32::from(STROKE_DIVIDER)).abs() < 0.0001);
        }
    }

    #[test]
    fn supporting_text_reserves_room_for_both_lines_and_vertical_padding() {
        let (single, padding) = SettingRow::dimensions("");
        assert!(single >= TEXT_SETTINGS_BODY.line_height + padding * 2.);
        assert!(single >= BUTTON_MEDIUM);
        assert_eq!(padding, (single - TEXT_SETTINGS_BODY.line_height) * 0.5);
        let (supporting, padding) = SettingRow::dimensions("A text label");
        let labels =
            TEXT_SETTINGS_BODY.line_height + SPACE_S1 + TEXT_SETTINGS_SUPPORTING.line_height;
        assert!(supporting >= labels + padding * 2.);
        assert!(supporting > single);
    }

    #[test]
    fn the_symbol_slot_and_the_label_share_the_same_width_budget() {
        let group = Section::on(Hsla::default());
        assert_eq!(group.divider_inset, Panel::INSET);
        let group = group.with_symbols();
        let slot = f32::from(METRIC_SETTINGS_LEADING + SPACE_S4);
        assert_eq!(group.divider_inset, Panel::INSET + px(slot));
        for width in [slot - 1., slot, slot + 10., 276.25] {
            let icon = Some(IconName::Globe);
            assert_eq!(
                SettingRow::content_width(width, icon),
                (width - slot).max(0.)
            );
            assert_eq!(SettingRow::content_width(width, None), width);
        }
        assert!(METRIC_SETTINGS_ROW_SUPPORTING >= METRIC_SETTINGS_LEADING + SPACE_S3 * 2.);
    }

    #[test]
    fn action_focus_stays_inside_both_panel_sizes() {
        for compact in [true, false] {
            let panel = Panel::new(compact);
            let outset = panel.action_outset();
            let gutter = px(panel.inset()) - outset;
            assert!(outset > STROKE_CONTROL);
            assert!(gutter * SHORT_LANDSCAPE_DENSITY > STROKE_FOCUS + STROKE_FOCUS_OFFSET);
        }
    }
}
