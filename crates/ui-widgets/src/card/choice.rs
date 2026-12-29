//! Selectable cards. The caller keeps the data and handles activation.
use super::*;
use crate::design_system::{ButtonState, choice_mark, loading_spinner};

#[derive(Clone, Copy)]
pub struct Selection {
    pub active: bool,
    pub amount: f32,
}

impl Selection {
    // GPUI's blend retains the base alpha until the final sample.
    fn fill(self, base: Hsla, selected: Hsla) -> Hsla {
        let t = self.amount;
        base.blend(selected.alpha(t))
            .alpha(base.a + (selected.a - base.a) * t)
    }

    /// Artwork and caption occupy stable slots even as the preview scales.
    pub fn preview(
        self,
        id: impl Into<ElementId>,
        label: &'static str,
        compact: bool,
        short: bool,
        cx: &App,
        draw: impl FnOnce(Div, f32) -> Div + 'static,
    ) -> Button {
        let c = palette(cx);
        let amount = self.amount;
        Button::animated(id, label, 220, move |f| {
            let ink = c.text_muted.blend(c.on_selected.opacity(amount));
            let fill = self.fill(c.surface_hover.opacity(f.hover), c.surface_selected);

            column()
                .relative()
                .top(gpui_kit::px(f.depth))
                .w_full()
                .items_center()
                .gap(ui_length(if compact { SPACE_S0 } else { SPACE_S1 }))
                .py(ui_length(if compact {
                    SPACE_MICRO
                } else if short {
                    SPACE_S1
                } else {
                    SPACE_S2
                }))
                .bg(fill)
                .g2(Curve::Control)
                .child(draw(
                    div().relative().w_full().h(ui_length(if compact {
                        METRIC_LIST_DENSE
                    } else if short {
                        METRIC_WIZARD_PROGRESS_SHORT
                    } else {
                        METRIC_WIZARD_PROGRESS
                    })),
                    1. + 0.04 * f.hover + 0.1 * amount * (1. - amount),
                ))
                .child(TEXT_CAPTION.label(div().truncate().text_color(ink), label))
        })
        .full_width()
        .focus_curve(Curve::Control)
        .selected_in_content(self.active)
    }
}

/// Optional status, progress and check mark are independent of the leading artwork.
pub struct OptionTile {
    pub selection: Selection,
    pub compact: bool,
    pub height: f32,
    /// Only the contents move. The outer surface, focus ring and hit box stay fixed.
    pub content_offset: Pixels,
    pub available: bool,
    pub loading: bool,
    pub on_panel: bool,
}

impl OptionTile {
    pub fn button(
        self,
        id: impl Into<ElementId>,
        label: &'static str,
        state: String,
        mark: AnyElement,
        cx: &App,
    ) -> Button {
        let selection = self.selection;
        let amount = selection.amount;
        let Self {
            compact,
            height,
            content_offset,
            available,
            loading,
            on_panel,
            ..
        } = self;
        let show_status = !loading && (!available || on_panel);
        let status = || {
            TEXT_CAPTION.label(
                div()
                    .min_w_0()
                    .truncate()
                    .text_color(palette(cx).text_muted),
                state.clone(),
            )
        };
        let body = row()
            .w_full()
            .h(units(height))
            .when(content_offset != Pixels::ZERO, |row| {
                row.relative().top(ui_length(content_offset))
            })
            .gap(ui_length(if compact { SPACE_S2 } else { SPACE_S4 }))
            .px(ui_length(if compact { SPACE_COMPACT } else { SPACE_S4 }))
            .child(
                div()
                    .flex_shrink_0()
                    .when(!available, |el| el.opacity(0.45))
                    .child(mark),
            )
            .child(
                column()
                    .gap_0()
                    .flex_1()
                    .child(
                        (if compact { TEXT_BODY } else { TEXT_H3 })
                            .label(div().truncate(), label)
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .children((show_status && compact).then(status)),
            )
            .children((show_status && !compact).then(status))
            .children(loading.then(|| loading_spinner(ICON_SMALL, cx)))
            .children((amount > 0. && available).then(|| {
                div()
                    .opacity(amount)
                    .relative()
                    .left(units(4. * (1. - amount)))
                    .child(choice_mark(true, cx))
            }));
        // The shared button owns hover, press, focus and selection. Async loaders keep
        // their icon and inline progress visible even while the action is disabled.
        Button::with_content(id, format!("{label} · {state}"), body)
            .full_width()
            .padding(SPACE_S0, SPACE_S0)
            .focus_inside(Curve::Control)
            .selected(selection.active)
            .state(ButtonState::disabled_if(!available))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_blends_translucent_surfaces_without_an_alpha_jump() {
        let base = Hsla::default().alpha(0.25);
        let selected = Hsla::default().alpha(0.75);

        for (amount, expected) in [(0., 0.25), (0.5, 0.5), (1., 0.75)] {
            let selection = Selection {
                active: true,
                amount,
            };
            assert_eq!(selection.fill(base, selected).a, expected);
        }
    }
}
