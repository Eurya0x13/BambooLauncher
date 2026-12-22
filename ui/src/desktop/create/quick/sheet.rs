mod inspect;

use super::*;
use crate::design_system::{select_field_on, text_field_on};
use crate::desktop::home::{effects, lift, night, palette, progress, shadow};
use bamboo_ui_home::stage::still;
use gpui_kit::{
    Div, Edges, Hsla, InteractiveElement as _, ObjectFit, PathBuilder, Pixels,
    StatefulInteractiveElement as _, StyledImage as _, base::Dialog, canvas, img,
    linear_color_stop, linear_gradient, point, px,
};

fn bare(id: &'static str, label: &'static str, compact: bool, c: Palette) -> Button {
    Button::animated(id, label, 220, move |f| {
        row()
            .relative()
            .top(px(f.depth))
            .h(px(36.))
            .px(px(if compact { 3. } else { 6. }))
            .text_size(px(if compact { 13. } else { 14. }))
            .bg(c.surface_hover.opacity(f.tint))
            .text_color(c.text.blend(c.accent.opacity(f.tint)))
            .child(label)
    })
}

fn title(world: World) -> &'static str {
    match world {
        World::Spruce => tr!("云杉山谷"),
        World::Frost => tr!("冰封山巅"),
        World::Mesa => tr!("赤砂峡谷"),
        World::Sakura => tr!("樱花溪谷"),
        World::Autumn => tr!("金秋山林"),
    }
}

fn short(world: World) -> &'static str {
    match world {
        World::Spruce => tr!("云杉"),
        World::Frost => tr!("冰封"),
        World::Mesa => tr!("赤砂"),
        World::Sakura => tr!("樱花"),
        World::Autumn => tr!("金秋"),
    }
}

fn drafting_grid(color: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            let width = f32::from(bounds.size.width);
            let height = f32::from(bounds.size.height);
            let mut path = PathBuilder::stroke(px(0.7));

            for (slope, spacing) in [(0.364, 22.), (-0.649, 31.)] {
                let delta = slope * width;
                let mut y = -delta.max(0.);
                while y < height - delta.min(0.) {
                    path.move_to(bounds.origin + point(px(0.), px(y)));
                    path.line_to(bounds.origin + point(px(width), px(y + delta)));
                    y += spacing;
                }
            }

            if let Ok(path) = path.build() {
                window.paint_path(path, color);
            }
        },
    )
    .absolute()
    .inset_0()
    .size_full()
}

impl Composer {
    fn art(&self, compact: bool, height: f32, window: &Window, cx: &Context<AppShell>) -> Div {
        let c = palette(cx);
        let world = self.world;
        let start = self.previous.map(|(_, time)| time);
        let caption = progress(start, 0., 390., window, cx);
        let image_height = (height - if compact { 95. } else { 124. }).max(1.);
        let artwork = |scene, alpha, y: f32| {
            div()
                .absolute()
                .inset_0()
                .top(px(y + 6.))
                .opacity(alpha)
                .child(
                    img(still(scene, night(cx), false))
                        .absolute()
                        .w_full()
                        .h(px(image_height))
                        .object_fit(ObjectFit::Contain),
                )
        };

        let entry = progress(Some(self.opened), 20., 420., window, cx);
        let incoming = progress(start, 0., 420., window, cx);
        let mut model = lift(entry)
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(
                div()
                    .absolute()
                    .left(gpui_kit::relative(0.18))
                    .right(gpui_kit::relative(0.18))
                    .bottom(gpui_kit::relative(0.24))
                    .h(px(15.))
                    .shadow(vec![shadow(c.shadow, 4., 30., 8.)]),
            )
            .child(artwork(world, incoming, (1. - incoming) * 10.));
        if let Some((old, _)) = self.previous {
            let fade = progress(start, 0., 235., window, cx);
            if fade < 1. {
                model = model.child(artwork(old, 1. - fade, fade * 9.));
            }
        }

        let mut arrows = row().gap(px(4.));
        let inspecting = matches!(self.content, Content::Inspect(_));
        if let Content::Inspect(id) = self.content {
            let link = Button::animated("fact-view", tr!("沉浸预览"), 280, move |f| {
                row()
                    .relative()
                    .top(px(f.depth))
                    .text_color(c.accent)
                    .text_size(px(if compact { 12. } else { 13. }))
                    .h(px(38.))
                    .gap(px(8.))
                    .child(tr!("沉浸预览"))
                    .child(effects::glyph(
                        IconName::Maximize,
                        14.,
                        0.,
                        1. + 0.1 * f.hover,
                    ))
            })
            .on_click(cx.listener(move |view, _, window, cx| {
                view.dismiss_composer(window, cx);
                view.select_home_instance(id, cx);
                view.expand_home(true, window, cx);
            }));
            arrows = arrows.child(link);
        } else {
            for (id, label, icon, delta) in [
                ("scene-back", tr!("上一处地景"), IconName::ChevronLeft, -1),
                (
                    "scene-forward",
                    tr!("下一处地景"),
                    IconName::ChevronRight,
                    1,
                ),
            ] {
                let button = Button::animated(id, label, 260, move |f| {
                    row()
                        .size(px(31.))
                        .justify_center()
                        .relative()
                        .top(px(f.depth))
                        .border_1()
                        .bg(c.surface_hover.opacity(f.tint))
                        .text_color(c.text.blend(c.accent.opacity(f.tint)))
                        .border_color(c.text_muted.opacity(0.27 + 0.45 * f.tint))
                        .child(effects::glyph(icon, 16., 0., 1. - f.depth * 0.14))
                })
                .layout_scale(0.86)
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.choose_world(world.step(delta), cx);
                }));

                arrows = arrows.child(button);
            }
        }

        column()
            .gap_0()
            .size_full()
            .relative()
            .overflow_hidden()
            .bg(c.surface)
            .p(px(if compact { 18. } else { 26. }))
            .child(div().absolute().inset_0().bg(linear_gradient(
                157.,
                linear_color_stop(c.accent.opacity(0.03), 0.),
                linear_color_stop(c.accent.opacity(0.105), 1.),
            )))
            .child(drafting_grid(c.text_muted.opacity(0.052)))
            .child(
                row()
                    .gap(px(8.))
                    .text_size(px(13.))
                    .text_color(c.accent)
                    .child(effects::glyph(IconName::Package, 18., 0., 1.))
                    .child(tr!("首页地景"))
                    .child(div().flex_1())
                    .when(!inspecting, |el| {
                        el.child(
                            div()
                                .text_size(px(12.))
                                .text_color(c.text_muted)
                                .child(format!(
                                    "{:02}    /    {:02}",
                                    world.index() + 1,
                                    World::ALL.len()
                                )),
                        )
                    }),
            )
            .child(model)
            .child(
                row()
                    .gap(px(4.))
                    .justify_between()
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .relative()
                            .opacity(caption)
                            .top(px((1. - caption) * 6.))
                            .text_size(px(if compact { 16. } else { 19. }))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title(world)),
                    )
                    .child(arrows),
            )
    }

    fn choices(&self, compact: bool, window: &Window, cx: &Context<AppShell>) -> Div {
        let c = palette(cx);
        let selected = self.world;
        let h = if compact { 62. } else { 85. };
        let thumb = if compact { 36. } else { 51. };
        let current = progress(self.previous.map(|(_, at)| at), 0., 285., window, cx);
        let mut choices = row().gap(px(5.)).w_full();
        for scene in World::ALL {
            let active = scene == selected;
            let amount = if active {
                current
            } else if self.previous.is_some_and(|(old, _)| old == scene) {
                1. - current
            } else {
                0.
            };
            let dark = night(cx);
            let button = Button::animated(
                ("choose-world", scene.index()),
                title(scene),
                380,
                move |f| {
                    let show = amount + f.tint * (1. - amount);
                    column()
                        .w_full()
                        .h(px(h))
                        .gap(px(if compact { 0. } else { 4. }))
                        .items_center()
                        .justify_center()
                        .bg(linear_gradient(
                            180.,
                            linear_color_stop(c.accent.opacity(0.), 0.),
                            linear_color_stop(c.accent.opacity(0.12 * show), 1.),
                        ))
                        .border_b_2()
                        .border_color(c.accent.opacity(amount))
                        .child(div().relative().w_full().flex_none().h(px(thumb)).child(
                            bamboo_ui_home::thumbnail::Thumbnail {
                                id: ("choice-image", scene.index()).into(),
                                world: scene,
                                night: dark,
                                scale: 1. + 0.04 * f.hover - 0.05 * f.depth,
                                shift: -2. * f.hover + f.depth,
                            },
                        ))
                        .child(
                            div()
                                .text_size(px(12.))
                                .line_height(px(16.))
                                .text_color(c.text_muted.blend(c.accent.opacity(show)))
                                .child(short(scene)),
                        )
                },
            )
            .selected_in_content(active)
            .full_width()
            .on_click(cx.listener(move |view, _, _, cx| {
                view.choose_world(scene, cx);
            }));
            choices = choices.child(div().flex_1().min_w_0().child(button));
        }

        column()
            .gap(px(if compact { 1. } else { 5. }))
            .child(TEXT_LABEL.apply(div().child(tr!("选择地景"))))
            .child(choices)
    }

    fn reveal(&self, order: usize, window: &Window, cx: &Context<AppShell>) -> Div {
        let delay = 20. + order as f32 * 21.;
        lift(progress(Some(self.opened), delay, 420., window, cx)).flex_none()
    }
}

impl AppShell {
    fn quick_actions(&self, sheet: &Composer, compact: bool, cx: &Context<Self>) -> Div {
        let create = matches!(sheet.content, Content::Create(_));
        let (key, label, glyph, ready) = if create {
            let ready = self
                .wizard
                .as_ref()
                .is_some_and(|w| w.step == Step::Loader && w.can_advance(&self.game_settings, cx));
            ("sheet-apply", tr!("创建实例"), IconName::Plus, ready)
        } else {
            ("sheet-save", tr!("保存更改"), IconName::Check, true)
        };
        let c = palette(cx);
        let mut actions = row().gap(px(if compact { 4. } else { 9. }));
        if create {
            actions = actions.child(bare("sheet-more", tr!("高级设置"), compact, c).on_click(
                cx.listener(|view, _, window, cx| {
                    view.apply_quick(true, window, cx);
                }),
            ));
        }

        actions
            .flex_none()
            .child(div().flex_1())
            .child(
                bare("sheet-cancel", tr!("取消"), compact, c).on_click(cx.listener(
                    |view, _, window, cx| {
                        view.dismiss_composer(window, cx);
                    },
                )),
            )
            .child(
                effects::action(key, label, glyph, compact, ready, cx).on_click(cx.listener(
                    |view, _, window, cx| {
                        view.apply_quick(false, window, cx);
                    },
                )),
            )
    }

    fn quick_body(
        &self,
        sheet: &Composer,
        compact: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let c = palette(cx);
        let mut body = div()
            .id("sheet-fields")
            .flex()
            .flex_1()
            .min_h_0()
            .flex_col()
            .justify_between()
            .gap(px(if compact { 5. } else { 14. }))
            .p(px(4.))
            .mx(px(-4.))
            .overflow_y_scroll();
        match &sheet.content {
            Content::Inspect(id) => return self.inspection(sheet, *id, compact, window, cx),
            Content::Scene(id) => {
                if let Some(instance) = self.library.instance(*id) {
                    body = body.child(
                        sheet.reveal(1, window, cx).child(
                            column()
                                .gap(px(6.))
                                .child(
                                    div()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_size(px(18.))
                                        .truncate()
                                        .child(instance.name.clone()),
                                )
                                .child(muted(
                                    format!(
                                        "Minecraft {}   /   {}",
                                        instance.version,
                                        instance.loader.label()
                                    ),
                                    cx,
                                )),
                        ),
                    );
                }
            }
            Content::Create(fields) => {
                let name = text_field_on(
                    "quick-name",
                    tr!("实例名称"),
                    &fields.name,
                    fields.error,
                    c.surface_raised,
                    cx,
                );
                body = body.child(sheet.reveal(1, window, cx).child(name));

                let game = select_field_on(
                    "quick-version",
                    tr!("游戏版本"),
                    tr!("加载中…"),
                    &fields.version,
                    c.surface_raised,
                    cx,
                );
                let loader = select_field_on(
                    "quick-loader",
                    tr!("加载器"),
                    tr!("原版"),
                    &fields.loader,
                    c.surface_raised,
                    cx,
                );
                let mut selects = row()
                    .gap(px(14.))
                    .child(div().flex_1().min_w_0().child(game))
                    .child(div().flex_1().min_w_0().child(loader));
                let retry = matches!(self.game_versions, VersionCatalog::Failed(_))
                    || fields.catalog.is_some()
                        && self.wizard.as_ref().is_none_or(|w| w.game.is_none());
                #[cfg(target_os = "android")]
                let retry = retry || self.wizard.as_ref().is_some_and(|w| w.java_error.is_some());
                if retry {
                    selects = selects.child(
                        Button::labeled_icon("quick-retry", tr!("重试"), IconName::RefreshCw)
                            .variant(ButtonVariant::Ghost)
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.load_game_versions(cx);
                                view.load_required_java(window, cx);
                            })),
                    );
                }

                body = body.child(sheet.reveal(2, window, cx).child(selects));
            }
        }

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(px(if compact { 5. } else { 21. }))
            .child(
                body.child(
                    sheet
                        .reveal(3, window, cx)
                        .child(sheet.choices(compact, window, cx)),
                ),
            )
            .child(
                sheet
                    .reveal(4, window, cx)
                    .child(self.quick_actions(sheet, compact, cx)),
            )
    }

    pub(in crate::desktop) fn home_dialog(
        &self,
        window: &Window,
        safe: Edges<Pixels>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let sheet = self.home.composer.as_ref()?;
        let creating = matches!(sheet.content, Content::Create(_));
        let inspecting = matches!(sheet.content, Content::Inspect(_));
        let title = match sheet.content {
            Content::Create(_) => tr!("新建实例"),
            Content::Scene(_) => tr!("更换地景"),
            Content::Inspect(_) => tr!("实例详情"),
        };
        let c = palette(cx);
        let s = self.appearance.ui_scale();
        let viewport = window.viewport_size();
        let width = f32::from(viewport.width - 2. * safe.left.max(safe.right)) - 30.;
        let height = f32::from(viewport.height - 2. * safe.bottom.max(safe.top)) - 16.;
        let compact = height / s < 460. || width / s < 680.;
        let stacked = width / s < 600. && height / s > 455.;
        let illustrated = stacked || width / s >= 600.;
        let w = width.min(if stacked { 448. } else { 792. } * s).max(1.);
        let standard = if creating {
            465.
        } else if inspecting {
            412.
        } else {
            368.
        };
        let h = if stacked {
            standard + 142.
        } else if compact {
            if creating { 323. } else { 290. }
        } else {
            standard
        };
        let h = (s * h).min(height).max(1.);
        let pad = if compact { 16. } else { 32. } * s;
        let t = progress(Some(sheet.opened), 0., 355., window, cx);
        let gap = if compact { 1. } else { 17. };
        let action = Button::animated("quick-dismiss", tr!("关闭"), 330, move |f| {
            row()
                .size(px(32.))
                .justify_center()
                .bg(c.surface_hover.opacity(f.tint))
                .text_color(c.text.blend(c.accent.opacity(f.tint)))
                .child(effects::glyph(
                    IconName::X,
                    19.,
                    90. * f.hover,
                    1. - f.depth * 0.14,
                ))
        })
        .layout_scale(0.89)
        .on_click(cx.listener(|view, _, window, cx| {
            view.dismiss_composer(window, cx);
        }));

        let panel = column()
            .gap(px(gap))
            .flex_1()
            .min_h_0()
            .h_full()
            .px(px(pad))
            .py(px(if compact { 9. } else { 28. } * s))
            .child(
                row()
                    .flex_none()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(if compact { 19. } else { 23. } * s))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(action),
            )
            .child(self.quick_body(sheet, compact, window, cx));

        let art_height = if stacked { (h * 0.34).min(196. * s) } else { h };
        let modal = div()
            .id("home-composer")
            .occlude()
            .relative()
            .flex()
            .when(stacked, |el| el.flex_col())
            .w(px(w * (0.985 + t * 0.015)))
            .h(px(h * (0.985 + t * 0.015)))
            .top(px(12. * (1. - t)))
            .opacity(0.06 + 0.94 * t)
            .bg(c.surface_raised)
            .shadow(effects::panel_shadow(cx))
            .when(illustrated, |el| {
                el.child(
                    div()
                        .flex_none()
                        .when_else(
                            stacked,
                            |e| e.w_full().h(px(art_height)),
                            |e| e.h_full().w(gpui_kit::relative(0.42)),
                        )
                        .child(sheet.art(compact, art_height, window, cx)),
                )
            })
            .child(panel);

        let dialog = Dialog::new(cx)
            .accessibility_label(title)
            .focus_handle(sheet.focus.clone())
            .close_on_backdrop_press(true)
            .on_ok(|_, _, cx| {
                cx.propagate();
                false
            })
            .on_close(cx.listener(|view, _, window, cx| {
                view.dismiss_composer(window, cx);
            }))
            .backdrop(
                div()
                    .size_full()
                    .occlude()
                    .bg(c.text.blend(c.accent.opacity(0.22)).opacity(0.38))
                    .opacity(t),
            )
            .popup(TEXT_BODY.apply(modal));
        Some(dialog.into_any_element())
    }
}
