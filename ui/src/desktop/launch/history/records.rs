//! Desktop history filters operate on the loaded archive. Never change the scope of deletion.
use super::*;
use crate::design_system::PickerBar;

impl HistoryPage {
    pub(super) fn matches(&self, entry: &Entry) -> bool {
        !self.failures_only
            || entry.crash.is_some()
            || matches!(entry.report.outcome, Outcome::Failed)
    }
}

impl AppShell {
    pub(super) fn record_filters(&self, id: ItemId, locked: bool, cx: &Context<Self>) -> Div {
        let filtered = self.detail.logs.failures_only;
        let filters = PickerBar::segmented(
            "history-filter",
            tr!("启动记录"),
            &[(None, tr!("全部")), (None, tr!("失败"))],
            usize::from(filtered),
            cx.listener(move |view, index: &usize, _, cx| {
                let history = &mut view.detail.logs;
                history.failures_only = *index == 1;
                history.preview = None;
                history.pending_output = None;
                history.selected = None;
                reset_scroll(&history.records_scroll);
                reset_scroll(&view.detail.scroll);
                view.analyze_record(cx);
                cx.notify();
            }),
            cx,
        );
        row()
            .justify_between()
            .flex_wrap()
            .gap(SPACE_S2)
            .child(filters)
            .children((!filtered).then(|| {
                Button::new("clear-history", tr!("清空历史"))
                    .variant(ButtonVariant::DangerOutline)
                    .state(ButtonState::disabled_if(locked))
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.confirm_log_removal(id, None, window, cx)
                    }))
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(outcome: Outcome, crash: bool) -> Entry {
        Entry {
            report: Report {
                id: Uuid::new_v4(),
                started: 0,
                outcome,
                java: String::new(),
                integrity: false,
                checks: Vec::new(),
                warnings: Vec::new(),
                graphics: Vec::new(),
                graphics_runtime: Vec::new(),
                error: None,
            },
            output: None,
            game: None,
            crash: crash.then(|| PathBuf::from(CRASH)),
        }
    }

    #[test]
    fn failed_launch_filter_keeps_crashes_and_allows_direct_navigation() {
        let entries = [
            entry(Outcome::Exited, false),
            entry(Outcome::Cancelled, false),
            entry(Outcome::Exited, true),
            entry(Outcome::Failed, false),
        ];
        let mut history = HistoryPage {
            failures_only: true,
            ..HistoryPage::default()
        };

        assert!(history.current(&entries[..2]).is_none());
        assert_eq!(
            history.current(&entries).unwrap().report.id,
            entries[2].report.id
        );
        history.pick(entries[3].report.id);
        assert!(history.failures_only);
        assert_eq!(
            history.current(&entries).unwrap().report.id,
            entries[3].report.id
        );
        history.select_output(entries[0].report.id);
        assert!(!history.failures_only);
        assert_eq!(
            history.current(&entries).unwrap().report.id,
            entries[0].report.id
        );
    }
}
