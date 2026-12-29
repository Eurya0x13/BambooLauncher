//! All callbacks receive zero-based page indices. The owner maps these to offsets or paths.
mod motion;

use crate::design_system::{
    Button, ButtonMotion, ButtonState, ButtonVariant, Continuous as _, Curve, IconName, Indicator,
    animated_icon, palette, tokens::*,
};
use crate::row;
use crate::staging::{icon_ink, stage_hover};
use gpui_kit::{
    AnyElement, App, Context, Div, ElementId, FontWeight, IntoElement, ParentElement as _,
    RenderOnce, Styled as _, Window,
    base::{LayoutDirection, LogicalStyledExt as _},
    div,
    prelude::FluentBuilder as _,
};
use std::{ops::Range, rc::Rc};

#[derive(Clone, Copy)]
pub struct Pagination {
    current: usize,
    pages: usize,
}

#[derive(Clone, Copy)]
pub enum PageStyle {
    Plain,
    Filled,
}

impl PageStyle {
    fn curve(self) -> Curve {
        match self {
            Self::Plain => Curve::Control,
            Self::Filled => Curve::Chip,
        }
    }
}

fn arrow(next: bool, rtl: bool) -> IconName {
    if next != rtl {
        IconName::ChevronRight
    } else {
        IconName::ChevronLeft
    }
}

impl Pagination {
    pub fn new(current: usize, pages: usize) -> Self {
        Self {
            current: current.min(pages.saturating_sub(1)),
            pages,
        }
    }

    /// Animate the committed page only. Pass zero pages while waiting for results to keep
    /// the last page index without animating the loading placeholder.
    pub fn content(self, id: impl Into<ElementId>, body: Div) -> impl IntoElement {
        motion::Content::new(id.into(), self, body, SPACE_S4)
    }

    fn visible(self) -> Range<usize> {
        let start = self
            .current
            .saturating_sub(1)
            .min(self.pages.saturating_sub(3));
        start..start.saturating_add(3).min(self.pages)
    }

    fn neighbor(self, next: bool) -> Option<usize> {
        if next {
            let index = self.current + 1;
            (index < self.pages).then_some(index)
        } else {
            self.current.checked_sub(1)
        }
    }

    pub fn numbered<V: 'static>(
        self,
        [prev_id, page_id, next_id]: [&'static str; 3],
        style: PageStyle,
        cx: &Context<V>,
        turn: impl Fn(&mut V, usize, &mut Window, &mut Context<V>) + Copy + 'static,
    ) -> Vec<AnyElement> {
        let c = palette(cx);
        let filled = matches!(style, PageStyle::Filled);
        let curve = style.curve();
        let rtl = LayoutDirection::global(cx).is_rtl();
        let step = |next: bool| -> AnyElement {
            let (id, title) = if next {
                (next_id, tr!("下一页"))
            } else {
                (prev_id, tr!("上一页"))
            };
            let icon = arrow(next, rtl);
            let target = self.neighbor(next);
            let button = if filled {
                let face = move |f: ButtonMotion| {
                    row()
                        .justify_center()
                        .size(ui_length(METRIC_PAGE_STEP))
                        .bg(stage_hover(c, f.hover))
                        .g2(curve)
                        .text_color(if target.is_some() {
                            icon_ink(c, f.hover)
                        } else {
                            c.text.opacity(0.3)
                        })
                        .child(animated_icon(icon, ICON_SMALL, f))
                };
                Button::animated(id, title, MOTION_FAST.as_millis() as u64, face).focus_curve(curve)
            } else {
                Button::icon_only(id, title, icon).variant(ButtonVariant::Ghost)
            };

            button
                .state(ButtonState::disabled_if(target.is_none()))
                .on_click(cx.listener(move |view, _, window, cx| {
                    if let Some(index) = target {
                        turn(view, index, window, cx);
                    }
                }))
                .into_any_element()
        };
        let numbers = (self.pages > 0).then(|| {
            Numbers {
                id: page_id,
                pager: self,
                style,
                select: Rc::new(cx.listener(move |view, index: &usize, window, cx| {
                    turn(view, *index, window, cx)
                })),
            }
            .into_any_element()
        });

        std::iter::once(step(rtl))
            .chain(numbers)
            .chain([step(!rtl)])
            .collect()
    }

    pub fn simple<V: 'static>(
        self,
        id: &str,
        show_labels: bool,
        cx: &Context<V>,
        turn: impl Fn(&mut V, usize, &mut Window, &mut Context<V>) + Clone + 'static,
    ) -> Div {
        let rtl = LayoutDirection::global(cx).is_rtl();
        let button = |next: bool| {
            let key = format!("{id}-{next}");
            let title = if next {
                tr!("下一页")
            } else {
                tr!("上一页")
            };
            let button = if show_labels {
                Button::new(key, title).variant(ButtonVariant::Outline)
            } else {
                Button::icon_only(key, title, arrow(next, rtl)).variant(ButtonVariant::Ghost)
            };
            let target = self.neighbor(next);
            let turn = turn.clone();
            button
                .tile()
                .state(ButtonState::disabled_if(target.is_none()))
                .on_click(cx.listener(move |view, _, window, cx| {
                    if let Some(index) = target {
                        turn(view, index, window, cx);
                    }
                }))
        };

        let number = (self.current + 1).min(self.pages);
        let caption = TEXT_BODY
            .label(div(), format!("{number} / {}", self.pages))
            .text_color(palette(cx).text_muted);
        row()
            .flex_row_dir(cx)
            .justify_flex_end()
            .child(button(false))
            .child(motion::Content::new(
                format!("{id}-caption").into(),
                self,
                caption,
                SPACE_S1,
            ))
            .child(button(true))
    }
}

type SelectPage = dyn Fn(&usize, &mut Window, &mut App);

#[derive(IntoElement)]
struct Numbers {
    id: &'static str,
    pager: Pagination,
    style: PageStyle,
    select: Rc<SelectPage>,
}

impl RenderOnce for Numbers {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = palette(cx);
        let curve = self.style.curve();
        let filled = matches!(self.style, PageStyle::Filled);
        let marker =
            Indicator::new(self.id, self.pager.current, false, c.surface_selected).curve(curve);
        let labels = motion::Labels::frame(self.id, self.pager, window, cx);
        let numbers = self.pager.visible().enumerate().map(|(slot, index)| {
            let number = index + 1;
            let active = index == self.pager.current;
            let label = tr_format!("第 {number} 页", number = number);
            let id = (self.id, number);
            let select = Rc::clone(&self.select);
            let target = active.then(|| marker.clone().target());
            let amount = labels.amount(slot);
            Button::animated(id, label, MOTION_FAST.as_millis() as u64, move |f| {
                let face = row()
                    .relative()
                    .justify_center()
                    .bg(stage_hover(c, f.hover * (1. - amount)));
                let face = if filled {
                    face.min_w(ui_length(METRIC_PAGE_STEP))
                        .h(ui_length(METRIC_PAGE_STEP))
                        .px(ui_length(SPACE_TIGHT))
                } else {
                    face.size(ui_length(BUTTON_MEDIUM))
                };
                let digit = TEXT_LABEL
                    .label(div(), number.to_string())
                    .when(active && !filled, |el| el.font_weight(FontWeight::SEMIBOLD));

                face.g2(curve)
                    .text_color(c.text.blend(c.on_selected.opacity(amount)))
                    .children(target)
                    .child(labels.digit(digit))
            })
            .focus_curve(curve)
            .selected_in_content(active)
            .on_click(move |_, window, cx| select(&index, window, cx))
        });

        row()
            .relative()
            .flex_row_dir(cx)
            .gap(ui_length(SPACE_S1))
            .child(marker.clone())
            .children(numbers)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rtl_mirrors_both_arrows_without_reversing_page_numbers() {
        assert!(matches!(arrow(false, false), IconName::ChevronLeft));
        assert!(matches!(arrow(true, false), IconName::ChevronRight));
        assert!(matches!(arrow(false, true), IconName::ChevronRight));
        assert!(matches!(arrow(true, true), IconName::ChevronLeft));
    }

    #[test]
    fn page_window_follows_selection_and_clamps_after_filtering() {
        for (current, total, visible, prev, next) in [
            (0, 0, 0..0, None, None),
            (0, 1, 0..1, None, None),
            (0, 2, 0..2, None, Some(1)),
            (0, 6, 0..3, None, Some(1)),
            (3, 6, 2..5, Some(2), Some(4)),
            (5, 6, 3..6, Some(4), None),
            (9, 4, 1..4, Some(2), None),
        ] {
            let pager = Pagination::new(current, total);
            assert_eq!(pager.visible(), visible);
            assert_eq!(pager.neighbor(false), prev);
            assert_eq!(pager.neighbor(true), next);
        }
    }
}
