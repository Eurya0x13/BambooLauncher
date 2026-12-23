//! Item actions share a surface. Only explicit overflow buttons anchor to a control.
use super::*;
use crate::design_system::{Continuous, Curve, menu_open_up, spring_progress};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, Animation, AnimationExt as _, Bounds, ElementId, HitboxBehavior, LongPressEvent,
    MouseButton, RenderOnce, TouchPhase, WeakEntity, anchored,
    base::{POPUP_PRIORITY, Popover, PopoverState},
    canvas, deferred, px,
};

type Body = Box<dyn FnOnce(WeakEntity<PopoverState>, &mut Window, &mut App) -> AnyElement>;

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
            window.use_keyed_state((self.id.clone(), "point"), cx, |_, _| point(px(0.), px(0.)));
        let open = state.read(cx).is_open();
        let show = {
            let state = state.clone();
            let origin = origin.clone();

            move |position, window: &mut Window, cx: &mut App| {
                origin.update(cx, |p, cx| {
                    *p = position;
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

        let content = div()
            .id("pointer-actions")
            .occlude()
            .tab_group()
            .role(Role::Dialog)
            .track_focus(&state.read(cx).focus_handle(cx))
            .key_context("PopoverContent")
            .on_action(window.listener_for(&state, PopoverState::on_action_cancel))
            .child((self.body)(state.downgrade(), window, cx))
            .on_mouse_down_out(move |_, window, cx| {
                state.update(cx, |s, cx| s.dismiss(window, cx))
            });
        let cursor = Bounds::new(*origin.read(cx), Default::default());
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

pub fn attach(
    id: impl Into<ElementId>,
    trigger: impl IntoElement + 'static,
    button: MouseButton,
    title: String,
    entries: impl FnOnce(WeakEntity<PopoverState>, &App) -> Vec<Div> + 'static,
) -> AnyElement {
    let body = move |state, window: &Window, cx: &App| {
        let colors = palette(cx);

        let menu = column()
            .w(ui_length(px(216.)))
            .gap_0()
            .p(SPACE_S1)
            .bg(colors.surface_raised)
            .shadow(vec![popover_shadow(colors.shadow)])
            .border(STROKE_CONTROL)
            .border_color(colors.border)
            .rounded(px(17.))
            .g2(Curve::Floating)
            .child(
                TEXT_LABEL.apply(
                    div()
                        .flex_shrink_0()
                        .mx(SPACE_S2)
                        .py(SPACE_S2)
                        .border_b(STROKE_DIVIDER)
                        .border_color(colors.border)
                        .text_color(colors.text_muted)
                        .line_clamp(2)
                        .text_ellipsis()
                        .child(title),
                ),
            );
        let items = entries(state, cx);

        #[cfg(target_os = "android")]
        let height = {
            let (safe, _) = bamboo_design::android_insets::logical(window);
            window.viewport_size().height - safe.top - safe.bottom - SPACE_S4
        };
        // Leave room for a long list on either side of its trigger.
        #[cfg(not(target_os = "android"))]
        let height = window.viewport_size().height * 0.56;

        menu.max_h(height.max(px(48.))).child(
            column()
                .id("menu-items")
                .min_h_0()
                .gap_0()
                .overflow_y_scroll()
                .children(items),
        )
    };

    if button == MouseButton::Left {
        Popover::new(id)
            .anchor(Anchor::TopRight)
            .offset(SPACE_S1)
            .trigger_with(move |_, _, _| trigger.into_any_element())
            .content(move |_, window, cx| {
                menu_open_up("overflow-menu-enter", body(cx.weak_entity(), window, cx))
            })
            .into_any_element()
    } else {
        pointer(id, trigger, move |popup, window, cx| {
            menu_open_up("pointer-menu-enter", body(popup, window, cx)).into_any_element()
        })
    }
}

/// One value of a filter. The current value carries a check mark.
pub fn option(
    id: usize,
    label: impl Into<SharedString>,
    selected: bool,
    popup: WeakEntity<PopoverState>,
    cx: &App,
    run: impl Fn(&mut Window, &mut App) + 'static,
) -> Div {
    let colors = palette(cx);
    let label = label.into();
    let content = row()
        .w_full()
        .gap(SPACE_S2)
        .child(div().flex_1().min_w_0().truncate().child(label.clone()))
        .children(selected.then(|| {
            div()
                .flex_shrink_0()
                .text_color(colors.accent)
                .child(icon(IconName::Check))
        }));

    column().flex_shrink_0().gap_0().child(
        Button::with_content(("menu-value", id), label, content)
            .full_width()
            .padding(SPACE_S2, SPACE_S1)
            .variant(ButtonVariant::Ghost)
            .on_click(move |_, window, cx| {
                let _ = popup.update(cx, |s, cx| s.dismiss(window, cx));
                run(window, cx);
            }),
    )
}

pub fn entry(
    id: usize,
    label: &'static str,
    glyph: IconName,
    destructive: bool,
    popup: WeakEntity<PopoverState>,
    cx: &App,
    run: impl Fn(&mut Window, &mut App) + 'static,
) -> Div {
    let colors = palette(cx);
    let content = row()
        .gap(SPACE_S3)
        .when(destructive, |r| r.text_color(colors.danger))
        .child(
            div()
                .text_color(if destructive {
                    colors.danger
                } else {
                    colors.accent
                })
                .child(icon(glyph)),
        )
        .child(label)
        // Stagger the label and icon only. The full hit area stays stationary.
        .with_animation(
            ("menu-option", id),
            Animation::new(MOTION_NORMAL),
            move |content, t| {
                let delay = (id.min(5) as f32) * 0.055;
                let offset = 1. - spring_progress((t - delay) / (1. - delay));

                content
                    .relative()
                    .left(SPACE_S1 * offset)
                    .opacity(1. - 0.65 * offset)
            },
        );

    column()
        .flex_shrink_0()
        .gap_0()
        .when(destructive, |d| {
            d.child(div().mx(SPACE_S2).h(STROKE_DIVIDER).bg(colors.border))
        })
        .child(
            Button::with_content(("item-action", id), label, content)
                .full_width()
                .padding(SPACE_S2, SPACE_S1)
                .when(cfg!(target_os = "android"), |b| {
                    b.fill_height(CONTROL_ANDROID_MIN_TARGET_DP)
                })
                .variant(ButtonVariant::Ghost)
                .on_click(move |_, window, cx| {
                    let _ = popup.update(cx, |s, cx| s.dismiss(window, cx));
                    run(window, cx);
                }),
        )
}
