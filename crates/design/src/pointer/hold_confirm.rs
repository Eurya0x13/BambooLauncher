//! A destructive hold can disarm on movement but never transfer to another pointer.
//! The mounted button checks the actual deadline and keyboard focus during paint.
use crate::design_system::gesture_tuning;
use gpui_kit::{
    App, Hitbox, MouseButton, Pixels, Point, PointerEvent, PointerKind, PointerPass, TouchPhase,
    Window,
};

pub(crate) fn within_slop(delta: Point<Pixels>, slop: Pixels) -> bool {
    delta.x.abs().max(delta.y.abs()) <= slop
}

pub(crate) fn hold_confirm(
    hit: &Hitbox,
    window: &mut Window,
    mut handle: impl FnMut(&PointerEvent, bool, &mut Window, &mut App) -> bool + 'static,
) {
    let mut active = None;
    window.on_pointer(hit, move |e, pass, window, cx| {
        let event = &e.event;
        if pass == PointerPass::Initial {
            return;
        }

        let touch = e.kind == PointerKind::Touch;
        let inside = e.bounds().contains(&event.position);
        if pass == PointerPass::Main && event.phase == TouchPhase::Started {
            if active.is_none()
                && inside
                && window.is_window_active()
                && !e.down_consumed()
                && !e.move_consumed()
                && (!touch || window.active_touch_count() == 1)
                && (touch || e.button == Some(MouseButton::Left))
                && handle(e, true, window, cx)
            {
                active = Some((event.id, gesture_tuning(window).touch_slop));
            }
            return;
        }

        let Some((id, slop)) = active else { return };
        if event.id != id {
            return;
        }
        let cancelled = event.phase == TouchPhase::Cancelled
            || !inside
            || !window.is_window_active()
            || e.down_consumed()
            || e.move_consumed()
            || (touch && !within_slop(event.position - e.start_position, slop));
        if cancelled || event.phase == TouchPhase::Ended {
            active = None;
            if handle(e, false, window, cx) && !cancelled {
                // A release never confirms or clicks another element underneath.
                e.consume_down();
            }
        }
    });
}
