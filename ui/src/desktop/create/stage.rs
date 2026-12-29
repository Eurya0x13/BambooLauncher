//! Instance creation keeps the island in place while the right pane changes.
use super::*;
use crate::design_system::text_field_on;
use crate::desktop::home::scene_name;
use bamboo_ui_home::layout::Layout;
use bamboo_ui_widgets::list::ListRow;
use bamboo_ui_widgets::settings::{Section, SettingRow};
use gpui_kit::{Div, px};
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
        let phone = self.appearance.compact;
        let back = Button::back("create-back", parent)
            .on_click(cx.listener(|view, _, window, cx| view.step_back_create(window, cx)));
        // The phone bar carries this action when it has room for a label.
        let back = (!self.rail_names_page()).then_some(back);

        let s = layout.scale;
        // PageScaffold already applies the shell inset to both heading and body.
        let width = (layout.width - 2. * layout.inset) / s;
        let available = (layout.height - layout.header) / s;
        let spare = ((available - 520.) / 300.).clamp(0., 1.);
        let top = px(4. + 8. * spare);
        let bottom = px(4. + 17. * spare);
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
            Step::Game | Step::Loader => {
                let elapsed = frame.step_elapsed.filter(|_| phone);
                self.create_choices(wizard, body, right, elapsed, window, cx)
            }
            Step::Settings => {
                let room = f32::from(body) / s;
                self.create_review(wizard, world, room, window, cx)
            }
        };
        // The incoming pane owns input from the very first frame.
        let pane = pane.when(frame.moving, |pane| {
            let travel = if phone {
                28.
            } else {
                (width * 0.03).clamp(8., 22.)
            };
            pane.relative()
                .left(ui_length(px(travel * frame.x)))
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
                        .child(preview::progress(
                            wizard.step,
                            left,
                            frame.position,
                            phone,
                            cx,
                        )),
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
                    .child(self.create_actions(wizard, frame, cx)),
            );

        let page = if single {
            let side = BUTTON_MEDIUM * s;
            page.actions(
                row()
                    .gap(ui_length(SPACE_S3))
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
        page.fixed_body().body_bottom(SPACE_S3).body(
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

    fn create_actions(&self, wizard: &Wizard, frame: Frame, cx: &Context<Self>) -> Div {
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
        let phone = self.appearance.compact;
        let action = if step == Step::Settings {
            Button::new("create-action", label)
        } else {
            Button::trailing_icon("create-action", label, IconName::ArrowRight)
        }
        .variant(ButtonVariant::Primary)
        .min_width(METRIC_WIZARD_ACTION)
        .state(ButtonState::disabled_if(!ready))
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
                    } else if !editing && ready {
                        note = note.child(tr!("一切就绪"));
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
                    .child(form.game.instance_panel(
                        &self.game_settings,
                        self.appearance.workspace_surface(cx),
                        cx,
                    ))
                    .map(crate::design_system::elastic_viewport),
            );
        }

        let phone = self.appearance.compact;
        let short = room < 450.;
        let invalid = form.name.read(cx).value().trim().is_empty();
        let name = text_field_on(
            "create-name",
            tr!("实例名称"),
            &form.name,
            invalid.then_some(tr!("请输入实例名称。")),
            c.control_surface(),
            cx,
        );
        let mode = if form.game.values(cx) == Default::default() {
            tr!("跟随全局")
        } else {
            tr!("已自定义")
        };

        let field =
            |id: gpui_kit::ElementId, title: &'static str, value: &str, label: &'static str| {
                if !phone {
                    return Button::new(id, label).variant(ButtonVariant::Ghost);
                }
                let text = ListRow::summary(Some(title), Some(value.to_owned()), c.text_muted);
                ListRow::navigation(
                    id,
                    format!("{title} · {value} · {label}"),
                    false,
                    None,
                    text,
                    c,
                )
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
            let cell = |button: Button| ListRow::group([button], cx).build().min_w_0();
            div()
                .grid()
                .grid_cols(2)
                .w_full()
                .mt(ui_length(SPACE_TIGHT))
                .gap(ui_length(SPACE_TIGHT))
                .children([version, loader, icon, settings].map(cell))
        } else {
            let reroll = Button::labeled_icon("create-reroll", tr!("换一座"), IconName::RefreshCw)
                .variant(ButtonVariant::Ghost)
                .on_click(cx.listener(|view, _, _, cx| view.choose_landscape(None, cx)));
            let line = |title, value, action: Button| {
                SettingRow::line()
                    .child(SettingRow::label(title, cx).w(ui_length(METRIC_WIZARD_LABEL)))
                    .child(SettingRow::value(value, cx).min_w_0().flex_1().truncate())
                    .child(action)
            };
            Section::on(c.surface)
                .child(line(tr!("游戏版本"), game.id.clone(), version))
                .child(line(tr!("Mod 加载器"), loader_label, loader))
                .child(line(tr!("实例地景"), scene_name(world), reroll))
                .child(line(tr!("实例图标"), icon_label.to_owned(), icon))
                .child(line(tr!("游戏设置"), mode.to_owned(), settings))
                .build()
        };
        let review = column()
            .gap(ui_length(if short { SPACE_S2 } else { SPACE_S4 }))
            .child(name)
            .child(fields)
            .child(self.scene_tiles(world, short, window, cx));

        div().size_full().child(
            div()
                .id("create-summary")
                .size_full()
                .child(review)
                .map(crate::design_system::elastic_viewport),
        )
    }
}
