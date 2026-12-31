//! Passive press observers never retarget on movement. Consumption in either
//! earlier pass cancels the original contact once, including delayed highlights.
use gpui_kit::{App, Hitbox, MouseButton, PointerEvent, PointerPass, TouchPhase, Window};

pub fn tap_and_press(
    hit: &Hitbox,
    window: &mut Window,
    mut handler: impl FnMut(&PointerEvent, PointerPass, &mut Window, &mut App) + 'static,
) {
    let mut active = None;
    window.on_pointer(hit, move |event, pass, window, cx| {
        if pass == PointerPass::Initial && event.phase == TouchPhase::Started {
            if active.is_some()
                || event.down_consumed()
                || !window.is_window_active()
                || event
                    .button
                    .is_some_and(|button| button != MouseButton::Left)
            {
                return;
            }
            active = Some(event.id);
        }
        if active != Some(event.id) {
            return;
        }
        if pass == PointerPass::Final {
            if event.move_consumed() || event.down_consumed() || !window.is_window_active() {
                active = None;
                let mut cancel = event.clone();
                cancel.event.phase = TouchPhase::Cancelled;
                handler(&cancel, pass, window, cx);
                return;
            }
            if matches!(event.phase, TouchPhase::Cancelled | TouchPhase::Ended) {
                active = None;
            }
        }
        handler(event, pass, window, cx);
    });
}
