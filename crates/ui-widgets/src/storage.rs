// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
//! StorageSectorSection from ChartPage.kt adapted to measured rows and exact byte counts.
use std::{cell::Cell, rc::Rc};

use crate::design_system::{
    Button, ButtonVariant, Continuous as _, ControlSize, Curve,
    chart::{ChartPoint, SectorChart, chart_color},
    content::text::{InlineText, blur_text_in_place},
    palette, selection_amount,
    tokens::*,
};
use crate::{column, row, staging::line_width};
use gpui_kit::{
    App, Div, InteractiveElement as _, IntoElement, ParentElement as _, Pixels, RenderOnce,
    SharedString, Styled as _, Window, div,
};

type Part = (&'static str, u64);

#[derive(IntoElement)]
pub struct StorageChart {
    id: &'static str,
    title: &'static str,
    detail: SharedString,
    parts: Vec<Part>,
    format: fn(u64) -> String,
}

impl StorageChart {
    /// Each part must be disjoint. Disk capacity and reclaimable subsets belong outside this sum.
    pub fn new(
        id: &'static str,
        title: &'static str,
        detail: impl Into<SharedString>,
        parts: Vec<Part>,
        format: fn(u64) -> String,
    ) -> Self {
        Self {
            id,
            title,
            detail: detail.into(),
            parts,
            format,
        }
    }

    fn total(&self) -> u64 {
        self.parts
            .iter()
            .fold(0_u64, |sum, part| sum.saturating_add(part.1))
    }

    fn center(&self, selected: Option<usize>, width: Pixels, window: &Window, cx: &App) -> Div {
        let total = self.total();
        let selected = selected.and_then(|i| self.parts.get(i));
        let (label, bytes, detail) = match selected {
            Some(&(label, bytes)) if total > 0 => (label, bytes, share(bytes, total).into()),
            _ => (self.title, total, self.detail.clone()),
        };
        let colors = palette(cx);
        let compact = compact_window(window);
        let value = (self.format)(bytes);
        let style = if compact {
            TEXT_SETTINGS_TITLE
        } else {
            TEXT_H2
        };
        let scale = f32::from(window.rem_size()) / 16.;
        let limit = f32::from(width) * scale;
        let fit = |text: &str, size: Pixels| {
            let mut font = window.text_style();
            font.font_weight = gpui_kit::FontWeight::SEMIBOLD;
            (limit / line_width(text, size * scale, &font, window).max(1.)).min(1.)
        };
        let caption = |id: &'static str, text: &str| {
            let scale = fit(text, TEXT_CAPTION.size).max(0.85);
            let mut shortened = text;
            let mut label = text.to_owned();
            while fit(&label, TEXT_CAPTION.size) < scale && !shortened.is_empty() {
                let Some((end, _)) = shortened.char_indices().next_back() else {
                    break;
                };
                shortened = &shortened[..end];
                label = format!("{shortened}…");
            }
            TEXT_CAPTION.apply_scaled(
                div()
                    .text_color(colors.text_muted)
                    .child(blur_text_in_place(id, label)),
                scale,
            )
        };
        column()
            .items_center()
            .gap(ui_length(SPACE_MICRO))
            .child(caption("usage-label", label))
            .child(
                style.apply_scaled(
                    div()
                        .text_color(colors.text)
                        .child(InlineText::new("usage-amount").quantity(
                            "size",
                            value.clone(),
                            bytes,
                        )),
                    fit(&value, style.size),
                ),
            )
            .children((!detail.is_empty()).then(|| {
                if selected.is_none() {
                    return caption("usage-detail", &detail);
                }
                let scale = fit(&detail, TEXT_CAPTION.size).max(0.85);
                let percent = InlineText::new("usage-detail").quantity(
                    "share",
                    detail,
                    share_order(bytes, total),
                );
                TEXT_CAPTION.apply_scaled(div().text_color(colors.text_muted).child(percent), scale)
            }))
    }
}

// Compare shares across scans even when the disk total has changed.
fn share_order(value: u64, total: u64) -> u64 {
    (u128::from(value.min(total)) * 10_000 / u128::from(total.max(1))) as u64
}

fn share(value: u64, total: u64) -> String {
    let percent = (100. * value as f64 / total.max(1) as f64).round();
    if value != 0 && percent < 1. {
        "<1%".into()
    } else if value < total && percent >= 100. {
        ">99%".into()
    } else {
        format!("{percent:.0}%")
    }
}

impl RenderOnce for StorageChart {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = palette(cx);
        let total = self.total();
        if total == 0 {
            return row()
                .id(self.id)
                .w_full()
                .flex_wrap()
                .justify_between()
                .child(TEXT_ACTION.label(div(), self.title))
                .child(TEXT_LABEL.label(div(), (self.format)(0)))
                .child(TEXT_CAPTION.label(div().text_color(colors.text_muted), self.detail));
        }
        let id = self.id;
        let state = window.with_element_namespace(id, |window| {
            window.use_keyed_state("storage-selected", cx, |_, _| {
                Rc::new(Cell::new(None::<usize>))
            })
        });
        let selected = state.read(cx).clone();
        let side = if compact_window(window) {
            METRIC_CHART_STORAGE_SMALL
        } else {
            METRIC_CHART_STORAGE
        };
        let view = window.current_view();
        let mut points = Vec::with_capacity(self.parts.len());
        let mut legend = column()
            .gap_0()
            .flex_grow(1.)
            .flex_basis(ui_length(METRIC_CHART_LEGEND_MIN));
        let mut items = Vec::with_capacity(self.parts.len());
        let cell = || {
            div()
                .min_w_0()
                .flex_grow(1.)
                .flex_basis(ui_length(METRIC_CHART_LEGEND_MIN))
        };
        for (i, &(label, bytes)) in self.parts.iter().enumerate() {
            let color = if i == 6 {
                colors.memory_used
            } else {
                chart_color(i, cx)
            };
            points.push(ChartPoint::new(label, bytes as f64).color(color));
            let value = (self.format)(bytes);
            let dim = selected.get().is_some_and(|active| i != active);
            let fade = window.with_element_namespace(self.id, |window| {
                selection_amount(("legend-fade", i).into(), dim, window, cx)
            });
            let content = row()
                .w_full()
                .gap(ui_length(SPACE_S2))
                .opacity(1. - 0.62 * fade)
                .child(
                    div()
                        .flex_none()
                        .size(ui_length(METRIC_CHART_LEGEND_DOT))
                        .bg(color)
                        .g2(Curve::Pill),
                )
                .child(TEXT_DETAIL.label(div().flex_1().min_w_0().text_color(colors.text), label))
                .child(TEXT_SETTINGS_FOOTNOTE.apply(
                    div().flex_none().text_color(colors.text_muted).child(
                        InlineText::new(("legend-size", i)).quantity("size", value.clone(), bytes),
                    ),
                ));
            if bytes == 0 {
                items.push(
                    cell().child(
                        content
                            .px(ui_length(SPACE_S2))
                            .min_h(ui_length(BUTTON_SMALL)),
                    ),
                );
                continue;
            }
            let selection = selected.clone();
            let button = Button::with_content(("category", i), format!("{label} {value}"), content)
                .size(ControlSize::Small)
                .variant(ButtonVariant::Ghost)
                .padding(SPACE_S2, SPACE_S1)
                .full_width()
                .selected_in_content(selected.get() == Some(i))
                .on_click(move |_, _, cx| {
                    selection.set((selection.get() != Some(i)).then_some(i));
                    cx.notify(view);
                });
            items.push(cell().child(button));
        }
        // Each pair wraps as a unit. An unpaired last item keeps its numeric column.
        let mut cells = items.into_iter();
        while let Some(first) = cells.next() {
            let second = cells.next().unwrap_or_else(cell);
            legend = legend.child(
                row()
                    .flex_wrap()
                    .gap_y_0()
                    .gap_x(ui_length(SPACE_S4))
                    .child(first)
                    .child(second),
            );
        }
        let format = self.format;
        let chart = SectorChart::new(id, points)
            .size(side)
            .selection(selected)
            .value_formatter(move |n| format(n as u64));
        let width = chart.center_width();
        let chart = chart.center(move |index, window, cx| {
            self.center(index, width, window, cx).into_any_element()
        });
        row()
            .id(id)
            .w_full()
            .flex_wrap()
            .justify_center()
            .gap(ui_length(SPACE_S3))
            .child(chart)
            .child(legend)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn totals_and_small_portions_never_turn_into_a_zero_or_a_full_disk() {
        let chart = StorageChart::new("sample", "used", "", vec![("A", 1), ("B", 999)], |n| {
            n.to_string()
        });
        assert_eq!(chart.total(), 1000);
        assert_eq!(share(1, chart.total()), "<1%");
        assert_eq!(share(999, chart.total()), ">99%");
        assert_eq!(share(0, 0), "0%");
        assert_eq!(share(1, 4), "25%");
        assert_eq!(share(5, 5), "100%");
    }

    #[test]
    fn storage_share_order_uses_the_ratio_without_overflow() {
        assert_eq!(share_order(0, 0), 0);
        assert!(share_order(99, 100) > share_order(100, 200));
        assert_eq!(share_order(u64::MAX, u64::MAX), 10_000);
    }
}
