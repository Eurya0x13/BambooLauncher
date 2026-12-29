//! Settings navigation targets and focus tracking.
use crate::design_system::{
    IconName,
    tokens::{SPACE_S2, ui_length},
};
use crate::desktop::app_shell::AppShell;
use bamboo_ui_widgets::settings::{Panel, Section, SettingRow};
pub(in crate::desktop) use bamboo_ui_widgets::settings::{heading, stack};
use gpui_kit::{
    AnyElement, App, Div, InteractiveElement as _, IntoElement, ParentElement as _, RenderOnce,
    ScrollHandle, Styled as _, Window, div, prelude::FluentBuilder as _, px,
};
use std::cell::Cell;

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
        TrackedRow {
            title,
            content: control.into_any_element(),
            scroll: self.settings_scroll.clone(),
            requested: self.settings_nav.field == Some(title),
            icon: None,
        }
    }
}

#[derive(IntoElement)]
pub(super) struct TrackedRow {
    title: &'static str,
    content: AnyElement,
    scroll: ScrollHandle,
    requested: bool,
    icon: Option<IconName>,
}

impl TrackedRow {
    /// A muted glyph before the title makes a long list quicker to scan.
    pub(super) fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }
}

impl RenderOnce for TrackedRow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let scope = window.use_keyed_state(self.title, cx, |_, cx| {
            (cx.focus_handle().tab_stop(false), Cell::new(false))
        });
        let (focus, was_focused) = scope.read(cx);
        let focused = focus.contains_focused(window, cx);
        let entering = !was_focused.replace(focused) && focused && window.last_input_was_keyboard();

        div()
            .w_full()
            .flex_none()
            .child(SettingRow::with_icon(self.icon, self.content, cx))
            .track_focus(focus)
            .when(self.requested || entering, |el| {
                el.on_children_prepainted(move |children, window, _| {
                    let Some(field) = children.first() else {
                        return;
                    };
                    let viewport = self.scroll.bounds();
                    let padding = ui_length(SPACE_S2).to_pixels(window.rem_size());
                    let top = viewport.top() + padding - field.top();
                    let bottom = viewport.bottom() - padding - field.bottom();
                    let dy = if top > px(0.) {
                        top
                    } else {
                        bottom.min(px(0.))
                    };
                    if dy.abs() > px(0.5) {
                        let mut offset = self.scroll.offset();
                        offset.y += dy;
                        self.scroll.set_offset(offset);
                        window.request_animation_frame();
                    }
                })
            })
    }
}
