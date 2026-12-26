//! A section owns its padding. The viewport owns the outside gutter and scrolling.
use crate::design_system::tokens::*;
use std::cell::Cell;

use gpui_kit::{
    AnyElement, App, Div, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    RenderOnce, ScrollHandle, Styled as _, Window, div, prelude::FluentBuilder as _, px,
};

use crate::design_system::{Continuous as _, palette};
use crate::desktop::{
    app_shell::AppShell,
    staging::{STAGE_RADIUS, stage_curve, subtle_material, units},
    widgets::column,
};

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

pub(in crate::desktop) fn stack() -> Div {
    column().w_full().flex_none().gap(ui_length(SPACE_S4))
}

pub(super) const PANEL_INSET: f32 = if cfg!(target_os = "android") {
    logical::SPACE_S3
} else {
    logical::SPACE_S5
};

pub(in crate::desktop) fn panel(cx: &App) -> Div {
    // Only the scrolling viewport occludes the scene. Occluding a card would
    // prevent the wheel from reaching that viewport while over the card.
    let colors = palette(cx);

    column()
        .when_else(
            cfg!(target_os = "android"),
            |card| subtle_material(card, colors.surface, 1., colors),
            |card| {
                card.bg(colors.surface)
                    .g2(stage_curve())
                    .rounded(STAGE_RADIUS)
            },
        )
        .w_full()
        .flex_none()
        .px(units(PANEL_INSET))
        .py(ui_length(if cfg!(target_os = "android") {
            SPACE_S2
        } else {
            SPACE_S4
        }))
}

pub(in crate::desktop) fn heading(title: &'static str, cx: &App) -> Div {
    div()
        .flex_none()
        .text_size(ui_length(TEXT_H3.size))
        .line_height(ui_length(TEXT_H3.line_height))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(palette(cx).text)
        .child(title)
}

impl AppShell {
    /// Keep a named setting in view on search and keyboard entry. This uses
    /// measured bounds so wrapping a translated label doesn't change the target.
    pub(super) fn setting_row(&self, title: &'static str, control: impl IntoElement) -> TrackedRow {
        TrackedRow {
            title,
            content: control.into_any_element(),
            scroll: self.settings_scroll.clone(),
            requested: self.settings_nav.field == Some(title),
        }
    }
}

#[derive(IntoElement)]
pub(super) struct TrackedRow {
    title: &'static str,
    content: AnyElement,
    scroll: ScrollHandle,
    requested: bool,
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
            .track_focus(focus)
            .child(self.content)
            .when(self.requested || entering, |el| {
                el.on_children_prepainted(move |children, window, _| {
                    let Some(field) = children.first() else {
                        return;
                    };
                    let viewport = self.scroll.bounds();
                    let padding = units(8.).to_pixels(window.rem_size());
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
