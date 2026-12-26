//! Instance creation keeps the island in place while the right pane changes.
use super::*;
use crate::design_system::sized_icon;
use crate::desktop::home::scene_name;
use bamboo_ui_home::layout::Layout;
use gpui_kit::component::input::Input;
use gpui_kit::{Div, Focusable, px};
use std::{cell::Cell, time::Instant};
use transition::{Frame, Transition};

impl AppShell {
    /// Where one step back leads. A loader change has its own page heading instead.
    pub(in crate::desktop) fn create_parent(&self) -> Option<&'static str> {
        let wizard = self
            .wizard
            .as_ref()
            .filter(|wizard| wizard.loader_change.is_none())?;

        Some(match wizard.step {
            Step::Game => self.create_origin.title(),
            Step::Loader => tr!("版本"),
            Step::Settings if wizard.editing_settings => tr!("确认实例"),
            Step::Settings => tr!("加载器"),
        })
    }

    pub(in crate::desktop) fn create_page(
        &self,
        window: &mut Window,
        layout: Layout,
        cx: &mut Context<Self>,
    ) -> PageScaffold {
        let page = PageScaffold::new("create-page", "", px(0.));
        let Some(wizard) = &self.wizard else {
            return page;
        };
        if let Some(change) = &wizard.loader_change {
            return self.loader_change_page(wizard, change, window, cx);
        }

        let step = wizard.step as usize as f32;
        let edit = wizard.editing_settings;
        let now = Instant::now();
        let state =
            window.use_keyed_state(("create-motion", wizard.query.entity_id()), cx, |_, _| {
                Cell::new(Transition::new(step, edit, now))
            });
        let state = state.read(cx);
        let mut transition = state.get();
        let frame = transition.update(step, edit, now, cx.reduce_motion());
        state.set(transition);
        if frame.moving {
            window.request_animation_frame();
        }

        let parent = self.create_parent().unwrap_or_default();
        let phone = cfg!(target_os = "android");
        let back = if phone {
            let c = palette(cx);
            Button::animated(
                "create-back",
                tr_format!("返回{}", parent),
                180,
                move |f| {
                    row()
                        .gap(SPACE_S1)
                        .h(ui_length(METRIC_SECTION_HEADER))
                        .relative()
                        .top(px(f.depth))
                        .px(ui_length(SPACE_S3))
                        .text_size(ui_length(TEXT_H3.size))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(c.text)
                        .bg(c.state_layer(c.floating_surface(), f.hover, f.depth))
                        .g2(Curve::Control)
                        .child(sized_icon(IconName::ArrowLeft, ICON_COMPACT))
                        .child(parent)
                },
            )
            .focus_inside(Curve::Control)
        } else {
            Button::back("create-back", parent)
        }
        .on_click(cx.listener(|view, _, window, cx| view.step_back_create(window, cx)));
        // The phone bar carries this action when it has room for a label.
        let back = (!self.bar_names_page()).then_some(back);

        let s = layout.scale;
        let span = (layout.width - 2. * layout.inset) / s;
        let available = (layout.height - layout.header) / s;
        let spare = ((available - 520.) / 300.).clamp(0., 1.);
        let top = px(4. + 8. * spare);
        let bottom = px(4. + 17. * spare);
        let gutter = if phone {
            0.
        } else {
            (span * 0.03).clamp(8., 40.)
        };
        let width = (span - 2. * gutter).min(1440.);
        // Keep a complete label under each step, even in a scaled window.
        let single = width < if phone { 540. } else { 620. };
        let landscape = phone && !single;
        let gap = if single {
            0.
        } else if phone {
            (width * 0.04).min(40.)
        } else {
            (width * 0.055).min(72.)
        };
        let right = if single {
            width
        } else if phone {
            // The island is about as wide as the body is tall. The choices take the rest.
            let island = ((available - 76.) * 1.08).clamp(width * 0.3, width * 0.42);
            (width - gap - island).max(322.)
        } else {
            (width * 0.4375).max(430.).min(width * 0.63)
        };
        let left = width - gap - right;
        let world = World::for_instance(wizard.home_scene.as_deref(), None);
        let short = available < 380.;
        let foot = px(if phone || short && single {
            52.
        } else if short {
            62.
        } else {
            68.
        }) * s;
        let inset = px(if phone || short { 4. } else { 8. + spare * 26. }) * s;
        let baseline = inset * 2.;
        let header = if landscape {
            SPACE_S3
        } else {
            top + bottom + BUTTON_MEDIUM + SPACE_S3
        };
        let body = (px(available * s) - header * s - foot - inset - baseline).max(px(90.));

        let pane = match wizard.step {
            Step::Game | Step::Loader => self.create_choices(wizard, body, right, window, cx),
            Step::Settings => {
                let room = f32::from(body) / s;
                self.create_review(wizard, world, right, room, window, cx)
            }
        };
        // The incoming pane owns input from the very first frame.
        let pane = pane.when(frame.moving, |pane| {
            pane.relative()
                .left(ui_length(px(
                    if phone { 28. } else { gutter.min(22.) } * frame.x
                )))
                .top(inset.min(px(14. * s)) * frame.y)
                .opacity(1. - if phone { 0.6 } else { 0.38 } * frame.remaining)
        });
        let art = |back: Option<Button>| {
            column()
                .relative()
                .w(px(left * s))
                .items_center()
                .gap(inset)
                .child(
                    div()
                        .w_full()
                        .h(body)
                        .child(island::artwork(world, wizard.step, body, cx)),
                )
                .child(
                    div()
                        .w_full()
                        .when(!phone, |el| el.max_w(METRIC_FADE_LAUNCH_SIDE * s))
                        .h(foot)
                        .child(preview::progress(wizard.step, left, frame.position, cx)),
                )
                .children(back.map(|button| div().absolute().top_0().left_0().child(button)))
        };
        let options = column()
            .w(px(right * s))
            .gap(inset)
            .child(div().w_full().h(body).child(pane))
            .child(
                div()
                    .w_full()
                    .h(foot)
                    .child(self.create_actions(wizard, right, short, frame, cx)),
            );

        let page = if single {
            let side = BUTTON_MEDIUM * s;
            page.actions(
                row()
                    .gap(SPACE_S3)
                    .child(
                        div()
                            .w(side)
                            .child(island::artwork(world, wizard.step, side, cx)),
                    )
                    .child(format!("{} / 3", wizard.step as usize + 1)),
            )
        } else {
            page
        };
        let (page, back) = if landscape {
            (page.headerless(), back)
        } else {
            (page.header_padding(top, bottom).title_companion(back), None)
        };
        page.fixed_body().body(
            row()
                .id("create-stage")
                .track_focus(&wizard.step_focus)
                .size_full()
                .justify_center()
                .gap(px(gap * s))
                .pb(baseline)
                .when(!single, |row| row.child(art(back)))
                .child(options),
        )
    }

    fn create_actions(
        &self,
        wizard: &Wizard,
        width: f32,
        short: bool,
        frame: Frame,
        cx: &Context<Self>,
    ) -> Div {
        let c = palette(cx);
        let editing = wizard.editing_settings;
        let step = wizard.step;
        let label = match step {
            Step::Game => tr!("选择加载器"),
            Step::Loader => tr!("看看成品"),
            Step::Settings if editing => tr!("完成"),
            Step::Settings => tr!("创建实例"),
        };
        let ready = editing || wizard.can_advance(&self.game_settings, cx);
        let phone = cfg!(target_os = "android");
        let compact = phone || short || width < 400.;
        let radius = if phone {
            Curve::Control
        } else {
            if compact {
                Curve::Control
            } else {
                Curve::Panel
            }
        };
        let action = Button::animated("create-action", label, 160, move |f| {
            let (fill, ink) = if ready {
                let rest = c.accent.blend(c.accent_hover.opacity(f.hover));
                let press = if phone { f.depth.clamp(0., 1.) } else { 0. };
                (rest.blend(c.accent_pressed.opacity(press)), c.on_accent)
            } else {
                (c.surface_disabled, c.text_disabled)
            };

            row()
                .relative()
                .top(px(f.depth))
                .gap(SPACE_S2)
                .px(ui_length(if compact { SPACE_S4 } else { SPACE_S8 }))
                .when(phone, |el| {
                    el.min_w(ui_length(METRIC_WIZARD_ACTION)).justify_center()
                })
                .h(ui_length(if phone {
                    CONTROL_ANDROID_MIN_TARGET_DP
                } else if compact {
                    METRIC_MENU_ROW
                } else {
                    METRIC_WIZARD_ACTION_TALL
                }))
                .bg(fill)
                .g2(radius)
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(ui_length(TEXT_CARD_TITLE.size))
                .text_color(ink)
                .child(
                    div()
                        .relative()
                        .top(ui_length(px(5. * (frame.x + frame.y))))
                        .opacity(1. - 0.24 * frame.remaining)
                        .child(label),
                )
                .when(step != Step::Settings, |el| {
                    el.child(
                        div()
                            .relative()
                            .left(px(3. * f.hover))
                            .child(sized_icon(IconName::ArrowRight, ICON_MEDIUM)),
                    )
                })
        })
        .state(ButtonState::disabled_if(!ready))
        .focus_curve(radius)
        .on_click(cx.listener(move |view, _, window, cx| {
            if editing {
                view.step_back_create(window, cx);
            } else if let Some(next) = step.next() {
                view.go_to_create_step(next, window, cx);
            } else {
                view.submit_create(window, cx);
            }
        }));

        let mut note = div()
            .flex_1()
            .min_w_0()
            .text_color(c.text_muted)
            .when(phone, |el| el.truncate());
        match step {
            Step::Game => {
                note = note.child(tr!("选好版本，搭起岛屿的地基"));
            }
            Step::Loader => {
                if let Some(hint) = selection_hint(wizard) {
                    note = note.child(hint);
                } else if let Some(game) = &wizard.game
                    && phone
                {
                    // The page already has a back action. Only confirm the chosen version.
                    note = note.child(format!("Minecraft {}", game.id));
                } else if let Some(game) = &wizard.game {
                    let version =
                        Button::labeled_icon("back-game", game.id.clone(), IconName::ArrowLeft)
                            .tile()
                            .variant(ButtonVariant::AccentGhost)
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.go_to_create_step(Step::Game, window, cx);
                            }));
                    note = note.child(version);
                }
            }
            Step::Settings => {
                if let Some(form) = &wizard.form {
                    if let Some(error) = form.game.error(&self.game_settings, cx) {
                        note = note.text_color(c.danger).child(error);
                    } else if !editing {
                        note = note.child(if ready {
                            tr!("一切就绪")
                        } else {
                            tr!("输入实例名称")
                        });
                    }
                }
            }
        }

        #[cfg(target_os = "android")]
        if step == Step::Settings && !editing {
            if let Some(error) = &wizard.java_error {
                note = row()
                    .min_w_0()
                    .flex_1()
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_color(c.danger)
                            .child(error.clone()),
                    )
                    .child(
                        Button::new("retry-version-profile", tr!("重试"))
                            .variant(ButtonVariant::AccentGhost)
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.load_required_java(window, cx);
                            })),
                    );
            } else if wizard.java_request.is_some() {
                note = muted(tr!("正在检查版本兼容性"), cx).min_w_0().truncate();
            }
        }

        row()
            .size_full()
            .justify_between()
            .child(note.opacity(1. - 0.32 * frame.remaining))
            .child(action)
    }

    fn create_review(
        &self,
        wizard: &Wizard,
        world: World,
        width: f32,
        room: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let Some((form, game)) = wizard.form.as_ref().zip(wizard.game.as_ref()) else {
            return div();
        };
        let c = palette(cx);
        if wizard.editing_settings {
            return div().size_full().child(
                div()
                    .id("create-options")
                    .size_full()
                    .overflow_y_scroll()
                    .child(form.game.instance_panel(
                        &self.game_settings,
                        self.appearance.workspace_surface(cx),
                        cx,
                    )),
            );
        }

        // Keep all six scene choices above the action on short, scaled windows.
        let phone = cfg!(target_os = "android");
        let short = room < 450.;
        let compact = width < 490. || room < 490.;
        // The input keeps a fixed line height, so larger phone text would sit too high.
        let field_size = if phone {
            f32::from(TEXT_CARD_TITLE.size)
        } else {
            (width * 0.082).clamp(25., if short { 28. } else { 46. })
        };
        let (input_height, name_height) = if phone {
            (40., 40.)
        } else {
            (field_size * 1.38, field_size * 1.48)
        };
        let row_height = if short {
            ((room - 124.) / 5.).clamp(38., 50.)
        } else if compact {
            50.
        } else {
            60.
        };
        let label = tr!("实例名称，点击可修改");
        let focused = form.name.focus_handle(cx).is_focused(window);
        let name = Input::new(&form.name)
            .id("create-name")
            .accessibility_id("create-name")
            .aria_label(tr!("实例名称"))
            .appearance(false)
            .w_full()
            .h(ui_length(px(input_height)))
            .p_0()
            .px(ui_length(if phone { SPACE_COMPACT } else { SPACE_S0 }))
            .border_0()
            .text_color(c.text)
            .text_size(ui_length(px(field_size)))
            .font_weight(FontWeight::SEMIBOLD);

        let line = |title: &'static str, value: String, action: Button| {
            row()
                .w_full()
                .h(ui_length(px(row_height)))
                .gap(SPACE_S1)
                .border_b(STROKE_DIVIDER)
                .border_color(c.border)
                .child(muted(title, cx).w(ui_length(METRIC_WIZARD_LABEL)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(ui_length(TEXT_H3.size))
                        .truncate()
                        .child(value),
                )
                .child(
                    action
                        .tile()
                        .padding(SPACE_S0, SPACE_S1)
                        .variant(ButtonVariant::AccentGhost),
                )
        };
        let mode = if form.game.values(cx) == Default::default() {
            tr!("跟随全局")
        } else {
            tr!("已自定义")
        };

        let field =
            |id: gpui_kit::ElementId, title: &'static str, value: &str, label: &'static str| {
                if !phone {
                    return Button::new(id, label);
                }

                let value = value.to_owned();
                Button::animated(id, format!("{title} - {value} - {label}"), 180, move |f| {
                    row()
                        .w_full()
                        .relative()
                        .top(px(f.depth))
                        .h(ui_length(METRIC_PANEL_ROW))
                        .px(ui_length(SPACE_COMPACT))
                        .gap(SPACE_S1)
                        .map(|row| {
                            let fill = c.state_layer(c.surface, f.hover, f.depth);
                            crate::desktop::staging::subtle_material(row, fill, 1., c)
                        })
                        .child(
                            column()
                                .flex_1()
                                .min_w_0()
                                .gap_0()
                                .child(
                                    div()
                                        .truncate()
                                        .text_color(c.text_muted)
                                        .text_size(ui_length(TEXT_CAPTION.size))
                                        .line_height(ui_length(TEXT_CAPTION.line_height))
                                        .child(title),
                                )
                                .child(
                                    div()
                                        .truncate()
                                        .text_color(c.text)
                                        .text_size(ui_length(TEXT_H3.size))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .line_height(ui_length(TEXT_H3.line_height))
                                        .child(value),
                                ),
                        )
                        .child(
                            div()
                                .flex_none()
                                .text_size(ui_length(TEXT_LABEL.size))
                                .text_color(c.accent)
                                .child(label),
                        )
                })
                .full_width()
                .focus_inside(Curve::Panel)
            };
        let edit = |step: Step, title, value: &str| {
            field(
                ("create-edit", step as usize).into(),
                title,
                value,
                tr!("修改"),
            )
            .on_click(cx.listener(move |view, _, window, cx| {
                view.go_to_create_step(step, window, cx);
            }))
        };
        let version = edit(Step::Game, tr!("游戏版本"), &game.id);
        let loader_label = loader_label(wizard.loader, wizard.build.as_deref());
        let loader = edit(Step::Loader, tr!("Mod 加载器"), &loader_label);
        let icon_label = form.icon.selected.label();
        let icon = field(
            "change-instance-icon".into(),
            tr!("实例图标"),
            icon_label,
            tr!("更换"),
        )
        .track_focus(&form.icon.trigger)
        .on_click(cx.listener(|view, _, window, cx| {
            view.open_instance_icon(IconTarget::Wizard, window, cx);
        }));
        let settings = field("create-advanced".into(), tr!("游戏设置"), mode, tr!("调整"))
            .on_click(cx.listener(|view, _, window, cx| {
                if let Some(wizard) = &mut view.wizard {
                    wizard.editing_settings = true;
                    wizard.step_focus.focus(window, cx);
                    cx.notify();
                }
            }));
        let fields = if phone {
            let cell = |button: Button| div().min_w_0().child(button);
            div()
                .grid()
                .grid_cols(2)
                .w_full()
                .mt(ui_length(SPACE_TIGHT))
                .gap(ui_length(SPACE_TIGHT))
                .children([version, loader, icon, settings].map(cell))
        } else {
            let reroll = Button::labeled_icon("create-reroll", tr!("换一座"), IconName::RefreshCw)
                .on_click(cx.listener(|view, _, _, cx| view.choose_landscape(None, cx)));
            column()
                .gap_0()
                .child(line(tr!("游戏版本"), game.id.clone(), version))
                .child(line(tr!("Mod 加载器"), loader_label, loader))
                .child(line(tr!("实例地景"), scene_name(world), reroll))
                .child(line(tr!("实例图标"), icon_label.to_owned(), icon))
                .child(line(tr!("游戏设置"), mode.to_owned(), settings))
        };
        let review = column()
            .gap_0()
            .when(phone, |el| el.pt(SPACE_S2))
            .child(TEXT_CAPTION.apply(muted(label, cx).when(focused, |el| el.text_color(c.accent))))
            .child(
                div()
                    .h(ui_length(px(name_height)))
                    .when(!phone, |el| el.pt(ui_length(SPACE_COMPACT)))
                    .when(phone, |el| {
                        el.bg(if focused {
                            c.surface_selected
                        } else {
                            c.control_surface()
                        })
                        .g2(Curve::Control)
                    })
                    .child(name),
            )
            .child(fields)
            .child(
                self.scene_tiles(world, short, window, cx)
                    .when(phone, |el| el.mt(SPACE_S2)),
            );

        div().size_full().child(
            div()
                .id("create-summary")
                .size_full()
                .overflow_y_scroll()
                .child(review),
        )
    }
}
