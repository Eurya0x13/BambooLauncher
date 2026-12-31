// Copyright 2026, mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
//! Adapted from MochiHoldButton.kt. A press owns one uninterrupted, real-time deadline.
//! There is no ordinary click or dialog-submit action that can complete a hold.

use super::{Continuous as _, Curve, LayoutDirection, palette, press, tokens::*};
use gpui_kit::base::A11yDisabledExt as _;
use gpui_kit::{
    App, ContentMask, ElementId, FocusHandle, HitboxBehavior, InteractiveElement as _, IntoElement,
    MouseButton, MouseDownEvent, MouseExitEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _,
    PinchEvent, Pixels, RenderOnce, Role, ScrollEvent, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, TouchDragEvent, TouchPhase, Window,
    accesskit::Action, canvas, div, prelude::FluentBuilder as _,
};
use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

type Confirm = Rc<dyn Fn(&mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct HoldButton {
    id: ElementId,
    label: SharedString,
    duration: Duration,
    disabled: bool,
    confirm: Option<Confirm>,
}

impl HoldButton {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            duration: MOTION_HOLD_CONFIRM,
            disabled: false,
            confirm: None,
        }
    }

    pub fn duration(mut self, duration: Duration) -> Self {
        self.duration = duration.max(Duration::from_millis(1));
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn on_confirm(mut self, confirm: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.confirm = Some(Rc::new(confirm));
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Source {
    Mouse,
    Touch,
    Enter,
    Numpad,
    Space,
    Reader,
}

impl Source {
    fn key(key: &str) -> Option<Self> {
        match key {
            "enter" => Some(Self::Enter),
            "numpadenter" | "numpad_enter" => Some(Self::Numpad),
            "space" => Some(Self::Space),
            _ => None,
        }
    }

    fn bit(self) -> u8 {
        1 << self as u8
    }
}

#[derive(Clone, Copy)]
enum Phase {
    Idle,
    Holding(Source, Instant),
    Confirmed(Instant),
    Returning(Instant, f32),
}

#[derive(Clone, Copy)]
struct Hold {
    phase: Phase,
    pressed: u8,
    duration: Duration,
}

impl Hold {
    fn new(duration: Duration) -> Self {
        Self {
            phase: Phase::Idle,
            pressed: 0,
            duration,
        }
    }

    fn press(&mut self, source: Source, repeat: bool, now: Instant) {
        if repeat || self.pressed & source.bit() != 0 {
            return;
        }
        self.pressed |= source.bit();
        if self.pressed == source.bit() {
            self.phase = Phase::Holding(source, now);
        }
    }

    fn release(&mut self, source: Source, now: Instant) {
        self.pressed &= !source.bit();
        if let Phase::Holding(owner, start) = self.phase
            && owner == source
        {
            self.phase = Phase::Returning(now, self.fraction(start, now));
        }
    }

    fn pinch(&mut self, phase: TouchPhase, now: Instant) -> bool {
        if phase != TouchPhase::Started || self.pressed & Source::Touch.bit() == 0 {
            return false;
        }
        self.release(Source::Touch, now);
        true
    }

    fn fraction(self, start: Instant, now: Instant) -> f32 {
        (now.saturating_duration_since(start).as_secs_f32() / self.duration.as_secs_f32()).min(1.)
    }

    fn complete(&mut self, now: Instant, reader: bool) -> bool {
        let Phase::Holding(source, start) = self.phase else {
            return false;
        };
        if (source == Source::Reader) != reader || now.duration_since(start) < self.duration {
            return false;
        }
        self.phase = Phase::Confirmed(now);
        if reader {
            self.pressed = 0;
        }
        true
    }

    fn sample(&mut self, now: Instant, reduce: bool) -> (f32, bool) {
        let (elapsed, from, stiffness) = match self.phase {
            Phase::Idle => return (0., false),
            Phase::Holding(source, start) => {
                let value = self.fraction(start, now);
                return (value, source != Source::Reader || value < 1.);
            }
            Phase::Confirmed(at) => {
                let elapsed = now.duration_since(at);
                if elapsed < MOTION_HOLD_RESET_DELAY {
                    return (1., true);
                }
                (elapsed - MOTION_HOLD_RESET_DELAY, 1., 300_f32)
            }
            Phase::Returning(at, from) => (now.duration_since(at), from, 500_f32),
        };
        // Critically damped, zero initial velocity. Reduced motion only skips the return.
        let t = elapsed.as_secs_f32() * stiffness.sqrt();
        let value = from * (1. + t) * (-t).exp();
        if reduce || value < 0.001 {
            self.phase = Phase::Idle;
            (0., false)
        } else {
            (value, true)
        }
    }
}

struct Mounted {
    focus: FocusHandle,
    hold: Rc<Cell<Hold>>,
    _watch: [Subscription; 2],
}

impl Mounted {
    fn cancel(&self) {
        self.hold.set(Hold::new(self.hold.get().duration));
    }
}

impl RenderOnce for HoldButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let duration = self.duration;
        let state = window.use_keyed_state((self.id.clone(), "hold"), cx, |window, cx| {
            let focus = cx.focus_handle().tab_stop(true);
            let blur = cx.on_focus_out(&focus, window, |state: &mut Mounted, _, _, cx| {
                state.cancel();
                cx.notify();
            });
            let active = cx.observe_window_activation(window, |state: &mut Mounted, window, cx| {
                if !window.is_window_active() {
                    state.cancel();
                    cx.notify();
                }
            });
            Mounted {
                focus,
                hold: Rc::new(Cell::new(Hold::new(duration))),
                _watch: [blur, active],
            }
        });
        let state = state.read(cx);
        let focus = state.focus.clone();
        let hold = state.hold.clone();
        let enabled = !self.disabled && self.confirm.is_some();
        let active = window.is_window_active();
        if !enabled || !active || !focus.is_focused(window) || duration != hold.get().duration {
            hold.set(Hold::new(duration));
        }
        let now = Instant::now();
        let mut current = hold.get();
        let reduce = cx.reduce_motion();
        let (progress, moving) = current.sample(now, reduce);
        hold.set(current);
        if moving {
            window.request_animation_frame();
        }

        let colors = palette(cx);
        let dark = colors.canvas.l < 0.5;
        let base = colors.danger.opacity(if dark { 0.22 } else { 0.12 });
        let fill = colors.danger.opacity(if dark { 0.40 } else { 0.24 });
        let rtl = LayoutDirection::global(cx).is_rtl();
        let (motion, feedback) = press::button_feedback(
            self.id.clone(),
            MOTION_FAST,
            reduce,
            true,
            false,
            None,
            window,
            cx,
        );
        let motion = if enabled && !reduce {
            motion
        } else {
            Default::default()
        };
        let face = motion.button_face(f32::from(window.rem_size()) / 16.);
        let paint = canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                Curve::Pill.paint(bounds, base, window);
                if progress > 0. {
                    let mut clip = bounds;
                    clip.size.width = bounds.size.width * progress;
                    if rtl {
                        clip.origin.x = bounds.right() - clip.size.width;
                    }
                    window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
                        Curve::Pill.paint(bounds, fill, window);
                    });
                }
            },
        )
        .absolute()
        .inset_0();
        let show_focus = focus.is_focused(window)
            && (window.last_input_was_keyboard() || window.is_a11y_active());
        let mut button = div()
            .id(self.id)
            .role(Role::Button)
            .aria_label(self.label.clone())
            .relative()
            .flex()
            .items_center()
            .justify_center()
            .min_h(ui_length(METRIC_HOLD_BUTTON))
            .min_w_0()
            .px(ui_length(SPACE_S5))
            .text_color(if enabled {
                colors.danger
            } else {
                colors.text_disabled
            })
            .child(face.place(div(), Pixels::ZERO).child(paint))
            .child(
                div()
                    .relative()
                    .min_w_0()
                    .left(face.offset.x)
                    .top(face.offset.y)
                    .child(TEXT_ACTION.label(div().min_w_0().truncate(), self.label)),
            )
            .when(show_focus, |root| {
                root.child(
                    div()
                        .absolute()
                        .inset(-STROKE_FOCUS_OFFSET)
                        .border(STROKE_FOCUS)
                        .border_color(colors.focus_ring)
                        .g2_stroke(Curve::Pill, STROKE_FOCUS),
                )
            });
        let Some(confirm) = self.confirm.filter(|_| enabled) else {
            return button.a11y_disabled(true);
        };
        let view = window.current_view();
        let down = hold.clone();
        let up = hold.clone();
        let reader = hold.clone();
        let reader_focus = focus.clone();
        let accessible = confirm.clone();
        let hint = if matches!(current.phase, Phase::Holding(Source::Reader, _)) && progress >= 1. {
            Some(tr!("再次激活确认"))
        } else if window.is_a11y_active() {
            Some(tr!("读屏操作：激活后等待进度填满，再次激活确认"))
        } else {
            (duration == MOTION_HOLD_CONFIRM).then(|| tr!("按住 1.2 秒确认，提前松开取消"))
        };
        button = button
            .track_focus(&focus)
            .cursor_pointer()
            .when_some(hint, |button, hint| button.aria_description(hint))
            .on_key_down(move |event, window, cx| {
                let Some(source) = Source::key(&event.keystroke.key) else {
                    return;
                };
                if window.is_window_active() && !event.keystroke.modifiers.modified() {
                    let mut state = down.get();
                    state.press(source, event.is_held, Instant::now());
                    down.set(state);
                    cx.notify(view);
                }
                window.prevent_default();
                cx.stop_propagation();
            })
            .on_key_up(move |event, window, cx| {
                let Some(source) = Source::key(&event.keystroke.key) else {
                    return;
                };
                let mut state = up.get();
                state.release(source, Instant::now());
                up.set(state);
                cx.notify(view);
                window.prevent_default();
                cx.stop_propagation();
            })
            // AccessKit does not distinguish a long click. A second explicit action
            // is required after the same delay. One activation can never commit.
            .on_a11y_action(Action::Click, move |_, window, cx| {
                if !window.is_window_active() {
                    return;
                }
                let mut state = reader.get();
                let now = Instant::now();
                let confirm = reader_focus.is_focused(window) && state.complete(now, true);
                if !confirm {
                    if matches!(state.phase, Phase::Holding(Source::Reader, _)) {
                        state.release(Source::Reader, now);
                    } else if state.pressed == 0 {
                        reader_focus.focus(window, cx);
                        state.press(Source::Reader, false, now);
                    }
                }
                reader.set(state);
                cx.notify(view);
                if confirm {
                    accessible(window, cx);
                }
            })
            .child(feedback)
            .child(pointer(hold, focus, confirm));
        button.a11y_disabled(false)
    }
}

fn keeps_touch_hold(event: &TouchDragEvent, slop: Pixels) -> bool {
    let delta = event.position - event.start_position;
    event.phase == TouchPhase::Moved && delta.x.abs() <= slop && delta.y.abs() <= slop
}

fn pointer(hold: Rc<Cell<Hold>>, focus: FocusHandle, confirm: Confirm) -> impl IntoElement {
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |bounds, hit, window, cx| {
            let view = window.current_view();
            let mut state = hold.get();
            let now = Instant::now();
            // Do not leave an independent timer running when the control is unmounted.
            if matches!(state.phase, Phase::Holding(Source::Mouse, _)) && !hit.is_hovered(window) {
                state.release(Source::Mouse, now);
                hold.set(state);
            }
            #[cfg(target_os = "android")]
            let touch = matches!(state.phase, Phase::Holding(Source::Touch, _));
            if window.is_window_active() && focus.is_focused(window) && state.complete(now, false) {
                hold.set(state);
                let pending = Rc::downgrade(&hold);
                let owner = focus.clone();
                window.defer(cx, move |window, cx| {
                    if window.is_window_active()
                        && owner.is_focused(window)
                        && pending.upgrade().is_some_and(
                            |h| matches!(h.get().phase, Phase::Confirmed(at) if at == now),
                        )
                    {
                        #[cfg(target_os = "android")]
                        if touch {
                            crate::android::feedback(cx, crate::android::Haptic::GestureThreshold);
                        }
                        confirm(window, cx);
                    }
                });
            }

            let down = hold.clone();
            let mouse = hit.clone();
            let target = focus.clone();
            window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
                if !phase.bubble()
                    || !mouse.is_hovered(window)
                    || !window.is_window_active()
                    || window.last_input_was_touch()
                    || window.default_prevented()
                    || e.button != MouseButton::Left
                {
                    return;
                }
                target.focus(window, cx);
                let mut state = down.get();
                state.press(Source::Mouse, false, Instant::now());
                down.set(state);
                cx.notify(view);
                cx.stop_propagation();
            });
            let release = {
                let hold = hold.clone();
                move |source: Source, cx: &mut App| {
                    let mut state = hold.get();
                    if state.pressed & source.bit() != 0 {
                        state.release(source, Instant::now());
                        hold.set(state);
                        cx.notify(view);
                    }
                }
            };
            let moved = release.clone();
            let mouse = hit.clone();
            window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                if phase.capture()
                    && (e.pressed_button != Some(MouseButton::Left)
                        || !bounds.contains(&e.position)
                        || !mouse.is_hovered(window))
                {
                    moved(Source::Mouse, cx);
                }
            });
            let up = release.clone();
            window.on_mouse_event(move |e: &MouseUpEvent, phase, _, cx| {
                if phase.capture() && e.button == MouseButton::Left {
                    up(Source::Mouse, cx);
                }
            });
            let exit = release.clone();
            window.on_mouse_event(move |_: &MouseExitEvent, phase, _, cx| {
                if phase.capture() {
                    exit(Source::Mouse, cx);
                }
            });
            let scroll = hold.clone();
            window.on_mouse_event(move |_: &ScrollEvent, phase, _, cx| {
                if phase.capture() && scroll.get().pressed != 0 {
                    scroll.set(Hold::new(scroll.get().duration));
                    cx.notify(view);
                }
            });

            // GPUI keeps a claimed drag alive when another finger lands. Android
            // sends Pinch first, even when the midpoint is outside this button.
            let pinch = hold.clone();
            window.on_mouse_event(move |e: &PinchEvent, phase, _, cx| {
                let mut state = pinch.get();
                if phase.capture() && state.pinch(e.phase, Instant::now()) {
                    pinch.set(state);
                    cx.notify(view);
                }
            });

            window.on_mouse_event(move |e: &TouchDragEvent, phase, window, cx| {
                if !phase.bubble() {
                    return;
                }
                let start = e.start_position;
                if e.phase == TouchPhase::Started {
                    if !hit.is_hovered(window)
                        || !window.is_window_active()
                        || window.default_prevented()
                        || !bounds.contains(&start)
                    {
                        return;
                    }
                    focus.focus(window, cx);
                    let mut state = hold.get();
                    state.press(Source::Touch, false, Instant::now());
                    hold.set(state);
                    cx.notify(view);
                    // The recognizer cancels us before handing a vertical swipe
                    // to the parent. Horizontal movement also disarms the hold.
                    window.claim_horizontal_touch_drag();
                } else if hold.get().pressed & Source::Touch.bit() == 0 {
                    return;
                } else {
                    window.prevent_default();
                    if !bounds.contains(&e.position)
                        || !keeps_touch_hold(e, super::gesture_tuning(window).touch_slop)
                    {
                        release(Source::Touch, cx);
                    }
                }
                cx.stop_propagation();
            });
        },
    )
    .absolute()
    .inset_0()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_input_can_confirm_early_or_repeat_after_the_deadline() {
        let now = Instant::now();
        let end = now + MOTION_HOLD_CONFIRM;
        for source in [
            Source::Mouse,
            Source::Touch,
            Source::Enter,
            Source::Numpad,
            Source::Space,
        ] {
            let mut state = Hold::new(MOTION_HOLD_CONFIRM);
            state.press(source, false, now);
            assert_eq!(
                state.sample(now + MOTION_HOLD_CONFIRM / 2, true),
                (0.5, true)
            );
            assert!(!state.complete(end - Duration::from_nanos(1), false));
            assert!(state.complete(end, false));
            state.press(source, true, end);
            assert!(!state.complete(end + MOTION_HOLD_CONFIRM, false));
            state.release(source, end);
            assert_eq!(state.sample(end, true), (1., true));
            assert_eq!(
                state.sample(end + MOTION_HOLD_RESET_DELAY, true),
                (0., false)
            );
        }
    }

    #[test]
    fn interrupted_holds_restart_at_zero_and_return_without_confirmation() {
        let now = Instant::now();
        let mut state = Hold::new(MOTION_HOLD_CONFIRM);
        state.press(Source::Mouse, false, now);
        let release = now + MOTION_HOLD_CONFIRM / 2;
        state.release(Source::Mouse, release);
        assert_eq!(state.sample(release, false), (0.5, true));
        let restart = release + MOTION_HOLD_CONFIRM / 8;
        let (value, moving) = state.sample(restart, false);
        assert!(moving && value > 0. && value < 0.5);
        state.press(Source::Touch, false, restart);
        assert_eq!(state.sample(restart, false), (0., true));
        assert!(!state.complete(now + MOTION_HOLD_CONFIRM, false));
        state.release(Source::Touch, now + MOTION_HOLD_CONFIRM);
        assert!(!state.complete(restart + MOTION_HOLD_CONFIRM, false));
    }

    #[test]
    fn dragging_across_a_wide_button_disarms_confirmation_even_inside_its_bounds() {
        let slop = gpui_kit::px(13.);
        let start = Instant::now();
        let end = start + MOTION_HOLD_CONFIRM;
        let mut event = TouchDragEvent {
            phase: TouchPhase::Moved,
            start_position: Default::default(),
            position: gpui_kit::point(slop, Pixels::ZERO),
        };
        assert!(keeps_touch_hold(&event, slop));
        event.position.x += gpui_kit::px(1.);
        let mut state = Hold::new(MOTION_HOLD_CONFIRM);
        state.press(Source::Touch, false, start);
        if !keeps_touch_hold(&event, slop) {
            state.release(Source::Touch, end - Duration::from_millis(1));
        }
        assert!(!state.complete(end, false));
        event.position = event.start_position;
        event.phase = TouchPhase::Cancelled;
        assert!(!keeps_touch_hold(&event, slop));
    }

    #[test]
    fn second_finger_cancels_even_if_the_primary_stays_down_past_the_deadline() {
        let now = Instant::now();
        let end = now + MOTION_HOLD_CONFIRM;
        let mut state = Hold::new(MOTION_HOLD_CONFIRM);
        state.press(Source::Touch, false, now);
        assert!(state.pinch(TouchPhase::Started, end - Duration::from_millis(1)));
        assert!(!state.pinch(TouchPhase::Ended, end));
        assert!(!state.complete(end, false));
        let fresh = end + MOTION_HOLD_CONFIRM;
        assert!(!state.complete(fresh, false));
        state.release(Source::Touch, fresh);
        state.press(Source::Touch, false, fresh);
        assert_eq!(state.sample(fresh, false), (0., true));
        assert!(state.complete(fresh + MOTION_HOLD_CONFIRM, false));
    }

    #[test]
    fn pinch_does_not_cancel_a_mouse_key_or_reader_hold() {
        let now = Instant::now();
        for source in [Source::Mouse, Source::Enter, Source::Space, Source::Reader] {
            let mut state = Hold::new(MOTION_HOLD_CONFIRM);
            state.press(source, false, now);
            assert!(!state.pinch(TouchPhase::Started, now));
            assert!(state.complete(now + MOTION_HOLD_CONFIRM, source == Source::Reader));
        }
    }

    #[test]
    fn overlapping_sources_cannot_transfer_or_resume_a_press() {
        let mut state = Hold::new(MOTION_HOLD_CONFIRM);
        let now = Instant::now();
        state.press(Source::Enter, false, now);
        state.press(Source::Space, false, now);
        state.release(Source::Enter, now);
        state.press(Source::Space, true, now);
        state.press(Source::Space, false, now);
        assert!(!state.complete(now + MOTION_HOLD_CONFIRM, false));
        state.release(Source::Space, now);
        state.press(Source::Space, false, now);
        assert!(state.complete(now + MOTION_HOLD_CONFIRM, false));
    }

    #[test]
    fn a_repeat_after_focus_loss_cannot_start_a_fresh_hold() {
        let now = Instant::now();
        let mut state = Hold::new(MOTION_HOLD_CONFIRM);
        state.press(Source::Enter, true, now);
        assert!(!state.complete(now + MOTION_HOLD_CONFIRM, false));
        assert_eq!(Source::key("enter"), Some(Source::Enter));
        assert_eq!(Source::key("numpadenter"), Some(Source::Numpad));
        assert_eq!(Source::key("space"), Some(Source::Space));
        for key in ["escape", "tab", "delete"] {
            assert_eq!(Source::key(key), None);
        }
    }

    #[test]
    fn reader_needs_an_explicit_second_action_after_the_full_interval() {
        let mut state = Hold::new(MOTION_HOLD_CONFIRM);
        let now = Instant::now();
        state.press(Source::Reader, false, now);
        assert!(!state.complete(now, true));
        let end = now + MOTION_HOLD_CONFIRM;
        assert_eq!(state.sample(end, true), (1., false));
        assert!(!state.complete(end, false));
        assert!(state.complete(end, true));
        assert!(!state.complete(end, true));
        state.press(Source::Enter, false, end);
        assert!(!state.complete(end + MOTION_HOLD_CONFIRM, true));
    }
}
