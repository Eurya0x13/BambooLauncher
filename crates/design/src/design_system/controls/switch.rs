// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// M3Switch.kt and MochiElastic.kt, ported to GPUI frame times and pointer events.
// Distances are in logical units. The hit box never stretches with the paint.
mod animation;
mod gesture;
mod paint;

use super::*;
use crate::design_system::{FollowSpring, smooth};
use animation::Motion;
use gesture::{Contact, gesture_sensor};
use gpui_kit::{ClickEvent, HitboxBehavior, Point, TouchPhase};
pub(super) use paint::subtle_stroke;

const STRETCH_START: f32 = 24.;
const TRAVEL: f32 = 20.;
const MAX_PULL: f32 = 14.;
const WRITE_BACK_FRAMES: u8 = 8;

fn pull(p: f32) -> f32 {
    let over = ((p - p.clamp(0., 1.)) * TRAVEL).clamp(-MAX_PULL, MAX_PULL);
    over * over.abs() / (over.abs() + 0.3)
}

fn drag_progress(raw: f32) -> f32 {
    let inside = raw.clamp(0., 1.);
    let excess = (raw - inside) * TRAVEL;
    let width = f32::from(SWITCH_TRACK_WIDTH);
    let f = (1. - 1. / (excess.abs() * 0.55 / width + 1.)) * width;
    inside + excess.signum() * f / (1. + f / MAX_PULL) / TRAVEL
}

type Change = Rc<dyn Fn(&bool, &mut Window, &mut App)>;

pub(super) fn render(toggle: Toggle, window: &mut Window, cx: &mut App) -> impl IntoElement {
    let colors = palette(cx);
    let checked = toggle.checked;
    let disabled = toggle.disabled;
    let reduce = cx.reduce_motion();
    let rtl = LayoutDirection::global(cx).is_rtl();
    let now = Instant::now();
    let state = window.with_element_namespace(toggle.id.clone(), |window| {
        window.use_keyed_state("switch", cx, |_, cx| {
            (cx.focus_handle(), Rc::new(Cell::new(Motion::new(checked))))
        })
    });
    let (focus, shared) = state.read(cx).clone();
    let focused = !disabled && focus.is_focused(window);
    let show_focus = focused && (window.last_input_was_keyboard() || window.is_a11y_active());
    let mut motion = shared.get();
    if disabled || !window.is_window_active() {
        motion.deactivate(checked);
    } else if !focused {
        motion.keyboard_pressed = None;
    }
    if motion.advance(checked, reduce, now) {
        motion.schedule(&shared, window);
    }
    shared.set(motion);
    let change: Change = toggle.on_change.into();
    let sensor = gesture_sensor(shared.clone(), checked, rtl, reduce, change.clone());
    let track = paint::face(
        motion,
        colors,
        rtl,
        disabled,
        checked,
        toggle.thumb_check,
        show_focus,
    );

    // Leave activation to GPUI. Only mirror the pending key press for the animation.
    let key_down = shared.clone();
    let key_up = shared.clone();
    let view = window.current_view();
    Switch::new(toggle.id)
        .accessibility_label(toggle.label)
        .checked(checked)
        .disabled(disabled)
        .track_focus(&focus)
        .relative()
        .flex()
        .items_center()
        .justify_center()
        .w(ui_length(SWITCH_TRACK_WIDTH))
        .h(ui_length(BUTTON_MEDIUM))
        .min_w(CONTROL_TOUCH_MIN_TARGET)
        .min_h(CONTROL_TOUCH_MIN_TARGET)
        .flex_shrink_0()
        .when(!disabled, |control| control.cursor_pointer().child(sensor))
        .when(focused, |control| {
            control
                .on_key_down(move |event, window, cx| {
                    let key = &event.keystroke;
                    if event.is_held || window.default_prevented() || key.modifiers.modified() {
                        return;
                    }
                    let mut motion = key_down.get();
                    if motion.keyboard_pressed.is_none() {
                        motion.keyboard_pressed = match key.key.as_str() {
                            "space" => Some("space"),
                            "enter" => Some("enter"),
                            _ => return,
                        };
                        key_down.set(motion);
                        cx.notify(view);
                    }
                })
                .on_key_up(move |event, _, cx| {
                    let mut motion = key_up.get();
                    if motion.keyboard_pressed == Some(event.keystroke.key.as_str()) {
                        motion.keyboard_pressed = None;
                        key_up.set(motion);
                        cx.notify(view);
                    }
                })
        })
        .child(track)
        .on_change(move |next, event, window, cx| {
            if window.is_window_active()
                && (matches!(event, ClickEvent::Keyboard(_)) || !shared.get().suppress_click)
            {
                #[cfg(target_os = "android")]
                if matches!(event, ClickEvent::Keyboard(_)) && next != checked {
                    crate::android::launcher_feedback(cx, crate::android::Haptic::Confirm);
                }
                change(&next, window, cx);
            }
        })
}
