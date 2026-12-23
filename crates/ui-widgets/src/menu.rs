//! Item actions share a surface. Only explicit overflow buttons anchor to a control.
use super::*;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, Bounds, ElementId, HitboxBehavior, LongPressEvent, MouseButton, Pixels, Point,
    RenderOnce, TouchPhase, WeakEntity, anchored,
    base::{POPUP_PRIORITY, PopoverState},
    canvas, deferred,
};

type Body = Box<dyn FnOnce(WeakEntity<PopoverState>, &mut Window, &mut App) -> AnyElement>;

#[derive(Default)]
struct Opening {
    position: Point<Pixels>,
    generation: usize,
}

#[derive(IntoElement)]
struct PointerMenu {
    id: ElementId,
    trigger: AnyElement,
    body: Body,
}

impl RenderOnce for PointerMenu {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state =
            window.use_keyed_state(self.id.clone(), cx, |_, cx| PopoverState::new(false, cx));
        let origin =
            window.use_keyed_state((self.id.clone(), "point"), cx, |_, _| Opening::default());
        let open = state.read(cx).is_open();
        let show = {
            let state = state.clone();
            let origin = origin.clone();

            move |position, window: &mut Window, cx: &mut App| {
                origin.update(cx, |opening, cx| {
                    opening.position = position;
                    opening.generation = opening.generation.wrapping_add(1);
                    cx.notify();
                });
                state.update(cx, |s, cx| s.show(window, cx));
            }
        };
        let trigger = div()
            .id(self.id)
            .relative()
            .w_full()
            .child(self.trigger)
            .on_mouse_down(MouseButton::Right, {
                let show = show.clone();

                move |event, window, cx| {
                    cx.stop_propagation();
                    show(event.position, window, cx);
                }
            })
            .when(cfg!(target_os = "android"), |trigger| {
                // Let GPUI arbitrate taps, scrolling and long presses. Claiming
                // Started prevents release from activating the underlying row.
                let state = state.clone();

                trigger.child(
                    canvas(
                        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
                        move |_, hitbox, window, _| {
                            window.on_mouse_event(
                                move |event: &LongPressEvent, phase, window, cx| {
                                    if !phase.bubble() {
                                        return;
                                    }

                                    if event.phase == TouchPhase::Started {
                                        if window.default_prevented() || !hitbox.is_hovered(window)
                                        {
                                            return;
                                        }

                                        window.capture_long_press(&state);
                                        #[cfg(target_os = "android")]
                                        bamboo_design::android::long_press_feedback(cx);
                                        show(event.start_position, window, cx);
                                    } else if !window.has_long_press_capture(&state) {
                                        return;
                                    }

                                    window.prevent_default();
                                    cx.stop_propagation();
                                },
                            );
                        },
                    )
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full(),
                )
            });

        if !open {
            return trigger;
        }

        // A second right-click can move the popup without a closed frame in between.
        let opening = origin.read(cx);
        let cursor = Bounds::new(opening.position, Default::default());
        let key = ("pointer-actions", opening.generation);
        let body =
            window.with_element_namespace(key, |window| (self.body)(state.downgrade(), window, cx));
        let content = div()
            .id(key)
            .occlude()
            .tab_group()
            .role(Role::Dialog)
            .track_focus(&state.read(cx).focus_handle(cx))
            .key_context("PopoverContent")
            .on_action(window.listener_for(&state, PopoverState::on_action_cancel))
            .child(body)
            .on_mouse_down_out(move |_, window, cx| {
                state.update(cx, |s, cx| s.dismiss(window, cx))
            });
        #[cfg(target_os = "android")]
        let margin = bamboo_design::android_insets::logical(window)
            .0
            .map(|v| *v + SPACE_S1);
        #[cfg(not(target_os = "android"))]
        let margin = SPACE_S1;

        trigger.child(
            deferred(
                anchored()
                    .attach(cursor, Anchor::BottomRight)
                    .offset(point(SPACE_S1, SPACE_S1))
                    .snap_to_window_with_margin(margin)
                    .child(content),
            )
            .with_priority(POPUP_PRIORITY),
        )
    }
}

/// Share pointer anchoring, dismissal and Android's long-press arbitration
/// with surfaces that have their own presentation and entrance transition.
pub fn pointer(
    id: impl Into<ElementId>,
    trigger: impl IntoElement + 'static,
    body: impl FnOnce(WeakEntity<PopoverState>, &mut Window, &mut App) -> AnyElement + 'static,
) -> AnyElement {
    PointerMenu {
        id: id.into(),
        trigger: trigger.into_any_element(),
        body: Box::new(body),
    }
    .into_any_element()
}
