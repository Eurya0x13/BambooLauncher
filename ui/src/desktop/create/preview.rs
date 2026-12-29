//! The same draft landscape and step targets are used on both platforms.
use super::*;
use crate::design_system::selection_amount;
use bamboo_ui_widgets::action::steps::Stepper;
use bamboo_ui_widgets::card::choice::Selection;
use gpui_kit::Div;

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

pub(super) fn progress(
    step: Step,
    span: f32,
    position: f32,
    phone: bool,
    cx: &Context<AppShell>,
) -> Div {
    let steps = [Step::Game, Step::Loader, Step::Settings];
    Stepper {
        current: step as usize,
        span,
        position,
        compact: phone,
    }
    .render(
        "create-progress",
        [tr!("版本"), tr!("加载器"), tr!("完成")],
        cx,
        |index, button| {
            let target = steps[index];
            button.on_click(cx.listener(move |view, _, window, cx| {
                view.go_to_create_step(target, window, cx);
            }))
        },
    )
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
        let dark = crate::desktop::home::night(cx);
        let random = matches!(selected, World::Island { .. });
        let island = if random {
            selected
        } else {
            World::Island { seed: 0, biome: 0 }
        };
        let phone = self.appearance.compact;
        let choices =
            std::iter::once(island)
                .chain(World::ALL)
                .enumerate()
                .map(|(index, world)| {
                    let active = selected == world;
                    let amount =
                        selection_amount(("create-scene-fill", index).into(), active, window, cx);
                    let label = island_label(world);
                    let tile = Selection { active, amount }
                        .preview(
                            ("create-scene", index),
                            label,
                            phone,
                            short,
                            cx,
                            move |area, scale| {
                                area.when_else(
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
                                            scale,
                                            shift: 0.,
                                        })
                                    },
                                )
                            },
                        )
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
