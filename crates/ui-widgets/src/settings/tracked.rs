//! Reveal a settings row on search, keyboard entry or reflow, without fighting manual scrolling.
use super::SettingRow;
use crate::design_system::{
    IconName,
    tokens::{SPACE_S2, ui_length},
};
use gpui_kit::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _, Pixels,
    RenderOnce, ScrollHandle, Size, Styled as _, Window, div, prelude::FluentBuilder as _, px,
};
use std::cell::Cell;

#[derive(IntoElement)]
pub struct TrackedRow {
    key: ElementId,
    content: AnyElement,
    scroll: ScrollHandle,
    requested: bool,
    icon: Option<IconName>,
}

impl TrackedRow {
    pub fn new(
        key: impl Into<ElementId>,
        scroll: &ScrollHandle,
        content: impl IntoElement,
    ) -> Self {
        Self {
            key: key.into(),
            content: content.into_any_element(),
            scroll: scroll.clone(),
            requested: false,
            icon: None,
        }
    }

    pub fn reveal(mut self, requested: bool) -> Self {
        self.requested = requested;
        self
    }

    /// A muted glyph before the title makes a long list quicker to scan.
    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }
}

#[derive(Default)]
struct FocusLayout(Cell<Option<(Size<Pixels>, Pixels)>>);

impl FocusLayout {
    fn changed(&self, active: bool, viewport: Size<Pixels>, rem: Pixels) -> bool {
        let layout = active.then_some((viewport, rem));
        let previous = self.0.replace(layout);
        active && previous != layout
    }
}

impl RenderOnce for TrackedRow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let scope = window.use_keyed_state(self.key, cx, |_, cx| {
            (cx.focus_handle().tab_stop(false), FocusLayout::default())
        });
        let (focus, layout) = scope.read(cx);
        let active = focus.contains_focused(window, cx) && window.last_input_was_keyboard();
        let reveal = layout.changed(active, window.viewport_size(), window.rem_size());

        div()
            .w_full()
            .flex_none()
            .child(SettingRow::with_icon(self.icon, self.content, cx))
            .track_focus(focus)
            .when(self.requested || reveal, |el| {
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

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::size;

    #[test]
    fn keyboard_focus_reveals_once_per_layout_and_on_reentry() {
        let focus = FocusLayout::default();
        let wide = size(px(1440.), px(900.));
        let short = size(px(800.), px(360.));
        assert!(!focus.changed(false, wide, px(16.)));
        assert!(focus.changed(true, wide, px(16.)));
        assert!(!focus.changed(true, wide, px(16.)));
        assert!(focus.changed(true, short, px(16.)));
        assert!(focus.changed(true, short, px(19.2)));
        assert!(!focus.changed(true, short, px(19.2)));
        assert!(!focus.changed(false, short, px(19.2)));
        assert!(focus.changed(true, short, px(19.2)));
    }
}
