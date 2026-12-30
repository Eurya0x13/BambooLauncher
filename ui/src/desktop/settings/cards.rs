//! Settings navigation targets and bindings to the shared group layout.
use crate::desktop::app_shell::AppShell;
use bamboo_ui_widgets::settings::{Panel, Section};
pub(in crate::desktop) use bamboo_ui_widgets::settings::{TrackedRow, heading, stack};
use gpui_kit::{App, Div, IntoElement};

/// Targets identify a live group, even when a platform omits another group.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::desktop) enum Group {
    Language,
    Instances,
    Launch,
    Memory,
    Runtime,
    Graphics,
    Jvm,
    #[cfg(not(target_os = "android"))]
    Commands,
    Storage,
    Controls,
    Java,
    Theme,
    Wallpaper,
    Display,
    Updates,
    #[cfg(any(windows, target_os = "linux"))]
    Associations,
}

pub(super) type Groups = Vec<(Group, Div)>;

impl AppShell {
    pub(super) fn settings_layout(&self) -> Panel {
        Panel::new(self.appearance.compact)
    }

    pub(super) fn settings_section(&self, cx: &App) -> Section {
        self.settings_layout().section(cx)
    }

    pub(super) fn settings_group(&self, title: &'static str, cx: &App) -> Section {
        self.settings_layout().group(title, cx)
    }

    pub(in crate::desktop) fn settings_panel(&self, cx: &App) -> Div {
        self.settings_layout().body(cx)
    }

    /// Keep a named setting in view on search and keyboard entry. This uses
    /// measured bounds so wrapping a translated label doesn't change the target.
    pub(super) fn setting_row(&self, title: &'static str, control: impl IntoElement) -> TrackedRow {
        TrackedRow::new(title, &self.settings_scroll, control)
            .reveal(self.settings_nav.field == Some(title))
    }
}
