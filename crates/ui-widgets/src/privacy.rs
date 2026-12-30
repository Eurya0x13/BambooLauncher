// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
//! MochiPrivacy.Redacted. A presentation mask, never an access-control boundary.
use crate::design_system::{
    Button, ButtonVariant, ControlSize, Curve, IconName, MotionPreset, MotionSpring, palette,
    tokens::*,
};
use gpui_kit::{
    App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _, RenderOnce, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, base::LayoutDirection,
    canvas, div, linear_color_stop, linear_gradient,
};
use std::{cell::Cell, rc::Rc, time::Instant};

#[derive(IntoElement)]
pub struct Privacy {
    id: ElementId,
    value: SharedString,
    hidden: bool,
}

impl Privacy {
    pub fn new(id: impl Into<ElementId>, value: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            value: value.into(),
            hidden: false,
        }
    }

    pub fn initially_hidden(mut self, hidden: bool) -> Self {
        self.hidden = hidden;
        self
    }
}

fn edge(reveal: f32, width: f32, feather: f32) -> (f32, f32) {
    let width = width.max(1.);
    let fraction = feather.min(width * 0.24).max(2.) / width;
    let end = (1. + fraction) * reveal;
    ((end - fraction).max(0.), end.min(1.))
}

fn toggle_visibility(state: &mut MotionSpring, now: Instant, reduce: bool) {
    if state.target() == 0. {
        state.aim(1., now, MotionPreset::Page, reduce);
    } else {
        state.aim(0., now, MotionPreset::Settle, reduce);
    }
}

fn omit_literal(hidden: bool, reveal: f32, reader: bool) -> bool {
    hidden || reveal <= 0.001 || (reader && reveal < 0.99)
}

impl RenderOnce for Privacy {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let now = Instant::now();
        let motion = window.with_element_namespace(self.id.clone(), |window| {
            window.use_keyed_state("privacy-motion", cx, |_, _| {
                Rc::new(Cell::new(MotionSpring::rest(f32::from(!self.hidden))))
            })
        });
        let motion = motion.read(cx).clone();
        let mut state = motion.get();
        let hidden = state.target() == 0.;
        let reduce = cx.reduce_motion() || !window.is_window_active();
        let reveal = state.sample(now, reduce).clamp(0., 1.);
        motion.set(state);
        if state.running() {
            window.request_animation_frame();
        }
        let view = window.current_view();
        let toggle = move |_: &gpui_kit::ClickEvent, window: &mut Window, cx: &mut App| {
            if !window.is_window_active() {
                return;
            }
            let mut state = motion.get();
            toggle_visibility(&mut state, Instant::now(), cx.reduce_motion());
            motion.set(state);
            cx.notify(view);
        };
        let colors = palette(cx);
        let mask = colors.surface_selected.blend(colors.text.opacity(0.18));
        let rtl = LayoutDirection::global(cx).is_rtl();
        let value = TEXT_MONO
            .apply(div())
            .relative()
            .flex_1()
            .min_w_0()
            .truncate()
            .text_size(ui_length(TEXT_H2.size))
            .line_height(ui_length(TEXT_H1.line_height))
            .h(ui_length(TEXT_H1.line_height));
        // Drop the literal on the first hidden frame, even if the spring is
        // still moving outwards. Readers only get it once the wipe has opened.
        let mut value = value.id("masked-value");
        value = if omit_literal(hidden, reveal, window.is_a11y_active()) {
            value.role(Role::Label).aria_label(tr!("内容已隐藏"))
        } else {
            value.child(self.value)
        };
        if reveal < 1. {
            value = value.child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        let curve = Curve::Uniform(SPACE_S2);
                        if reveal <= 0.001 {
                            curve.paint(bounds, mask, window);
                            return;
                        }
                        let feather =
                            ui_length(METRIC_PRIVACY_FEATHER).to_pixels(window.rem_size());
                        let (a, b) = edge(reveal, bounds.size.width.as_f32(), feather.as_f32());
                        let wipe = linear_gradient(
                            if rtl { 270. } else { 90. },
                            linear_color_stop(mask.opacity(0.), a),
                            linear_color_stop(mask, b),
                        );
                        curve.paint(bounds, wipe, window);
                    },
                )
                .absolute()
                .inset_0(),
            );
        }
        let (label, icon) = if hidden {
            (tr!("显示内容"), IconName::Eye)
        } else {
            (tr!("隐藏内容"), IconName::EyeOff)
        };
        crate::row()
            .id(self.id)
            .w_full()
            .gap(ui_length(SPACE_S2))
            .child(value.cursor_pointer().on_click(toggle.clone()))
            .child(
                Button::icon_only("toggle-mask", label, icon)
                    .size(ControlSize::Small)
                    .variant(ButtonVariant::Ghost)
                    .on_click(toggle),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feather_does_not_overrun_narrow_values() {
        assert_eq!(edge(0., 40., 14.), (0., 0.));
        assert_eq!(edge(1., 200., 14.), (1., 1.));
        let (a, b) = edge(0.5, 40., 14.);
        assert!((b - a - 0.24).abs() < 0.001);
        assert!((b + a - 1.).abs() < 0.001);
    }

    #[test]
    fn never_exposes_a_hidden_value_or_a_partial_reveal_to_a_reader() {
        for progress in [0., 0.1, 0.989, 0.999, 1.] {
            assert!(omit_literal(true, progress, true));
            assert!(omit_literal(true, progress, false));
            assert_eq!(omit_literal(false, progress, true), progress < 0.99);
        }
        assert!(!omit_literal(false, 0.5, false));
    }

    #[test]
    fn reversing_a_wipe_keeps_its_velocity_and_reducing_motion_finishes_immediately() {
        let start = Instant::now();
        let at = |ms| start + std::time::Duration::from_millis(ms);
        let mut state = MotionSpring::rest(0.);
        toggle_visibility(&mut state, start, false);
        let partial = state.sample(at(80), false);
        assert!((partial - 0.336).abs() < 0.002);
        let speed = state.velocity();
        toggle_visibility(&mut state, at(96), false);
        assert_eq!(state.value(), partial);
        assert_eq!(state.velocity(), speed);
        assert_eq!(state.target(), 0.);
        assert!(state.sample(at(112), false) > partial);
        state.sample(at(196), false);
        assert!(state.velocity() < 0.);
        toggle_visibility(&mut state, at(212), false);
        assert!(state.velocity() < 0.);
        assert_eq!(state.sample(at(228), true), 1.);
        assert!(!state.running());
        toggle_visibility(&mut state, at(244), true);
        assert_eq!(state.value(), 0.);
        assert_eq!(state.velocity(), 0.);
        assert!(!state.running());
    }
}
