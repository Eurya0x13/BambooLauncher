//! A long press observes the existing button. Taps and scrolling are still owned by GPUI.
use super::*;
use bamboo_design::design_system::gesture_tuning;
use gpui_kit::{
    ElementId, HitboxBehavior, LongPressEvent, MouseButton, MouseDownEvent, MouseExitEvent,
    MouseMoveEvent, MouseUpEvent, Point, RenderOnce, ScrollEvent, Task, TouchPhase, canvas,
};
use std::rc::Rc;

type Action = Rc<dyn Fn(TouchPhase, Point<Pixels>, &mut Window, &mut App)>;

struct Pending {
    start: Point<Pixels>,
    dragging: bool,
    _timer: Task<()>,
}

#[derive(IntoElement)]
struct Observer {
    id: ElementId,
    action: Action,
    continuous: bool,
}

/// Add as an absolute child of the button's relative container, below any secondary actions.
pub fn on_hold(
    id: impl Into<ElementId>,
    action: impl Fn(Point<Pixels>, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    Observer {
        id: id.into(),
        action: Rc::new(move |phase, point, window, cx| {
            if phase == TouchPhase::Started {
                action(point, window, cx);
            }
        }),
        continuous: false,
    }
}

/// Once the hold is recognized its originating surface owns the rest of the stroke.
/// Keep the observer mounted with the same ID until the release or cancellation.
pub fn on_hold_drag(
    id: impl Into<ElementId>,
    action: impl Fn(TouchPhase, Point<Pixels>, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    Observer {
        id: id.into(),
        action: Rc::new(action),
        continuous: true,
    }
}

impl RenderOnce for Observer {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(self.id, cx, |_, _| None::<Pending>);
        let action = self.action;
        let continuous = self.continuous;

        canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |_, hit, window, cx| {
                let capture = state.clone();
                let touch_hit = hit.clone();
                let touch = action.clone();
                window.on_mouse_event(move |event: &LongPressEvent, phase, window, cx| {
                    if !phase.bubble() {
                        return;
                    }

                    if event.phase == TouchPhase::Started {
                        if window.default_prevented() || !touch_hit.is_hovered(window) {
                            return;
                        }
                        window.capture_long_press(&capture);
                        #[cfg(target_os = "android")]
                        bamboo_design::android::long_press_feedback(cx);
                        touch(event.phase, event.start_position, window, cx);
                    } else if !window.has_long_press_capture(&capture) {
                        return;
                    } else if continuous {
                        touch(event.phase, event.position, window, cx);
                    }

                    window.prevent_default();
                    cx.stop_propagation();
                });

                // A mouse has no gesture recognizer. Keep a single cancellable deadline
                // only while its primary button is down on this particular surface.
                let active = state.clone();
                let finish = action.clone();
                let end = move |phase, at, window: &mut Window, cx: &mut App| {
                    if active.read(cx).is_some() {
                        let press = active.update(cx, |pending, _| pending.take());
                        if press.is_some_and(|press| press.dragging) {
                            finish(phase, at, window, cx);
                        }
                    }
                };
                let dragging = |press: &Option<Pending>| press.as_ref().is_some_and(|p| p.dragging);
                if !window.is_window_active()
                    || (!hit.is_hovered(window) && !dragging(state.read(cx)))
                {
                    end(TouchPhase::Cancelled, window.mouse_position(), window, cx);
                }

                let clear = end.clone();
                window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                    if phase.capture() && event.button == MouseButton::Left {
                        clear(TouchPhase::Ended, event.position, window, cx);
                    }
                });
                let clear = end.clone();
                let exit = state.clone();
                window.on_mouse_event(move |event: &MouseExitEvent, phase, window, cx| {
                    if phase.capture()
                        && (event.pressed_button != Some(MouseButton::Left)
                            || !dragging(exit.read(cx)))
                    {
                        clear(TouchPhase::Cancelled, event.position, window, cx);
                    }
                });
                let clear = end.clone();
                let wheel = state.clone();
                window.on_mouse_event(move |_: &ScrollEvent, phase, window, cx| {
                    if phase.capture() {
                        if dragging(wheel.read(cx)) {
                            window.prevent_default();
                            cx.stop_propagation();
                        } else {
                            clear(TouchPhase::Cancelled, window.mouse_position(), window, cx);
                        }
                    }
                });

                let movement = state.clone();
                let bounds = hit.clone();
                let step = action.clone();
                let clear = end.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                    let Some(press) = movement.read(cx) else {
                        return;
                    };
                    if !phase.capture() {
                        return;
                    }
                    if event.pressed_button != Some(MouseButton::Left) || !window.is_window_active()
                    {
                        clear(TouchPhase::Cancelled, event.position, window, cx);
                    } else if press.dragging {
                        // The viewport may still be watching the initial mouse down.
                        // A vertical sweep must not start an elastic pull underneath it.
                        window.prevent_default();
                        step(TouchPhase::Moved, event.position, window, cx);
                    } else if !bounds.is_hovered(window)
                        || dragged(
                            press.start,
                            event.position,
                            gesture_tuning(window).touch_slop,
                        )
                    {
                        clear(TouchPhase::Cancelled, event.position, window, cx);
                    }
                });

                window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                    if !phase.capture() || !hit.is_hovered(window) || window.last_input_was_touch()
                    {
                        return;
                    }
                    if event.button != MouseButton::Left {
                        end(TouchPhase::Cancelled, event.position, window, cx);
                        return;
                    }

                    let start = event.position;
                    let tuning = gesture_tuning(window);
                    let action = action.clone();
                    state.update(cx, |pending, cx| {
                        let timer = cx.spawn_in(window, async move |weak, cx| {
                            cx.background_executor()
                                .timer(tuning.long_press_duration)
                                .await;
                            let _ = weak.update_in(cx, |pending, window, cx| {
                                if window.is_window_active()
                                    && !dragged(start, window.mouse_position(), tuning.touch_slop)
                                    && let Some(press) = pending
                                {
                                    press.dragging = continuous;
                                    action(TouchPhase::Started, start, window, cx);
                                }
                            });
                        });
                        *pending = Some(Pending {
                            start,
                            dragging: false,
                            _timer: timer,
                        });
                    });
                });
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }
}

pub fn dragged(start: Point<Pixels>, position: Point<Pixels>, slop: Pixels) -> bool {
    (position - start).magnitude() > f64::from(slop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::px;

    #[test]
    fn small_jitter_keeps_the_hold_but_a_diagonal_drag_cancels_it() {
        let start = point(px(15.), px(20.));
        assert!(!dragged(start, point(px(16.), px(19.)), px(8.)));
        assert!(dragged(start, point(px(21.), px(26.)), px(8.)));
        assert!(!dragged(start, point(px(21.), px(26.)), px(10.)));
    }
}
