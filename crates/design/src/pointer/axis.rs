use crate::design_system::{AxisDrag, gesture_tuning};
use gpui_kit::{
    App, Hitbox, MouseButton, PointerEvent, PointerKind, PointerPass, TouchId, TouchPhase, Window,
};
use std::{cell::Cell, rc::Rc, time::Duration};

#[derive(Clone, Copy)]
struct Active {
    id: TouchId,
    owned: bool,
}

/// Prepare on Down. A rejected sample leaves the parent free to scroll.
pub fn axis_drag(
    hit: &Hitbox,
    axis: AxisDrag,
    window: &mut Window,
    handle: impl FnMut(&PointerEvent, &mut Window, &mut App) -> bool + 'static,
) {
    observe(hit, axis, None, window, handle);
}

/// Stationary holds may also take over a scrubber, regardless of the next axis.
pub fn axis_drag_with_hold(
    hit: &Hitbox,
    axis: AxisDrag,
    mouse_delay: Duration,
    window: &mut Window,
    handle: impl FnMut(&PointerEvent, &mut Window, &mut App) -> bool + 'static,
) {
    observe(hit, axis, Some(mouse_delay), window, handle);
}

fn observe(
    hit: &Hitbox,
    axis: AxisDrag,
    hold: Option<Duration>,
    window: &mut Window,
    mut handle: impl FnMut(&PointerEvent, &mut Window, &mut App) -> bool + 'static,
) {
    let active = Rc::new(Cell::new(None::<Active>));
    let tuning = gesture_tuning(window);
    window.on_pointer(hit, move |e, pass, window, cx| {
        use TouchPhase::*;
        if pass == PointerPass::Initial {
            return;
        }
        let touch = e.kind == PointerKind::Touch;
        if e.phase == Started && pass == PointerPass::Main {
            if active.get().is_some()
                || e.down_consumed()
                || !window.is_window_active()
                || (!touch && e.button != Some(MouseButton::Left))
                || !handle(e, window, cx)
            {
                return;
            }
            let id = e.id;
            active.set(Some(Active { id, owned: false }));
            if let Some(delay) = hold {
                let delay = if touch {
                    tuning.long_press_duration
                } else {
                    delay
                };
                let state = Rc::downgrade(&active);
                window
                    .spawn(cx, async move |cx| {
                        cx.background_executor().timer(delay).await;
                        let Some(state) = state.upgrade() else { return };
                        let _ = cx.update(|window, _| {
                            if state.get().is_some_and(|s| s.id == id && !s.owned)
                                && window.is_window_active()
                                && window.claim_pointer_move(id)
                            {
                                state.set(Some(Active { id, owned: true }));
                            }
                        });
                    })
                    .detach();
            }
            return;
        }
        let Some(mut stroke) = active.get().filter(|s| s.id == e.id) else {
            return;
        };
        let slop = if touch {
            tuning.touch_slop
        } else {
            gpui_kit::px(5. * f32::from(window.rem_size()) / 16.)
        };
        let direction = AxisDrag::dominant(e.position - e.start_position, slop);
        if e.phase == Cancelled
            || !window.is_window_active()
            || (!stroke.owned
                && (e.move_consumed()
                    || e.down_consumed()
                    || (direction.is_some_and(|d| d != axis))))
        {
            active.set(None);
            let mut cancel = e.clone();
            cancel.event.phase = Cancelled;
            handle(&cancel, window, cx);
            return;
        }
        if pass != PointerPass::Main {
            return;
        }
        if !stroke.owned && hold.is_none() && direction.is_none() && e.phase == Moved {
            return;
        }
        if !handle(e, window, cx) {
            active.set(None);
            return;
        }
        if !stroke.owned && direction.is_some() {
            stroke.owned = true;
            e.consume_move();
        }
        active.set((e.phase != Ended).then_some(stroke));
    });
}
