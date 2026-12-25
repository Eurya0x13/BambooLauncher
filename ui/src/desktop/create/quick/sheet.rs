use super::*;
use crate::design_system::SheetFields;
use crate::design_system::{Continuous, Curve};
use crate::desktop::home::{effects, lift, night, palette, progress, scene_name, shadow};
use bamboo_ui_home::thumbnail::Thumbnail;
use gpui_kit::{
    Div, Edges, Hsla, InteractiveElement as _, PathBuilder, Pixels,
    StatefulInteractiveElement as _, base::Dialog, canvas, linear_color_stop, linear_gradient,
    point, px,
};

fn bare(id: &'static str, label: &'static str, compact: bool, c: Palette) -> Button {
    Button::animated(id, label, 220, move |f| {
        row()
            .relative()
            .top(px(f.depth))
            .h(BUTTON_MEDIUM)
            .px(if compact { SPACE_S1 } else { SPACE_TIGHT })
            .text_size(if compact {
                TEXT_LABEL.size
            } else {
                TEXT_BODY.size
            })
            .bg(c.surface_hover.opacity(f.tint))
            .g2(Curve::Control)
            .text_color(c.text.blend(c.accent.opacity(f.tint)))
            .child(label)
    })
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
    fn art(&self, stacked: bool, compact: bool, window: &Window, cx: &Context<AppShell>) -> Div {
        let c = palette(cx);
        let world = self.world;
        let entry = progress(Some(self.opened), 20., 420., window, cx);
        let model = lift(entry)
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
                    .h(METRIC_QUICK_SHADOW)
                    .shadow(vec![shadow(c.shadow, 4., 30., 8.)]),
            )
            .child(div().absolute().inset_0().child(Thumbnail {
                card_shadow: false,
                id: "draft-current".into(),
                world,
                night: night(cx),
                scale: 1.,
                shift: 0.,
            }));

        column()
            .gap_0()
            .size_full()
            .relative()
            .overflow_hidden()
            .bg(c.surface)
            .g2(if stacked {
                Curve::FloatingTop
            } else {
                Curve::FloatingLeft
            })
            .p(if compact { SPACE_S4 } else { SPACE_S6 })
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .bg(linear_gradient(
                        157.,
                        linear_color_stop(c.accent.opacity(0.03), 0.),
                        linear_color_stop(c.accent.opacity(0.105), 1.),
                    ))
                    .g2(if stacked {
                        Curve::FloatingTop
                    } else {
                        Curve::FloatingLeft
                    }),
            )
            .child(drafting_grid(c.text_muted.opacity(0.052)))
            .child(
                row()
                    .gap(SPACE_S2)
                    .text_size(TEXT_LABEL.size)
                    .text_color(c.accent)
                    .child(effects::glyph(IconName::Package, 18., 0., 1.))
                    .child(tr!("实例地景")),
            )
            .child(model)
            .child(
                row()
                    .gap(SPACE_S1)
                    .justify_between()
                    .flex_wrap()
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(if compact { TEXT_H3.size } else { TEXT_H2.size })
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(scene_name(world)),
                    )
                    .child(
                        div()
                            .text_size(TEXT_CAPTION.size)
                            .text_color(c.text_muted)
                            .child(self.description()),
                    ),
            )
    }

    fn landscape_panel(
        &self,
        image: &Option<Arc<gpui_kit::RenderImage>>,
        cx: &Context<AppShell>,
    ) -> Div {
        let c = palette(cx);
        let scene = self.world;
        let dark = night(cx);
        let art = if let Some(image) = image {
            bamboo_ui_home::thumbnail::fitted(image.clone()).into_any_element()
        } else {
            Thumbnail {
                id: "inspect-poster".into(),
                world: scene,
                night: dark,
                card_shadow: false,
                scale: 1.,
                shift: 0.,
            }
            .into_any_element()
        };

        column()
            .flex_1()
            .min_h_0()
            .gap(SPACE_S3)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .bg(c.accent.opacity(0.06))
                    .when(cfg!(target_os = "android"), |el| el.g2(Curve::Panel))
                    .child(drafting_grid(c.text_muted.opacity(0.055)))
                    .child(div().absolute().inset(SPACE_S3).child(art)),
            )
            .child(
                row()
                    .justify_between()
                    .flex_wrap()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(scene_name(scene)),
                    )
                    .child(muted(self.description(), cx)),
            )
    }

    fn description(&self) -> String {
        match self.world {
            World::Island { seed, .. } => tr_format!("种子 {}", seed),
            _ => tr!("经典地景").to_owned(),
        }
    }

    fn reveal(&self, order: usize, window: &Window, cx: &Context<AppShell>) -> Div {
        let delay = 20. + order as f32 * 21.;
        lift(progress(Some(self.opened), delay, 420., window, cx)).flex_none()
    }
}

impl AppShell {
    fn rename_actions(&self, id: ItemId, compact: bool, cx: &Context<Self>) -> Div {
        let (label, glyph, ready) = if self.detail.saving.contains_key(&id) {
            (tr!("正在保存名称…"), IconName::Save, false)
        } else {
            (tr!("保存更改"), IconName::Check, !self.instance_busy(id))
        };
        let c = palette(cx);
        row()
            .gap(if compact { SPACE_S1 } else { SPACE_S2 })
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
                effects::action("sheet-save", label, glyph, compact, ready, cx).on_click(
                    cx.listener(|view, _, window, cx| {
                        view.submit_rename(window, cx);
                    }),
                ),
            )
    }

    fn quick_body(
        &self,
        sheet: &Composer,
        compact: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let (id, name, error) = match &sheet.content {
            Content::Landscape { image, .. } => return sheet.landscape_panel(image, cx),
            Content::Edit { id, name, error } => (*id, name, *error),
        };
        let c = palette(cx);
        let inputs = SheetFields {
            compact,
            background: c.surface_raised,
        };
        let mut body = div()
            .id("sheet-fields")
            .flex()
            .flex_1()
            .min_h_0()
            .flex_col()
            .justify_between()
            .gap(if compact { SPACE_S1 } else { SPACE_S4 })
            .p(SPACE_S1)
            .mx(-SPACE_S1)
            .overflow_y_scroll();
        let input = inputs.text("quick-name", tr!("实例名称"), name, error, cx);
        body = body.child(sheet.reveal(1, window, cx).child(input));
        if let Some(item) = self.library.instance(id) {
            let field = |label, value: String| {
                column()
                    .flex_1()
                    .min_w_0()
                    .gap(SPACE_TIGHT)
                    .child(TEXT_LABEL.apply(div().child(label)))
                    .child(div().truncate().child(value))
            };
            body = body.child(
                sheet.reveal(2, window, cx).child(
                    row()
                        .gap(SPACE_S4)
                        .child(field(tr!("游戏版本"), item.version.clone()))
                        .child(field(tr!("加载器"), item.loader.label().to_string())),
                ),
            );
        }

        let landscape = column()
            .gap(SPACE_S2)
            .child(TEXT_LABEL.apply(div().child(tr!("实例地景"))))
            .child(muted(tr!("地景已随实例固定。"), cx));

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(if compact { SPACE_S1 } else { SPACE_S5 })
            .child(body.child(sheet.reveal(3, window, cx).child(landscape)))
            .child(
                sheet
                    .reveal(4, window, cx)
                    .child(self.rename_actions(id, compact, cx)),
            )
    }

    pub(in crate::desktop) fn home_dialog(
        &self,
        window: &Window,
        safe: Edges<Pixels>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let sheet = self.home.composer.as_ref()?;
        let landscape = matches!(sheet.content, Content::Landscape { .. });
        let (title, standard) = match sheet.content {
            // Reserve one validation line without shifting the save button during typing.
            Content::Edit { .. } => {
                let height = if cfg!(target_os = "android") {
                    368.
                } else {
                    396.
                };
                (tr!("编辑实例"), height)
            }
            Content::Landscape { .. } => (tr!("查看地景"), 622.),
        };
        let c = palette(cx);
        let s = self.appearance.ui_scale();
        let viewport = window.viewport_size();
        let width = f32::from(viewport.width - 2. * safe.left.max(safe.right)) - 30.;
        let height = f32::from(viewport.height - 2. * safe.bottom.max(safe.top)) - 16.;
        let compact = height / s < 460. || width / s < 680.;
        let stacked = !landscape && width / s < 600. && height / s > 455.;
        let illustrated = !landscape && (stacked || width / s >= 600.);
        let w = width
            .min(
                if landscape {
                    590.
                } else if stacked {
                    448.
                } else {
                    792.
                } * s,
            )
            .max(1.);
        let h = if landscape {
            standard
        } else if stacked {
            standard + 142.
        } else if compact {
            300.
        } else {
            standard
        };
        let h = (s * h).min(height).max(1.);
        let pad = if compact { 16. } else { 32. } * s;
        let t = progress(Some(sheet.opened), 0., 355., window, cx);
        let gap = if compact { 1. } else { 17. };
        let action = Button::animated("quick-dismiss", tr!("关闭"), 330, move |f| {
            row()
                .size(BUTTON_SMALL)
                .justify_center()
                .bg(c.surface_hover.opacity(f.tint))
                .g2(Curve::Control)
                .text_color(c.text.blend(c.accent.opacity(f.tint)))
                .child(effects::glyph(
                    IconName::X,
                    19.,
                    90. * f.icon_hover,
                    f.icon_scale(),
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
            .py((if compact { SPACE_S2 } else { SPACE_S7 }) * s)
            .child(
                row()
                    .flex_none()
                    .justify_between()
                    .child(
                        div()
                            .text_size((if compact { TEXT_H2.size } else { TEXT_H1.size }) * s)
                            .font_weight(FontWeight::SEMIBOLD)
                            .min_w_0()
                            .truncate()
                            .child(match sheet.content {
                                Content::Landscape { id, .. } => self
                                    .library
                                    .instance(id)
                                    .map(|item| item.name.clone())
                                    .unwrap_or_else(|| title.to_owned()),
                                _ => title.to_owned(),
                            }),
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
            .g2(Curve::Floating)
            .rounded(crate::design_system::tokens::RADIUS_FLOATING)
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
                        .child(sheet.art(stacked, compact, window, cx)),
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
            .backdrop(div().size_full().occlude().bg(c.scrim).opacity(t))
            .popup(TEXT_BODY.apply(modal));
        Some(dialog.into_any_element())
    }
}
