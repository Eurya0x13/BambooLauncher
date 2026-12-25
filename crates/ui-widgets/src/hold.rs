//! A long press observes the existing button. Taps and scrolling are still owned by GPUI.
use super::*;
use gpui_kit::{
    ElementId, GestureTuning, HitboxBehavior, LongPressEvent, MouseButton, MouseDownEvent,
    MouseExitEvent, MouseMoveEvent, MouseUpEvent, Point, RenderOnce, ScrollEvent, Task, TouchPhase,
    canvas,
};
use std::rc::Rc;

type Action = Rc<dyn Fn(Point<Pixels>, &mut Window, &mut App)>;

struct Pending {
    start: Point<Pixels>,
    _timer: Task<()>,
}

#[derive(IntoElement)]
struct Observer {
    id: ElementId,
    action: Action,
}

/// Add as an absolute child of the button's relative container, below any secondary actions.
pub fn on_hold(
    id: impl Into<ElementId>,
    action: impl Fn(Point<Pixels>, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    Observer {
        id: id.into(),
        action: Rc::new(action),
    }
}

impl RenderOnce for Observer {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(self.id, cx, |_, _| None::<Pending>);
        let action = self.action;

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
                        touch(event.start_position, window, cx);
                    } else if !window.has_long_press_capture(&capture) {
                        return;
                    }

                    window.prevent_default();
                    cx.stop_propagation();
                });

                // A mouse has no gesture recognizer. Keep a single cancellable deadline
                // only while its primary button is down on this particular surface.
                let active = state.clone();
                let cancel = move |cx: &mut App| {
                    if active.read(cx).is_some() {
                        active.update(cx, |pending, _| *pending = None);
                    }
                };
                if !window.is_window_active() || !hit.is_hovered(window) {
                    cancel(cx);
                }

                let clear = cancel.clone();
                window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                    if phase.capture() && event.button == MouseButton::Left {
                        clear(cx);
                    }
                });
                let clear = cancel.clone();
                window.on_mouse_event(move |_: &MouseExitEvent, phase, _, cx| {
                    if phase.capture() {
                        clear(cx);
                    }
                });
                let clear = cancel.clone();
                window.on_mouse_event(move |_: &ScrollEvent, phase, _, cx| {
                    if phase.capture() {
                        clear(cx);
                    }
                });

                let movement = state.clone();
                let bounds = hit.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                    if phase.capture()
                        && let Some(press) = movement.read(cx)
                        && (event.pressed_button != Some(MouseButton::Left)
                            || !bounds.is_hovered(window)
                            || dragged(press.start, event.position))
                    {
                        cancel(cx);
                    }
                });

                window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                    if !phase.capture() || !hit.is_hovered(window) || window.last_input_was_touch()
                    {
                        return;
                    }
                    if event.button != MouseButton::Left {
                        state.update(cx, |pending, _| *pending = None);
                        return;
                    }

                    let start = event.position;
                    let action = action.clone();
                    state.update(cx, |pending, cx| {
                        let timer = cx.spawn_in(window, async move |weak, cx| {
                            let delay = GestureTuning::default().long_press_duration;
                            cx.background_executor().timer(delay).await;
                            let _ = weak.update_in(cx, |_, window, cx| {
                                if window.is_window_active()
                                    && !dragged(start, window.mouse_position())
                                {
                                    action(start, window, cx);
                                }
                            });
                        });
                        *pending = Some(Pending {
                            start,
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

pub fn dragged(start: Point<Pixels>, position: Point<Pixels>) -> bool {
    (position - start).magnitude() > f32::from(GestureTuning::default().touch_slop) as f64
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::px;

    #[test]
    fn small_jitter_keeps_the_hold_but_a_diagonal_drag_cancels_it() {
        let start = point(px(15.), px(20.));
        assert!(!dragged(start, point(px(16.), px(19.))));
        assert!(dragged(start, point(px(21.), px(26.))));
    }
}
