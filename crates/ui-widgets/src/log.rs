// Copyright 2026, mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
//! MochiLogView.kt (8cecc3d1) adapted to GPUI's variable-height list and window selection.
//! The caller owns log retention, redaction and which source is visible.

use crate::design_system::{
    Continuous as _, Curve, ElasticWheel, elastic_list, palette, tokens::*,
};
use gpui_kit::{
    App, Div, ElementId, FollowMode, InteractiveElement as _, IntoElement, ListAlignment,
    ListOffset, ListState, ParentElement as _, Role, SharedString, StatefulInteractiveElement as _,
    Styled as _,
    base::SelectableText,
    canvas,
    component::{Theme, scroll::Scrollbar},
    div, list,
};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::atomic::{AtomicUsize, Ordering},
};

// Keep byte offsets rather than allocating a string for every off-screen line.
struct Records {
    id: usize,
    text: String,
    starts: Vec<usize>,
}

impl Records {
    fn new(text: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let mut starts = vec![0];
        starts.extend(text.match_indices('\n').map(|(index, _)| index + 1));
        Self {
            // Selection handles belong to this snapshot, including when a live tail rolls over.
            id: NEXT.fetch_add(starts.len(), Ordering::Relaxed),
            text: text.to_owned(),
            starts,
        }
    }

    fn line(&self, index: usize) -> &str {
        let start = self.starts[index];
        let Some(next) = self.starts.get(index + 1) else {
            return &self.text[start..];
        };
        let text = &self.text[start..next - 1];
        text.strip_suffix('\r').unwrap_or(text)
    }
}

/// Keep one state per independent log. A live view holds the current snapshot while the user
/// reads older entries, even if the producer replaces the entire bounded tail.
pub struct LogState {
    list: ListState,
    wheel: ElasticWheel,
    live: bool,
    records: RefCell<Option<Rc<Records>>>,
}

impl Default for LogState {
    fn default() -> Self {
        Self::new()
    }
}

impl LogState {
    pub fn new() -> Self {
        Self {
            list: ListState::new(0, ListAlignment::Top, SPACE_S12),
            wheel: ElasticWheel::default(),
            live: false,
            records: RefCell::default(),
        }
    }

    pub fn live() -> Self {
        let mut state = Self::new();
        state.live = true;
        // List lays out backwards from the end anchor, including the bottom padding and
        // wrapped portion of a last item that is taller than the whole viewport.
        state.list.set_follow_mode(FollowMode::Tail);
        state
    }

    pub fn reset(&self) {
        self.wheel.reset();
        if self.live {
            self.list.set_follow_mode(FollowMode::Tail);
        } else {
            self.list.scroll_to(ListOffset::default());
        }
    }

    fn snapshot(&self, text: &str) -> (Rc<Records>, bool) {
        let mut current = self.records.borrow_mut();
        if let Some(records) = current.as_ref() {
            if records.text == text {
                return (records.clone(), false);
            }
            if self.live && !self.list.is_following_tail() {
                return (records.clone(), true);
            }
        }
        let records = Rc::new(Records::new(text));
        // Estimate unseen records with a single line. Visible records always replace that
        // estimate with their actual wrapped height, including after a width change.
        self.list
            .reset_with_uniform_height(records.starts.len(), TEXT_MONO.line_height);
        *current = Some(records.clone());
        (records, false)
    }

    /// Give the returned panel a bounded height or a share of the remaining column.
    pub fn view(&self, id: impl Into<ElementId>, text: &str, compact: bool, cx: &App) -> Div {
        let (records, waiting) = self.snapshot(text);
        let colors = palette(cx);
        let fill = if compact {
            colors.control_surface()
        } else {
            colors.inset_surface()
        };
        let font = Theme::global(cx).mono_font_family.clone();
        let rows = list(self.list.clone(), move |index, _, _| {
            let style = if compact { TEXT_MICRO } else { TEXT_MONO };
            let line = SharedString::from(records.line(index).to_owned());
            let selectable =
                SelectableText::new("log-text", line.clone()).document_order(index as u64);
            style
                .apply(
                    div()
                        .id(("log-line", records.id + index))
                        .role(Role::Label)
                        .aria_value(line)
                        .w_full()
                        .min_w_0()
                        .min_h(ui_length(style.line_height))
                        .font_family(font.clone())
                        .whitespace_normal()
                        .child(selectable),
                )
                .into_any_element()
        })
        .p(ui_length(SPACE_S3))
        .flex_1()
        .min_h_0();

        let viewport = div()
            .id(id)
            .role(Role::Log)
            .flex()
            .flex_col()
            .min_h_0()
            .flex_1()
            .relative()
            .child(elastic_list(&self.list, rows, self.wheel.clone()))
            .child(Scrollbar::vertical(&self.list).id("log-scrollbar"));
        let mut panel = div()
            .relative()
            .flex()
            .flex_col()
            .min_h_0()
            .min_w_0()
            .bg(fill)
            .rounded(RADIUS_PANEL)
            .g2(Curve::Panel)
            .overflow_hidden()
            .child(viewport);
        if waiting {
            let scroll = self.list.clone();
            // Follow mode resumes during list layout. Request exactly one new frame so
            // the latest snapshot appears even if the producer has already stopped.
            panel = panel.child(
                canvas(
                    |_, _, _| (),
                    move |_, _, window, _| {
                        if scroll.is_following_tail() {
                            window.request_animation_frame();
                        }
                    },
                )
                .absolute()
                .inset_0(),
            );
        }
        panel
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_records_preserve_indentation_blank_lines_and_utf8() {
        let records = Records::new("启动\r\n\n  at a.b()\n结束");
        let lines: Vec<_> = (0..records.starts.len()).map(|i| records.line(i)).collect();
        assert_eq!(lines, ["启动", "", "  at a.b()", "结束"]);
        assert_eq!(Records::new("line\n").line(1), "");
        assert_eq!(Records::new("").line(0), "");
    }

    #[test]
    fn log_preview_reuses_positions_and_resets_on_document_change() {
        let state = LogState::new();
        let (first, _) = state.snapshot("a\nb\nc");
        let top = ListOffset {
            item_ix: 1,
            ..ListOffset::default()
        };
        state.list.scroll_to(top);
        let (again, _) = state.snapshot("a\nb\nc");
        assert!(Rc::ptr_eq(&first, &again));
        assert_eq!(state.list.logical_scroll_top(), top);
        let (other, _) = state.snapshot("u\nv");
        assert_ne!(first.id, other.id);
        assert_eq!(state.list.logical_scroll_top(), ListOffset::default());
    }

    #[test]
    fn log_tail_holds_a_replaced_snapshot_until_following_resumes() {
        let state = LogState::live();
        let (old, _) = state.snapshot("a\nb\nc");
        state.list.scroll_to(ListOffset::default());
        let (paused, waiting) = state.snapshot("x\ny");
        assert!(waiting && Rc::ptr_eq(&old, &paused));
        assert_eq!(state.list.item_count(), 3);
        state.reset();
        let (current, waiting) = state.snapshot("x\ny");
        assert!(!waiting);
        assert_eq!(current.line(1), "y");
        assert_eq!(state.list.item_count(), 2);
        assert!(state.list.is_following_tail());
    }
}
