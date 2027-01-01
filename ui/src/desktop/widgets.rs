pub(super) use bamboo_ui_badges::*;
pub(super) use bamboo_ui_widgets::*;

use gpui_kit::{App, Div, ScrollHandle, Window};
use std::cell::Cell;

use super::{app_shell::AppShell, catalog::ResourceKind};
use crate::design_system::IconName;

/// Reveal a toolbar child on focus or reflow, then leave manual panning alone.
pub(super) fn toolbar_scroll(
    id: &'static str,
    focused: Option<usize>,
    window: &mut Window,
    cx: &mut App,
) -> ScrollHandle {
    let state = window.use_keyed_state(id, cx, |_, _| (ScrollHandle::new(), Cell::new(None)));
    let (scroll, previous) = state.read(cx);
    let target = focused.map(|index| (index, window.viewport_size(), window.rem_size()));
    if previous.replace(target) != target
        && let Some(index) = focused
    {
        scroll.scroll_to_item(index);
    }

    scroll.clone()
}

impl AppShell {
    pub(super) fn workspace_panel(&self, cx: &App) -> Div {
        panel_on(self.appearance.workspace_surface(cx), cx)
    }
}

pub(super) fn kind_icon(kind: ResourceKind) -> IconName {
    match kind {
        ResourceKind::Pack => IconName::Package,
        ResourceKind::Mod => IconName::Puzzle,
        ResourceKind::Texture => IconName::Image,
        ResourceKind::Shader => IconName::Sun,
        ResourceKind::Data => IconName::Database,
        ResourceKind::World => IconName::Globe,
    }
}

pub(super) use bamboo_ui_create::InstanceForm;
