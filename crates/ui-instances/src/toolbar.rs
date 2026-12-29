//! The host wires menus and actions. The library places them using measured label widths.
use bamboo_design::design_system::{
    Button, ButtonState, ButtonVariant, IconName, checkbox, tokens::*,
};
use bamboo_ui_widgets::{Dispatch, column, row};
use gpui_kit::{App, Div, FocusHandle, ParentElement as _, Styled as _, Window, div};

#[derive(Clone, Copy)]
pub enum Action {
    Search(bool),
    Done,
    Deduplicate,
    Export,
}

/// The host builds only the fields and menus used by the current interaction.
pub enum CompactToolbar {
    Browse { filters: Div, create: Div },
    Search { field: Div, create: Option<Div> },
    Selection(Div),
}

impl CompactToolbar {
    pub fn render(
        self,
        stacked: bool,
        title: Div,
        scopes: impl FnOnce() -> Div,
        actions: Dispatch<Action>,
    ) -> Div {
        let line = || {
            row()
                .flex_none()
                .w_full()
                .h(ui_length(BUTTON_MEDIUM))
                .gap(ui_length(SPACE_S2))
        };
        let header = line().h(ui_length(BUTTON_LARGE)).child(title);
        let (top, primary) = if stacked {
            (Some(header.child(scopes())), line())
        } else if matches!(&self, Self::Search { .. }) {
            (None, header)
        } else {
            (None, header.child(scopes()))
        };
        let primary = match self {
            Self::Selection(selection) => primary.child(selection.flex_none().ml_auto()),
            Self::Search { field, create } => {
                let close =
                    Button::icon_only("close-instance-search", tr!("返回"), IconName::ArrowLeft)
                        .variant(ButtonVariant::Tonal)
                        .on_click(actions.click(Action::Search(false)));

                primary
                    .child(close)
                    .child(div().flex_1().min_w_0().child(field))
                    .children(create)
            }
            Self::Browse { filters, create } => {
                let open =
                    Button::icon_only("open-instance-search", tr!("搜索实例"), IconName::Search)
                        .variant(ButtonVariant::Tonal)
                        .on_click(actions.click(Action::Search(true)));

                primary
                    .children(stacked.then(|| div().flex_1()))
                    .child(open)
                    .child(filters)
                    .child(create)
            }
        };

        column()
            .flex_none()
            .w_full()
            .gap(ui_length(SPACE_S2))
            .children(top)
            .child(primary)
    }
}

/// Selection counts cover the installed results of the current query.
/// Deduplication additionally requires independent game directories.
pub struct Selection {
    pub selecting: bool,
    pub selectable: usize,
    pub marked: usize,
    pub compact: bool,
    pub exporting: bool,
    pub deduplicating: bool,
    pub dedup_targets: Option<usize>,
}

impl Selection {
    fn all(&self) -> bool {
        self.selectable > 0 && self.marked == self.selectable
    }

    fn can_export(&self) -> bool {
        self.exporting || self.marked != 0
    }

    /// None means the action is unavailable on this host or outside selection mode.
    fn dedup_enabled(&self) -> Option<bool> {
        self.dedup_targets
            .filter(|_| self.selecting)
            .map(|targets| !self.deduplicating && targets >= 2)
    }

    pub fn render(
        self,
        export_focus: &FocusHandle,
        actions: Dispatch<Action>,
        select: impl Fn(&bool, &mut Window, &mut App) + 'static,
    ) -> Div {
        let select_all = self.selecting.then(|| {
            checkbox(
                "select-all-instances",
                tr!("全选当前结果中的已安装实例"),
                self.all(),
                self.marked > 0 && !self.all(),
                self.selectable == 0,
                select,
            )
        });
        let done = self.selecting.then(|| {
            Button::labeled_icon("finish-instance-selection", tr!("完成"), IconName::Check)
                .variant(ButtonVariant::AccentGhost)
                .on_click(actions.click(Action::Done))
        });
        let dedup = self.dedup_enabled().map(|enabled| {
            let label = if self.deduplicating {
                tr!("正在去重…")
            } else {
                tr!("去重模组文件")
            };
            Button::icon_only("dedup-instance-mods", label, IconName::Layers2)
                .variant(if self.compact {
                    ButtonVariant::Outline
                } else {
                    ButtonVariant::Ghost
                })
                .state(ButtonState::disabled_if(!enabled))
                .on_click(actions.click(Action::Deduplicate))
        });
        let label = if self.exporting {
            tr!("查看导出")
        } else {
            tr!("导出整合包")
        };
        let export = Button::icon_only("export-instances", label, IconName::Upload)
            .variant(ButtonVariant::Primary)
            .track_focus(export_focus)
            .state(ButtonState::disabled_if(!self.can_export()))
            .on_click(actions.click(Action::Export));

        row()
            .gap(ui_length(SPACE_S2))
            .children(done)
            .children(select_all)
            .children(dedup)
            .child(export)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_actions_follow_the_visible_results_and_host_capabilities() {
        for compact in [false, true] {
            let mut state = Selection {
                selecting: true,
                selectable: 0,
                marked: 0,
                compact,
                exporting: false,
                deduplicating: false,
                dedup_targets: None,
            };
            assert!(!state.all());
            assert!(!state.can_export());
            assert_eq!(state.dedup_enabled(), None);

            state.selectable = 2;
            state.marked = 1;
            state.dedup_targets = Some(1);
            assert!(!state.all());
            assert!(state.can_export());
            assert_eq!(state.dedup_enabled(), Some(false));

            state.marked = 2;
            state.dedup_targets = Some(2);
            assert!(state.all());
            assert_eq!(state.dedup_enabled(), Some(true));
            state.deduplicating = true;
            assert_eq!(state.dedup_enabled(), Some(false));

            state.selecting = false;
            state.exporting = true;
            state.marked = 0;
            assert!(state.can_export());
            assert_eq!(state.dedup_enabled(), None);
        }
    }
}
