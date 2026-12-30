use super::*;
use crate::design_system::square_slider;
use crate::design_system::tokens::TEXT_LABEL;
use bamboo_ui_home::motion::{MAX_ZOOM, MIN_ZOOM};
use bamboo_ui_widgets::card;
use bamboo_ui_widgets::navigation::viewer::Presets;
use gpui_kit::base::slider::{SliderEvent, SliderState};

pub(super) fn zoom_slider(cx: &mut Context<AppShell>) -> Entity<SliderState> {
    let zoom = cx.new(|_| {
        SliderState::new()
            .min(MIN_ZOOM.ln())
            .max(MAX_ZOOM.ln())
            .step(0.002)
            .default_value(0.)
    });
    cx.subscribe(&zoom, |view, _, event, cx| {
        if let SliderEvent::Change(value) = event {
            view.camera(Command::Scale(value.end().exp()), cx);
        }
    })
    .detach();
    zoom
}

pub(super) struct Highlight([Spring; 4]);

impl Highlight {
    fn select(ink: &mut Option<Highlight>, shot: Shot, window: &Window, cx: &App) -> [f32; 4] {
        let now = Instant::now();
        let target = Shot::ALL.map(|v| f32::from(v == shot));
        let ink = ink.get_or_insert_with(|| Self(target.map(|v| Spring::rest(v, now))));
        let duration = if cx.reduce_motion() {
            Duration::ZERO
        } else {
            Duration::from_millis(380)
        };

        for (track, value) in ink.0.iter_mut().zip(target) {
            *track = track.aim(value, now, duration);
        }
        if ink.0.iter().any(|track| track.moving(now)) {
            window.request_animation_frame();
        }

        ink.0.map(|track| track.position(now))
    }
}

impl AppShell {
    pub(super) fn shot_labels(&self, world: World, cx: &App) -> [&'static str; 4] {
        let cabin = match world {
            World::Spruce => tr!("林间木屋"),
            World::Frost => tr!("雪中木屋"),
            World::Mesa => tr!("赤砂哨站"),
            World::Sakura => tr!("山顶鸟居"),
            World::Autumn => tr!("秋山木屋"),
            World::Island { .. } => tr!("地景"),
        };
        let [first, second, third] = match world {
            World::Island { .. } => self
                .home
                .scene
                .read(cx)
                .shot_names(world)
                .unwrap_or(["动物", "伙伴", "地景"])
                .map(crate::i18n::text),
            _ => [tr!("桥上小狐"), tr!("溪中野鸭"), cabin],
        };

        [tr!("全景"), first, second, third]
    }

    pub(in crate::desktop) fn camera(&mut self, command: Command, cx: &mut Context<Self>) {
        self.home
            .scene
            .update(cx, |stage, cx| stage.command(command, cx));
    }

    pub(in crate::desktop) fn expand_home(
        &mut self,
        full: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if full == self.home.full {
            return;
        }

        self.home.full = full;
        self.home.switched = Some(Instant::now());
        if !full {
            self.home.lens = None;
            if self.home.scene.read(cx).rig().frozen {
                self.camera(Command::Freeze, cx);
            }
            self.camera(Command::View(Shot::Panorama), cx);
        }
        self.page_focus.focus(window, cx);
        cx.notify();
    }

    pub(super) fn scene_controls(
        &mut self,
        m: Layout,
        world: World,
        visibility: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let full = self.home.full;
        let rig = self.home.scene.read(cx).rig();
        let spin = rig.spin;
        let paused = rig.frozen;
        let shot = rig.shot;
        let zoom = rig.zoom();
        let c = self.home.lighting.frame.colors;
        let compact = m.pocket || m.stacked;
        let wide = m.width / m.scale;
        let vertical = !full && (m.phone || compact);
        let size = if m.phone && !full {
            m.phone_camera_button() / m.scale
        } else {
            f32::from(BUTTON_MEDIUM)
        };
        let scale = size / f32::from(BUTTON_MEDIUM);
        let camera = |id, label, icon| {
            Button::icon_only(id, label, icon)
                .variant(if full {
                    ButtonVariant::Tonal
                } else {
                    ButtonVariant::Ghost
                })
                .layout_scale(scale)
        };
        let orbit = camera("home-orbit", tr!("自动旋转"), IconName::Orbit)
            .selected(spin)
            .state(ButtonState::disabled_if(paused || cx.reduce_motion()))
            .on_click(cx.listener(|view, _, _, cx| view.camera(Command::Spin, cx)));
        let reset = camera("home-reset", tr!("重置视角"), IconName::RotateCcw)
            .on_click(cx.listener(move |view, _, _, cx| view.camera(Command::View(shot), cx)));
        let toggle = if full {
            camera("viewer-expand", tr!("退出沉浸预览"), IconName::Shrink)
        } else if vertical {
            camera("viewer-expand", tr!("沉浸预览"), IconName::Maximize)
        } else {
            Button::labeled_icon("viewer-expand", tr!("沉浸预览"), IconName::Maximize)
                .variant(ButtonVariant::Ghost)
        }
        .on_click(cx.listener(move |view, _, window, cx| {
            if !full {
                view.camera(Command::View(Shot::Panorama), cx);
            }
            view.expand_home(!full, window, cx);
        }));
        if !full {
            let t = if self.appearance.compact && self.home.switched.is_some() {
                progress(self.home.switched, 244., 420., window, cx)
            } else {
                visibility
            };
            let inset = logical::SPACE_S1;
            let tools = if vertical {
                let height = (3. * size + 2. * inset) * m.scale;
                column()
                    .items_center()
                    .top(px(m.stage.center()[1] - height * 0.5 + (1. - t) * 11.))
            } else {
                let height = (size + 2. * inset) * m.scale;
                row().top(px(
                    m.hero - height - logical::SPACE_S2 * m.scale + (1. - t) * 11.
                ))
            };
            return card::surface(tools, c)
                .absolute()
                .right(px(m.inset))
                .p(ui_length(SPACE_S1))
                .gap_0()
                .opacity(t)
                .child(orbit)
                .child(reset)
                .child(toggle);
        }

        if (self.home.zoom.read(cx).value().end() - zoom.ln()).abs() > 0.002 {
            self.home
                .zoom
                .update(cx, |slider, cx| slider.set_value(zoom.ln(), window, cx));
        }
        let (name_in, shots_in, tools_in) = if self.appearance.compact {
            (
                progress(self.home.switched, 50., 420., window, cx),
                progress(self.home.switched, 80., 350., window, cx),
                progress(self.home.switched, 100., 420., window, cx),
            )
        } else {
            (visibility, visibility, visibility)
        };
        let selected = Highlight::select(&mut self.home.lens, shot, window, cx);
        let height = m.height - m.header - m.wide.height;
        let two = wide < 640. && !m.pocket;
        let gap = if wide > 940. { 10. } else { 0. };
        let inset = if wide > 940. {
            (m.width * 0.032).clamp(16., 64.)
        } else {
            9.
        };
        let previous = tool(
            self.home.lighting.frame,
            "scene-prev",
            tr!("上一个实例"),
            IconName::ChevronLeft,
            size,
            false,
        )
        .on_click(cx.listener(|view, _, _, cx| view.home_next(-1, cx)));
        let next = tool(
            self.home.lighting.frame,
            "scene-next",
            tr!("下一个实例"),
            IconName::ChevronRight,
            size,
            false,
        )
        .on_click(cx.listener(|view, _, _, cx| view.home_next(1, cx)));
        let title = self
            .home_current()
            .map_or(tr!("首页地景"), |i| i.name.as_str());
        let name = row()
            .gap(px(gap))
            .min_w_0()
            .child(previous)
            .when(wide > 768. || two, |el| {
                el.child(
                    div()
                        .max_w(px(if two { m.width * 0.24 } else { m.width * 0.16 }))
                        .text_size(if compact {
                            TEXT_LABEL.size
                        } else {
                            TEXT_CARD_TITLE.size
                        })
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title.to_owned()),
                )
            })
            .child(next);
        let buttons = Presets {
            compact,
            pocket: m.pocket,
            width: m.width,
            colors: c,
        };
        let presets = row().gap(SPACE_MICRO).children(
            self.shot_labels(world, cx)
                .into_iter()
                .zip(Shot::ALL)
                .enumerate()
                .map(|(i, (label, target))| {
                    let active = shot == target;
                    let mark = selected[i];
                    buttons
                        .button(("home-shot", i), label, active, mark)
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.camera(Command::View(target), cx);
                        }))
                }),
        );
        let tools = row()
            .gap(if wide > 940. { SPACE_S1 } else { SPACE_S0 })
            .when(wide >= 700., |el| {
                el.child(
                    tool(
                        self.home.lighting.frame,
                        "scene-minus",
                        tr!("缩小"),
                        IconName::Minus,
                        32.,
                        false,
                    )
                    .on_click(
                        cx.listener(|view, _, _, cx| view.camera(Command::Zoom(1. / 1.2), cx)),
                    ),
                )
                .when(wide > 1130., |el| {
                    el.child(
                        div()
                            .w(px((m.width * 0.075).clamp(86., 130.)))
                            .relative()
                            .children((0..=10).map(|i| {
                                div()
                                    .absolute()
                                    .top(px(5.))
                                    .left(gpui_kit::relative(i as f32 * 0.1))
                                    .w(STROKE_DIVIDER)
                                    .h(SPACE_S1)
                                    .bg(c.border_control.opacity(0.65))
                            }))
                            .child(square_slider(
                                &self.home.zoom,
                                &self.home.zoom_focus,
                                tr!("缩放比例"),
                            )),
                    )
                })
                .child(
                    tool(
                        self.home.lighting.frame,
                        "scene-plus",
                        tr!("放大"),
                        IconName::Plus,
                        32.,
                        false,
                    )
                    .on_click(cx.listener(|view, _, _, cx| view.camera(Command::Zoom(1.2), cx))),
                )
                .child(
                    Button::new("scene-ratio", format!("{zoom:.2}×"))
                        .variant(ButtonVariant::Ghost)
                        .tile()
                        .min_width(METRIC_VIEWER_ACTION)
                        .padding(SPACE_MICRO, SPACE_S0)
                        .on_click(
                            cx.listener(move |view, _, _, cx| view.camera(Command::View(shot), cx)),
                        ),
                )
                .child(divider(18., c.border).mx(SPACE_S1))
            })
            .when(!cx.reduce_motion(), |el| {
                el.child(
                    tool(
                        self.home.lighting.frame,
                        "scene-pause",
                        if paused {
                            tr!("继续播放")
                        } else {
                            tr!("定格画面")
                        },
                        if paused {
                            IconName::Play
                        } else {
                            IconName::Pause
                        },
                        size,
                        paused,
                    )
                    .on_click(cx.listener(|view, _, _, cx| view.camera(Command::Freeze, cx))),
                )
            })
            .child(orbit)
            .child(reset)
            .child(toggle);

        let presets = div()
            .relative()
            .opacity(shots_in)
            .top(px(9. * (1. - shots_in)))
            .child(presets);

        let centered = !two && wide > 1080.;
        let inner = row()
            .w_full()
            .min_h(px(if two { height * 0.5 } else { height }))
            .justify_between()
            .gap_0()
            .when(wide > 560. || two, |el| {
                el.child(lift(name_in).flex_1().min_w_0().child(name))
            });
        let tools = lift(tools_in).flex_none().child(tools);
        let mut rail = column()
            .absolute()
            .left_0()
            .right_0()
            .bottom_0()
            .h(px(height))
            .px(px(inset))
            .bg(c.canvas)
            .border_t_1()
            .border_color(c.border)
            .gap_0();

        if centered {
            rail = rail.child(inner.child(tools)).child(
                row()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left_0()
                    .w(gpui_kit::relative(0.92))
                    .justify_center()
                    .child(presets),
            );
        } else if two {
            rail = rail
                .child(row().h(px(height * 0.5)).justify_center().child(presets))
                .child(inner.child(tools));
        } else {
            rail = rail.child(inner.child(presets).child(tools));
        }
        rail
    }
}
