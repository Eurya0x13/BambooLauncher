// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
//! MochiSearchBar.kt. The clear control lives inside the editor.
use super::{InputState, standard_input};
use crate::design_system::{
    Button, ButtonVariant, Continuous as _, Curve, IconName, PickerBar, control_glyph,
    motion::response::Spring, palette, tokens::*,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, ElementId, Entity, Focusable as _, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, Pixels, RenderOnce, Styled as _, Window, div,
};
use std::{cell::Cell, time::Instant};

pub fn search_field(
    id: &'static str,
    label: &'static str,
    state: &Entity<InputState>,
    shortcut: bool,
) -> impl IntoElement {
    Search {
        id,
        label,
        state: state.clone(),
        shortcut,
        height: TOOLBAR_FIELD_HEIGHT,
    }
}

impl PickerBar {
    pub fn search(
        id: &'static str,
        label: &'static str,
        state: &Entity<InputState>,
        _: &App,
    ) -> impl IntoElement {
        Search {
            id,
            label,
            state: state.clone(),
            shortcut: false,
            height: Self::height(),
        }
    }
}

#[derive(IntoElement)]
struct Search {
    id: &'static str,
    label: &'static str,
    state: Entity<InputState>,
    shortcut: bool,
    height: Pixels,
}

fn animate_clear(motion: &mut Spring, now: Instant, filled: bool, reduced: bool) {
    if reduced {
        *motion = Spring::rest(f32::from(filled));
        return;
    }
    let (response, damping) = if filled { (0.36, 0.78) } else { (0.28, 1.) };
    motion.advance(now, f32::from(filled), response, damping, 0.0005);
}

impl RenderOnce for Search {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = palette(cx);
        let focus = self.state.read(cx).focus_handle(cx);
        let key = ElementId::Name(self.id.into());
        let focused = focus.is_focused(window);
        let filled = !self.state.read(cx).value().is_empty();
        let state = window.use_keyed_state((key.clone(), "search-motion"), cx, |_, _| {
            Cell::new(Spring::rest(f32::from(filled)))
        });
        let mut motion = state.read(cx).get();
        animate_clear(
            &mut motion,
            Instant::now(),
            filled,
            cx.reduce_motion() || window.is_a11y_active(),
        );
        if motion.running() {
            window.request_animation_frame();
        }
        state.read(cx).set(motion);
        let clear = motion.frame.position.max(0.);
        let height = self.height;
        let fill = colors.search_surface();
        let hint = colors.secondary_label;
        // Keep the clear slot even while empty. Its appearance must not reflow the text.
        let input = standard_input(self.id, self.label.into(), &self.state, cx)
            .h(ui_length(height))
            .min_h(ui_length(height))
            .pl(ui_length((height - ICON_INLINE) * 0.5))
            .pr(ui_length(SPACE_S8 + SPACE_S3))
            .gap(ui_length(SPACE_S2))
            .prefix(
                div()
                    .text_color(hint)
                    .child(control_glyph(IconName::Search, ICON_INLINE)),
            );
        let erase = self.state.clone();
        div()
            .relative()
            .w_full()
            .min_w_0()
            .bg(fill)
            .g2(Curve::Pill)
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                focus.focus(window, cx)
            })
            .child(input)
            .when(
                self.shortcut && !filled && !focused && clear <= 0.001,
                |field| {
                    field.child(
                        div()
                            .absolute()
                            .right(ui_length(SPACE_S3))
                            .top_0()
                            .bottom_0()
                            .flex()
                            .items_center()
                            .text_color(hint)
                            .child(TEXT_CAPTION.label(div(), "/")),
                    )
                },
            )
            .when(filled || clear > 0.001, |field| {
                let side = ICON_INLINE * (0.5 + 0.5 * clear);
                let mark = div()
                    .size(ui_length(side))
                    .bg(hint.opacity(0.6))
                    .g2(Curve::Pill)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(colors.canvas)
                    .child(control_glyph(IconName::X, side * 0.65));
                let clear_button = Button::with_content((key, "clear"), tr!("清除搜索"), mark)
                    .variant(ButtonVariant::Ghost)
                    .padding(SPACE_S0, SPACE_S0)
                    .min_width(SPACE_S8)
                    .size(crate::design_system::ControlSize::Small)
                    .on_click(move |_, window, cx| {
                        if !filled {
                            return;
                        }
                        erase.update(cx, |s, cx| s.clean(window, cx));
                        erase.read(cx).focus_handle(cx).focus(window, cx);
                    });
                field.child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .right(ui_length(SPACE_S1))
                        .flex()
                        .items_center()
                        .opacity(clear.min(1.))
                        .child(clear_button),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn clear_reverses_without_resetting_the_visible_frame() {
        let start = Instant::now();
        let mut motion = Spring::rest(0.);
        animate_clear(&mut motion, start, true, false);
        let held = start + Duration::from_millis(70);
        animate_clear(&mut motion, held, true, false);
        let prior = motion.frame;
        assert!(prior.position > 0. && prior.position < 1.);
        animate_clear(&mut motion, held, false, false);
        assert_eq!(prior, motion.frame);
        animate_clear(&mut motion, held, false, true);
        assert!(!motion.running());
        assert_eq!(motion.frame.position, 0.);
    }
}
