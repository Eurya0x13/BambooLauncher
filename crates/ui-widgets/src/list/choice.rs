//! Selection surfaces for a short row of cards and a virtualized picker.
use crate::design_system::{
    Button, Continuous as _, Curve, IconName, PickerBar, palette, selection_amount, sized_icon,
    tokens::*,
};
use crate::staging::{line_width, stage_hover, units};
use crate::{column, row};
use gpui_kit::{
    App, ElementId, FontWeight, ParentElement as _, Pixels, SharedString, Styled as _, Window, div,
    prelude::FluentBuilder as _, px,
};

pub struct ChoiceCard {
    pub title: String,
    pub subtitle: String,
    pub detail: String,
    pub warning: Option<&'static str>,
    pub selected: bool,
}

impl ChoiceCard {
    pub fn button(
        self,
        id: impl Into<ElementId>,
        description: impl Into<SharedString>,
        height: f32,
        inset: f32,
        c: Palette,
    ) -> Button {
        let Self {
            title,
            subtitle,
            detail,
            warning,
            selected: on,
        } = self;
        Button::animated(id, description, 220, move |f| {
            let strength = if on { 0.5 } else { 1. };
            let fill = c.surface.blend(c.surface_hover.opacity(f.tint * strength));
            let ink = if on {
                c.on_selected
            } else {
                c.text
            };
            column()
                .relative()
                .top(units(f.depth))
                .w_full()
                .h(units(height))
                .gap_0()
                .justify_center()
                .px(units(inset))
                .bg(fill)
                .g2(Curve::Panel)
                .text_color(c.text_muted)
                .text_size(ui_length(TEXT_CAPTION.size))
                .line_height(ui_length(TEXT_CAPTION.line_height))
                .child(
                    row()
                        .gap(ui_length(SPACE_S1))
                        .h(ui_length(TEXT_H3.line_height))
                        .min_w_0()
                        .child(
                            div()
                                .truncate()
                                .min_w_0()
                                .text_color(ink)
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_size(ui_length(TEXT_CARD_TITLE.size))
                                .line_height(ui_length(TEXT_H3.line_height))
                                .child(title),
                        )
                        .children(warning.map(|tag| {
                            div()
                                .flex_shrink_0()
                                .px(ui_length(SPACE_S1))
                                .text_color(c.warning)
                                .bg(c.warning.opacity(0.12))
                                .g2(Curve::Chip)
                                .text_size(ui_length(TEXT_MICRO.size))
                                .line_height(ui_length(TEXT_CAPTION.line_height))
                                .child(tag)
                        }))
                        .children(on.then(|| div().flex_1()))
                        .children(on.then(|| {
                            div()
                                .size(ui_length(ICON_INLINE))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .bg(c.accent)
                                .g2(Curve::Thumb)
                                .text_color(c.on_accent)
                                .child(sized_icon(IconName::Check, ICON_COMPACT))
                        })),
                )
                .child(div().truncate().child(subtitle))
                .child(div().truncate().child(detail))
        })
        .full_width()
        .focus_inside(Curve::Panel)
        .selected_in_content(on)
    }
}

pub struct PickerOption {
    pub title: String,
    pub meta: String,
    pub selected: bool,
}

#[derive(Debug, PartialEq)]
enum Fit {
    Inline,
    Clipped,
    Stacked,
}

fn picker_fit(width: Pixels, required: Pixels, stack_below: Pixels) -> Fit {
    if width <= px(0.) || width >= required {
        Fit::Inline
    } else if width < stack_below {
        Fit::Stacked
    } else {
        Fit::Clipped
    }
}

impl PickerOption {
    /// The outer list owns the hit region and attaches the returned overflow hint to it.
    pub fn button(
        self,
        id: impl Into<ElementId>,
        width: Pixels,
        face: Pixels,
        offset: f32,
        window: &mut Window,
        cx: &mut App,
    ) -> (Button, Option<String>) {
        let Self {
            title,
            meta,
            selected,
        } = self;
        let c = palette(cx);
        let title_size = f32::from(TEXT_ACTION.size);
        let rem = window.rem_size();
        let scale = |v| units(v).to_pixels(rem);
        let label = format!("{title} - {meta}");
        let mut style = window.text_style();
        if selected {
            style.font_weight = FontWeight::SEMIBOLD;
        }
        // Padding, two gaps and the permanent check slot stay fixed during changes.
        let content = line_width(&title, scale(title_size), &style, window)
            + line_width(&meta, scale(f32::from(TEXT_CAPTION.size)), &style, window);
        let reserve = logical::SPACE_S3
            + logical::SPACE_COMPACT
            + 2. * logical::SPACE_TIGHT
            + logical::ICON_COMPACT;
        let fit = picker_fit(
            width,
            px(content) + scale(reserve),
            scale(BREAKPOINT_PICKER_STACK),
        );
        let stacked = fit == Fit::Stacked;

        let key: ElementId = id.into();
        let amount = selection_amount(key.clone(), selected, window, cx);
        let button = Button::animated(key, label.clone(), 160, move |f| {
            let hover = stage_hover(c, f.hover * (1. - amount));
            let fill = c
                .surface
                .blend(hover)
                .blend(c.surface_selected.opacity(amount));
            let ink = c.text.blend(c.accent_ink.opacity(amount));
            let check = div()
                .size(ui_length(ICON_COMPACT))
                .flex_shrink_0()
                .children((amount > 0.).then(|| {
                    div()
                        .overflow_hidden()
                        .w(ui_length(ICON_COMPACT * amount))
                        .h(ui_length(ICON_COMPACT))
                        .child(
                            div()
                                .size(ui_length(ICON_COMPACT))
                                .child(sized_icon(IconName::Check, ICON_COMPACT)),
                        )
                }));

            div()
                .w_full()
                .h(ui_length(face))
                .bg(fill)
                .g2(Curve::Control)
                .child(
                    row()
                        .relative()
                        .top(units(offset))
                        .opacity((1. - offset.abs() * 0.05).clamp(0.5, 1.))
                        .h_full()
                        .pl(ui_length(if stacked { SPACE_S1 } else { SPACE_S3 }))
                        .pr(ui_length(if stacked { SPACE_S1 } else { SPACE_COMPACT }))
                        .w_full()
                        .gap(ui_length(SPACE_TIGHT))
                        .text_color(ink)
                        .when(selected, |r| r.font_weight(FontWeight::SEMIBOLD))
                        .child(if stacked {
                            column()
                                .min_w_0()
                                .flex_1()
                                .gap_0()
                                .text_size(ui_length(TEXT_LABEL.size))
                                .line_height(ui_length(TEXT_CAPTION.line_height))
                                .child(div().truncate().child(title))
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(ui_length(TEXT_MICRO.size))
                                        .line_height(ui_length(TEXT_MICRO.line_height))
                                        .text_color(c.text_muted)
                                        .child(meta.clone()),
                                )
                        } else {
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(units(title_size))
                                .child(title)
                        })
                        .child(check)
                        .children((!stacked).then(|| {
                            div()
                                .flex_shrink_0()
                                .text_size(ui_length(TEXT_CAPTION.size))
                                .text_color(c.text_muted)
                                .child(meta)
                        })),
                )
        });
        let button = PickerBar::item(button).selected_in_content(selected);
        (button, (fit != Fit::Inline).then_some(label))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stack_only_when_measured_content_overflows_a_narrow_column() {
        let edge = px(BREAKPOINT_PICKER_STACK);
        let narrow = edge - px(1.);
        assert_eq!(picker_fit(px(0.), edge, edge), Fit::Inline);
        assert_eq!(picker_fit(narrow, narrow, edge), Fit::Inline);
        assert_eq!(picker_fit(narrow, edge, edge), Fit::Stacked);
        assert_eq!(picker_fit(edge, edge + px(1.), edge), Fit::Clipped);
    }
}
