//! Item actions share a surface. Only explicit overflow buttons anchor to a control.
use super::*;
use crate::design_system::menu_open_up;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, Animation, AnimationExt as _, Bounds, ElementId, HitboxBehavior, LongPressEvent,
    MouseButton, RenderOnce, TouchPhase, WeakEntity, anchored,
    base::{POPUP_PRIORITY, Popover, PopoverState},
    canvas, deferred, px,
};

type Body = Box<dyn FnOnce(WeakEntity<PopoverState>, &App) -> Div>;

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
            .child(menu_open_up(
                "pointer-menu-enter",
                (self.body)(state.downgrade(), cx),
            ))
            .on_mouse_down_out(move |_, window, cx| {
                state.update(cx, |s, cx| s.dismiss(window, cx))
            });
        let cursor = Bounds::new(*origin.read(cx), Default::default());

        trigger.child(
            deferred(
                anchored()
                    .attach(cursor, Anchor::BottomRight)
                    .offset(point(SPACE_S1, SPACE_S1))
                    .snap_to_window_with_margin(SPACE_S1)
                    .child(content),
            )
            .with_priority(POPUP_PRIORITY),
        )
    }
}

pub(in crate::desktop) fn attach(
    id: impl Into<ElementId>,
    trigger: impl IntoElement + 'static,
    button: MouseButton,
    title: String,
    entries: impl FnOnce(WeakEntity<PopoverState>, &App) -> Vec<Div> + 'static,
) -> AnyElement {
    let body = move |state, cx: &App| {
        let colors = palette(cx);

        column()
            .w(ui_length(px(216.)))
            .gap_0()
            .p(SPACE_S1)
            .bg(colors.surface_raised)
            .shadow(vec![popover_shadow(colors.shadow)])
            .border(STROKE_CONTROL)
            .border_color(colors.border)
            .child(
                TEXT_LABEL.apply(
                    div()
                        .mx(SPACE_S2)
                        .py(SPACE_S2)
                        .border_b(STROKE_DIVIDER)
                        .border_color(colors.border)
                        .text_color(colors.text_muted)
                        .line_clamp(2)
                        .text_ellipsis()
                        .child(title),
                ),
            )
            .children(entries(state, cx))
    };

    if button == MouseButton::Left {
        Popover::new(id)
            .anchor(Anchor::TopRight)
            .offset(SPACE_S1)
            .trigger_with(move |_, _, _| trigger.into_any_element())
            .content(move |_, _, cx| {
                menu_open_up("overflow-menu-enter", body(cx.weak_entity(), cx))
            })
            .into_any_element()
    } else {
        PointerMenu {
            id: id.into(),
            trigger: trigger.into_any_element(),
            body: Box::new(body),
        }
        .into_any_element()
    }
}

pub(in crate::desktop) fn entry(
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
                let remaining = 1. - ((t - delay) / (1. - delay)).clamp(0., 1.);
                let offset = remaining * remaining * remaining;

                content
                    .relative()
                    .left(SPACE_S1 * offset)
                    .opacity(1. - 0.65 * offset)
            },
        );

    column()
        .gap_0()
        .when(destructive, |d| {
            d.child(div().mx(SPACE_S2).h(STROKE_DIVIDER).bg(colors.border))
        })
        .child(
            Button::with_content(("item-action", id), label, content)
                .tile()
                .full_width()
                .padding(SPACE_S2, SPACE_S1)
                .variant(ButtonVariant::Ghost)
                .on_click(move |_, window, cx| {
                    let _ = popup.update(cx, |s, cx| s.dismiss(window, cx));
                    run(window, cx);
                }),
        )
}
