//! Item actions share a surface. Only explicit overflow buttons anchor to a control.
use super::{Panel, picker::PointerSession};
use crate::{design_system::tokens::*, hold::menu_hold};
use bamboo_design::pointer::hold_and_menu::PressSlide;
use gpui_kit::{
    Anchor, AnyElement, App, Bounds, ElementId, Focusable as _, InteractiveElement as _,
    IntoElement, MouseButton, ParentElement as _, Pixels, Point, RenderOnce, Role,
    StatefulInteractiveElement as _, Styled as _, WeakEntity, Window, anchored, base::PopoverState,
    deferred, div, point,
};

type Body = Box<dyn FnOnce(WeakEntity<PopoverState>, &App) -> Panel>;

#[derive(Default)]
struct Opening {
    position: Point<Pixels>,
    generation: usize,
    menu: PointerSession,
}

#[derive(IntoElement)]
struct PointerMenu {
    trigger: AnyElement,
    actions: Option<Actions>,
}

struct Actions {
    id: ElementId,
    body: Body,
    title: Option<String>,
    hold: bool,
}

impl RenderOnce for PointerMenu {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let trigger = div().relative().w_full().child(self.trigger);
        let Some(actions) = self.actions else {
            return trigger;
        };
        let state =
            window.use_keyed_state(actions.id.clone(), cx, |_, cx| PopoverState::new(false, cx));
        let origin =
            window.use_keyed_state((actions.id.clone(), "point"), cx, |_, _| Opening::default());
        let open = state.read(cx).is_open();
        let show = {
            let state = state.clone();
            let origin = origin.clone();

            move |position, held, window: &mut Window, cx: &mut App| {
                origin.update(cx, |opening, cx| {
                    opening.position = position;
                    opening.menu.show(position, held, cx.reduce_motion());
                    opening.generation = opening.generation.wrapping_add(1);
                    cx.notify();
                });
                state.update(cx, |s, cx| s.show(window, cx));
            }
        };
        let trigger = trigger.on_mouse_down(MouseButton::Right, {
            let show = show.clone();

            move |event, window, cx| {
                cx.stop_propagation();
                // MochiDropdown maps a secondary click to the context-menu
                // long press. Touch already emits it when the hold is claimed.
                #[cfg(target_os = "android")]
                if !open {
                    use bamboo_design::android::{Haptic, launcher_feedback};
                    launcher_feedback(cx, Haptic::LongPress);
                }
                show(event.position, None, window, cx);
            }
        });
        let trigger = if actions.hold {
            let bound = origin.clone();
            trigger.child(menu_hold((actions.id, "hold"), move |e, window, cx| {
                if e.phase == PressSlide::Open {
                    show(e.position, Some(e.id), window, cx);
                } else {
                    let session = bound.read(cx).menu.clone();
                    session.slide(e, window, cx);
                }
            }))
        } else {
            trigger
        };

        let retiring = origin.read(cx).menu.retiring();
        if !open && !retiring {
            return trigger;
        }
        if open && retiring {
            state.update(cx, |s, cx| s.dismiss(window, cx));
        }

        // A second right-click can move the popup without a closed frame in between.
        let opening = origin.read(cx);
        let cursor = Bounds::new(opening.position, Default::default());
        let key = ("pointer-actions", opening.generation);
        let menu = opening.menu.clone();
        let priority = menu.priority();
        let body = window.with_element_namespace(key, |window| {
            let popup = state.downgrade();
            let panel = (actions.body)(popup.clone(), cx);
            menu.render(panel, popup, window, cx)
        });
        let content = if retiring {
            body.into_any_element()
        } else {
            let content = div()
                .id(key)
                .occlude()
                .tab_group()
                .role(Role::Dialog)
                .track_focus(&state.read(cx).focus_handle(cx))
                .key_context("PopoverContent")
                .on_action(window.listener_for(&state, PopoverState::on_action_cancel))
                .child(body);
            if let Some(title) = actions.title {
                content.aria_label(title).into_any_element()
            } else {
                content.into_any_element()
            }
        };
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
            .with_priority(priority),
        )
    }
}

/// Long presses on recent games and right clicks open the same action list.
pub fn pointer(
    id: impl Into<ElementId>,
    trigger: impl IntoElement + 'static,
    body: impl FnOnce(WeakEntity<PopoverState>, &App) -> Panel + 'static,
) -> AnyElement {
    context(id, trigger, None, true, body)
}

/// GPUI includes the RenderOnce type in child state keys. Keep the trigger's
/// press and image state mounted while disabling all pointer menu handling.
pub fn passive_trigger(trigger: impl IntoElement) -> AnyElement {
    PointerMenu {
        trigger: trigger.into_any_element(),
        actions: None,
    }
    .into_any_element()
}

pub(super) fn context(
    id: impl Into<ElementId>,
    trigger: impl IntoElement + 'static,
    title: Option<String>,
    hold: bool,
    body: impl FnOnce(WeakEntity<PopoverState>, &App) -> Panel + 'static,
) -> AnyElement {
    PointerMenu {
        trigger: trigger.into_any_element(),
        actions: Some(Actions {
            id: id.into(),
            body: Box::new(body),
            title,
            hold,
        }),
    }
    .into_any_element()
}
