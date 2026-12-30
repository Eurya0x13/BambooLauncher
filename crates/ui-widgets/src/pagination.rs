//! All callbacks receive zero-based page indices. The owner maps these to offsets or paths.
mod motion;
mod page_control;

pub use page_control::PageControl;

use crate::design_system::{
    Button, ButtonState, ButtonVariant, IconName, content::text::InlineText, palette, tokens::*,
};
use crate::row;
use gpui_kit::{
    Context, Div, ElementId, IntoElement, ParentElement as _, Styled as _, Window,
    base::{LayoutDirection, LogicalStyledExt as _},
    div,
};

#[derive(Clone, Copy)]
pub struct Pagination {
    current: usize,
    pages: usize,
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

    fn neighbor(self, next: bool) -> Option<usize> {
        if next {
            let index = self.current + 1;
            (index < self.pages).then_some(index)
        } else {
            self.current.checked_sub(1)
        }
    }

    fn numbers(self) -> [usize; 2] {
        [(self.current + 1).min(self.pages), self.pages]
    }

    pub fn simple<V: 'static>(
        self,
        id: &str,
        show_labels: bool,
        cx: &Context<V>,
        turn: impl Fn(&mut V, usize, &mut Window, &mut Context<V>) + Clone + 'static,
    ) -> Div {
        self.controls(id, show_labels, cx, |button, next| {
            let Some(index) = self.neighbor(next) else {
                return button.state(ButtonState::Disabled);
            };
            let turn = turn.clone();
            button.on_click(cx.listener(move |view, _, window, cx| {
                turn(view, index, window, cx);
            }))
        })
    }

    /// Keep both the committed caption and its rendering state mounted while loading.
    pub fn pending(self, id: &str, show_labels: bool, cx: &gpui_kit::App) -> Div {
        self.controls(id, show_labels, cx, |button, _| {
            button.state(ButtonState::Disabled)
        })
    }

    fn controls(
        self,
        id: &str,
        show_labels: bool,
        cx: &gpui_kit::App,
        bind: impl Fn(Button, bool) -> Button,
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
            bind(button.tile(), next)
        };

        let [number, total] = self.numbers();
        let progress = InlineText::new(format!("{id}-caption"))
            .number("current", number.to_string(), number as u64)
            .fixed(" / ")
            .number("total", total.to_string(), total as u64);
        let caption = TEXT_BODY
            .apply(TEXT_BODY.label_group(div().min_w_0(), " / "))
            .text_color(palette(cx).text_muted)
            .child(progress);
        row()
            .flex_row_dir(cx)
            .justify_flex_end()
            .child(button(false))
            .child(caption)
            .child(button(true))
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
    fn captions_use_committed_one_based_numbers_even_when_the_total_shrinks() {
        let previous = Pagination::new(8, 10);
        assert_eq!(previous.numbers(), [9, 10]);
        assert_eq!(Pagination::new(9, 10).numbers(), [10, 10]);
        assert_eq!(Pagination::new(9, 3).numbers(), [3, 3]);
        assert_eq!(Pagination::new(0, 0).numbers(), [0, 0]);
    }

    #[test]
    fn neighbors_clamp_after_filtering() {
        for (current, total, prev, next) in [
            (0, 0, None, None),
            (0, 1, None, None),
            (0, 2, None, Some(1)),
            (3, 6, Some(2), Some(4)),
            (5, 6, Some(4), None),
            (9, 4, Some(2), None),
        ] {
            let pager = Pagination::new(current, total);
            assert_eq!(pager.neighbor(false), prev);
            assert_eq!(pager.neighbor(true), next);
        }
    }
}
