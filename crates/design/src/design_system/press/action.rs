// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
//! ButtonCore's release tolerance for a fixed row of independent actions.
//! GPUI turns unclaimed finger movement into a pan even over a fixed footer.
//! Only a button with its own activation may claim this gesture.
use super::*;
use gpui_kit::{ClickEvent, FocusHandle, Hitbox, MouseClickEvent};
#[cfg(target_os = "android")]
use gpui_kit::{TouchClickEvent, TouchDragEvent, TouchPhase};

#[derive(Clone, Copy)]
pub(in crate::design_system) enum FixedButton {
    Regular,
    Hero,
}

impl FixedButton {
    fn accepts(self, bounds: Bounds<Pixels>, point: Point<Pixels>, scale: f32) -> bool {
        // MochiButtonDefaults.cancelSlop applies on release. Keep the seams of
        // the horizontal strip strict, including the launch/menu split.
        let tolerance = match self {
            Self::Regular => 48.,
            Self::Hero => 56.,
        };
        let slop = px(tolerance * scale);
        point.x >= bounds.left()
            && point.x < bounds.right()
            && point.y > bounds.top() - slop
            && point.y < bounds.bottom() + slop
    }
}

type Click = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

#[derive(Clone)]
pub(in crate::design_system) struct FixedAction {
    kind: FixedButton,
    focus: FocusHandle,
    click: Click,
}

impl FixedAction {
    pub(in crate::design_system) fn new(
        kind: FixedButton,
        focus: FocusHandle,
        click: Click,
    ) -> Self {
        Self { kind, focus, click }
    }

    fn activate(&self, event: ClickEvent, window: &mut Window, cx: &mut App) {
        self.focus.focus(window, cx);
        (self.click)(&event, window, cx);
        cx.stop_propagation();
    }

    pub(super) fn observe(
        self,
        state: Rc<Cell<State>>,
        hit: Hitbox,
        duration: Duration,
        window: &mut Window,
    ) {
        let scale = f32::from(window.rem_size()) / 16.;
        let view = window.current_view();
        let down = state.clone();
        let area = hit.clone();
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, _| {
            if phase.bubble()
                && event.button == MouseButton::Left
                && !window.last_input_was_touch()
                && area.is_hovered(window)
            {
                let mut current = down.get();
                if let Some(press) = &mut current.press {
                    press.origin = Some(event.position);
                    down.set(current);
                }
            }
        });

        // Native clicks stay with GPUI. Handle only the extra release margin,
        // after the capture pass has retired all controls' pending mouse downs.
        let up = state.clone();
        let area = hit.clone();
        let mouse = self.clone();
        let mut pending = None;
        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
            if event.button != MouseButton::Left || window.last_input_was_touch() {
                return;
            }
            if phase.capture() {
                pending = None;
                let mut current = up.get();
                if !current.mouse_held()
                    || area.bounds.contains(&event.position)
                    || area.is_hovered(window)
                    || !mouse.kind.accepts(area.bounds, event.position, scale)
                    || cx.has_active_drag()
                    || window.captured_hitbox().is_some()
                {
                    return;
                }
                let Some(origin) = current.press.and_then(|press| press.origin) else {
                    return;
                };
                if area.is_hovered_at(origin, window) && window.is_window_active() {
                    let now = Instant::now();
                    current.end(now, duration);
                    current.enter(false, now, duration);
                    up.set(current);
                    pending = Some(origin);
                    cx.notify(view);
                }
            } else if let Some(origin) = pending.take()
                && !window.default_prevented()
            {
                let down = MouseDownEvent {
                    position: origin,
                    button: event.button,
                    modifiers: event.modifiers,
                    click_count: event.click_count,
                    first_mouse: false,
                };
                let click = ClickEvent::Mouse(MouseClickEvent {
                    down,
                    up: event.clone(),
                });
                mouse.activate(click, window, cx);
            }
        });

        #[cfg(target_os = "android")]
        {
            let mut release = false;
            window.on_mouse_event(move |event: &TouchDragEvent, phase, window, cx| {
                let mut current = state.get();
                if phase.capture() {
                    release = false;
                    let Some(press) = current.press else {
                        return;
                    };
                    if press.origin != Some(event.start_position)
                        || !press.touch
                        || press.release.is_some()
                        || !matches!(event.phase, TouchPhase::Ended | TouchPhase::Cancelled)
                    {
                        return;
                    }
                    release = event.phase == TouchPhase::Ended
                        && window.is_window_active()
                        && hit.is_hovered_at(event.start_position, window)
                        && self.kind.accepts(hit.bounds, event.position, scale);
                    current.finish_touch(Instant::now(), duration, !release);
                    state.set(current);
                    cx.notify(view);
                } else if event.phase == TouchPhase::Started {
                    if window.default_prevented() || !hit.is_hovered(window) {
                        return;
                    }
                    if let Some(press) = &mut current.press
                        && press.touch
                        && press.release.is_none()
                    {
                        press.origin = Some(event.start_position);
                        state.set(current);
                        window.prevent_default();
                        cx.stop_propagation();
                    }
                } else if release && !window.default_prevented() {
                    let click = ClickEvent::Touch(TouchClickEvent {
                        position: event.position,
                        tap_count: 1,
                        long_press: false,
                    });
                    self.activate(click, window, cx);
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tolerance_is_scaled_and_never_reaches_into_the_next_action() {
        for scale in [0.88, 1., 1.5] {
            let p = |x, y| point(px(x * scale), px(y * scale));
            let bounds = Bounds::new(p(0., 0.), gpui_kit::size(px(100. * scale), px(44. * scale)));
            let regular = FixedButton::Regular;
            let hero = FixedButton::Hero;
            assert!(regular.accepts(bounds, p(50., -47.), scale));
            assert!(!regular.accepts(bounds, p(50., -49.), scale));
            assert!(hero.accepts(bounds, p(50., -55.), scale));
            assert!(!hero.accepts(bounds, p(50., -57.), scale));
            assert!(!hero.accepts(bounds, p(100., 22.), scale));
            assert!(!regular.accepts(bounds, p(-1., 22.), scale));
        }
    }
}
