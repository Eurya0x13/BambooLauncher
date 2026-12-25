//! The same draft landscape and step targets are used on both platforms.
use super::*;
use crate::design_system::selection_amount;
use gpui_kit::{Div, px};

fn island_label(world: World) -> &'static str {
    match world {
        World::Spruce => tr!("云杉"),
        World::Frost => tr!("冰封"),
        World::Mesa => tr!("赤砂"),
        World::Sakura => tr!("樱花"),
        World::Autumn => tr!("金秋"),
        World::Island { .. } => tr!("随机"),
    }
}

// GPUI's blend retains the base alpha until the final sample.
pub(super) fn selection_fill(
    base: gpui_kit::Hsla,
    selected: gpui_kit::Hsla,
    t: f32,
) -> gpui_kit::Hsla {
    base.blend(selected.alpha(t))
        .alpha(base.a + (selected.a - base.a) * t)
}

pub(super) fn progress(step: Step, span: f32, position: f32, cx: &Context<AppShell>) -> Div {
    let c = palette(cx);
    let track = c.canvas.blend(c.accent.opacity(0.20));
    let steps = [
        (Step::Game, tr!("版本")),
        (Step::Loader, tr!("加载器")),
        (Step::Settings, tr!("完成")),
    ];
    let phone = cfg!(target_os = "android");
    let slot = px((span / 3.).min(if phone { 80. } else { 90. }));
    let track_width = if phone { span } else { span.min(560.) };
    let distance = (px(track_width) - slot) * 0.5 * position;
    let radius = if phone { 7.5 } else { 13. };
    let dot_size = if phone { 6. } else { 10. };
    let line = div()
        .absolute()
        .left(ui_length(slot * 0.5))
        .right(ui_length(slot * 0.5))
        .top(ui_length(px(if phone { 13. } else { 19. })))
        .h(ui_length(if phone { STROKE_DIVIDER } else { STROKE_FOCUS }))
        .bg(track)
        .child(div().h_full().w(ui_length(distance)).bg(c.accent));

    // The moving marker is painted above the line but owns no pointer handlers.
    let marker = div()
        .absolute()
        .left(ui_length(slot * 0.5 + distance - px(radius)))
        .top(ui_length(px(if phone { 6.5 } else { 7. })))
        .flex()
        .items_center()
        .justify_center()
        .size(ui_length(px(radius * 2.)))
        .rounded_full()
        .bg(c.surface_selected)
        .child(
            div()
                .size(ui_length(px(dot_size)))
                .rounded_full()
                .bg(c.accent),
        );

    div()
        .relative()
        .size_full()
        .flex()
        .justify_between()
        .items_start()
        .child(line)
        .children(
            steps
                .into_iter()
                .enumerate()
                .map(|(index, (target, label))| {
                    let current = target == step;
                    let done = index < step as usize;
                    let intensity = (1. - (position - index as f32).abs()).max(0.);
                    let ink = c.text_muted.blend(c.accent.opacity(intensity));
                    let fill = if position >= index as f32 {
                        c.accent
                    } else {
                        track
                    };
                    Button::animated(("create-progress", index), label, 150, move |f| {
                        let dot = div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(ui_length(ICON_MEDIUM))
                            .rounded_full()
                            .bg(c.canvas.blend(c.surface_selected.opacity(f.hover)))
                            .child(div().size(ui_length(px(dot_size))).rounded_full().bg(fill));

                        div()
                            .w(ui_length(slot))
                            .h(ui_length(if phone {
                                CONTROL_ANDROID_MIN_TARGET_DP
                            } else {
                                METRIC_ACCOUNT_TILE
                            }))
                            .flex()
                            .flex_col()
                            .items_center()
                            .text_size(ui_length(TEXT_BODY.size))
                            .line_height(ui_length(TEXT_BODY.line_height))
                            .text_color(ink.blend(c.accent.opacity(f.tint)))
                            .when(current, |el| el.font_weight(FontWeight::SEMIBOLD))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .h(ui_length(if phone {
                                        METRIC_SECTION_LABEL
                                    } else {
                                        METRIC_SECTION_HEADER
                                    }))
                                    .child(dot),
                            )
                            .child(label)
                    })
                    .selected_in_content(current)
                    .focus_curve(Curve::Control)
                    .state(ButtonState::disabled_if(!current && !done))
                    .on_click(cx.listener(move |view, _, window, cx| {
                        if done {
                            view.go_to_create_step(target, window, cx);
                        }
                    }))
                }),
        )
        .child(marker)
}

impl AppShell {
    pub(super) fn choose_landscape(&mut self, choice: Option<World>, cx: &mut Context<Self>) {
        let world = choice.unwrap_or_else(|| self.draft_island());
        if let Some(wizard) = &mut self.wizard {
            wizard.home_scene = Some(world.key());
            cx.notify();
        }
    }

    pub(super) fn scene_tiles(
        &self,
        selected: World,
        short: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let c = palette(cx);
        let dark = crate::desktop::home::night(cx);
        let random = matches!(selected, World::Island { .. });
        let island = if random {
            selected
        } else {
            World::Island { seed: 0, biome: 0 }
        };
        let phone = cfg!(target_os = "android");
        let choices =
            std::iter::once(island)
                .chain(World::ALL)
                .enumerate()
                .map(|(index, world)| {
                    let active = selected == world;
                    let amount =
                        selection_amount(("create-scene-fill", index).into(), active, window, cx);
                    let label = island_label(world);
                    let tile = Button::animated(("create-scene", index), label, 220, move |f| {
                        let ink = c.text_muted.blend(c.on_selected.opacity(amount));
                        let fill = selection_fill(
                            c.surface_hover.opacity(f.hover),
                            c.surface_selected,
                            amount,
                        );

                        column()
                            .relative()
                            .top(gpui_kit::px(f.depth))
                            .w_full()
                            .items_center()
                            .gap(if phone { SPACE_S0 } else { SPACE_S1 })
                            .py(if phone {
                                SPACE_MICRO
                            } else if short {
                                SPACE_S1
                            } else {
                                SPACE_S2
                            })
                            .bg(fill)
                            .g2(Curve::Control)
                            .child(
                                div()
                                    .relative()
                                    .w_full()
                                    .h(ui_length(if phone {
                                        METRIC_LIST_DENSE
                                    } else if short {
                                        METRIC_WIZARD_PROGRESS_SHORT
                                    } else {
                                        METRIC_WIZARD_PROGRESS
                                    }))
                                    .when_else(
                                        phone && index == 0,
                                        |el| {
                                            el.flex().items_center().justify_center().child(
                                                crate::design_system::sized_icon(
                                                    IconName::Shuffle,
                                                    ICON_LARGE,
                                                ),
                                            )
                                        },
                                        |el| {
                                            el.child(Thumbnail {
                                                card_shadow: false,
                                                id: ("create-scene-image", index).into(),
                                                world,
                                                night: dark,
                                                scale: 1.
                                                    + 0.04 * f.hover
                                                    + 0.1 * amount * (1. - amount),
                                                shift: 0.,
                                            })
                                        },
                                    ),
                            )
                            .child(
                                TEXT_CAPTION.apply(div().truncate().text_color(ink).child(label)),
                            )
                    })
                    .full_width()
                    .focus_curve(Curve::Control)
                    .selected_in_content(active)
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.choose_landscape((index != 0).then_some(world), cx);
                    }));

                    div().flex_1().min_w_0().child(tile)
                });

        row()
            .w_full()
            .pt(if short { SPACE_S1 } else { SPACE_S6 })
            .gap(if phone { SPACE_S1 } else { SPACE_S2 })
            .children(choices)
    }
}
