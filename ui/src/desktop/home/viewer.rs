use super::*;
use crate::design_system::tokens::TEXT_LABEL;
use crate::design_system::{Continuous, Curve, square_slider};
use crate::desktop::staging::subtle_material;
use bamboo_ui_home::motion::{MAX_ZOOM, MIN_ZOOM};
use gpui_kit::base::slider::{SliderEvent, SliderState};
use gpui_kit::{linear_color_stop, linear_gradient};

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
        clearance: Pixels,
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
        let size = if m.phone && !full {
            (m.hero / 3.5).min(logical::METRIC_CONTROL_ART * m.scale)
        } else if compact || full {
            38.
        } else {
            34.
        };
        let orbit = tool(
            self.home.lighting.frame,
            "home-orbit",
            tr!("自动旋转"),
            IconName::Orbit,
            size,
            spin,
        )
        .state(ButtonState::disabled_if(paused || cx.reduce_motion()))
        .on_click(cx.listener(|view, _, _, cx| view.camera(Command::Spin, cx)));
        let reset = tool(
            self.home.lighting.frame,
            "home-reset",
            tr!("重置视角"),
            IconName::RotateCcw,
            size,
            false,
        )
        .on_click(cx.listener(move |view, _, _, cx| view.camera(Command::View(shot), cx)));
        let label = if full {
            tr!("退出沉浸预览")
        } else {
            tr!("沉浸预览")
        };
        let toggle = Button::animated("viewer-expand", label, 400, move |f| {
            let glyph = if full {
                IconName::Shrink
            } else {
                IconName::Maximize
            };
            let opacity = if compact && !full && !m.phone {
                1.
            } else {
                f.tint
            };
            let base = if compact && !full {
                c.surface_selected
            } else {
                c.surface_hover
            };
            row()
                .relative()
                .top(px(f.icon_depth))
                .justify_center()
                .gap(if m.phone && !full {
                    SPACE_S1 * m.scale
                } else {
                    SPACE_S2
                })
                .h(px(size))
                .min_w(px(size))
                .text_color(c.text.blend(c.accent.opacity(opacity)))
                .bg(base.opacity(opacity))
                .g2(Curve::Control)
                .child(effects::glyph(
                    glyph,
                    if full {
                        20.
                    } else if m.phone {
                        14. * m.scale
                    } else {
                        17.
                    },
                    0.,
                    (1. + f.icon_hover * 0.12) * f.icon_scale(),
                ))
                .when(!compact && !full, |el| {
                    el.px(SPACE_COMPACT)
                        .text_size(TEXT_LABEL.size * m.scale)
                        .child(label)
                })
        })
        .on_click(cx.listener(move |view, _, window, cx| {
            if !full {
                view.camera(Command::View(Shot::Panorama), cx);
            }
            view.expand_home(!full, window, cx);
        }));
        if !full {
            let t = if cfg!(target_os = "android") && self.home.switched.is_some() {
                progress(self.home.switched, 244., 420., window, cx)
            } else {
                visibility
            };
            if m.phone {
                // One capsule holds the camera, well above the actions of the shelf.
                let inset = logical::SPACE_S1 * m.scale;
                let height = 3. * size + 2. * inset;
                return subtle_material(column(), c.surface, 1., c)
                    .absolute()
                    .top(px((m.hero - height).max(0.) * 0.5 + (1. - t) * 11.))
                    .right(px(m.inset))
                    .p(px(inset))
                    .gap_0()
                    .items_center()
                    .opacity(t)
                    .child(orbit)
                    .child(reset)
                    .child(toggle);
            }
            if compact {
                return column()
                    .absolute()
                    .top(px((m.stage.height - 130.) * 0.5 + (1. - t) * 11.))
                    .right(px(m.inset - 6.))
                    .gap(SPACE_S1)
                    .items_center()
                    .opacity(t)
                    .child(orbit)
                    .child(reset)
                    .child(
                        div()
                            .bg(c.surface_selected)
                            .g2(Curve::Control)
                            .child(toggle),
                    );
            }
            return row()
                .absolute()
                .top(px(m.hero - 52. + (1. - t) * 11.))
                .right(px(m.inset))
                .gap_0()
                .opacity(t)
                .child(orbit)
                .child(reset)
                .child(divider(16., c.border).mx(SPACE_S1))
                .child(toggle);
        }

        if (self.home.zoom.read(cx).value().end() - zoom.ln()).abs() > 0.002 {
            self.home
                .zoom
                .update(cx, |slider, cx| slider.set_value(zoom.ln(), window, cx));
        }
        let (name_in, shots_in, tools_in) = if cfg!(target_os = "android") {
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
        let presets = row().gap(SPACE_MICRO).children(
            self.shot_labels(world, cx)
                .into_iter()
                .zip(Shot::ALL)
                .enumerate()
                .map(|(i, (label, target))| {
                    let active = shot == target;
                    let mark = selected[i];
                    let pad = if compact {
                        7.
                    } else {
                        (m.width * 0.01).clamp(8., 16.)
                    };
                    Button::animated(("home-shot", i), label, 290, move |f| {
                        let center = 0.5 * (1. - mark);
                        row()
                            .relative()
                            .justify_center()
                            .h(if m.pocket {
                                METRIC_LIST_DENSE
                            } else {
                                BUTTON_MEDIUM
                            })
                            .px(px(pad))
                            .text_size(if compact {
                                TEXT_LABEL.size
                            } else {
                                TEXT_BODY.size
                            })
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(c.text_muted.blend(c.accent.opacity(mark)))
                            .bg(c.surface_hover.opacity(f.tint * (1. - mark)))
                            .child(div().absolute().inset_0().bg(linear_gradient(
                                180.,
                                linear_color_stop(c.surface_selected.opacity(0.), 0.04),
                                linear_color_stop(c.surface_selected.opacity(mark), 1.),
                            )))
                            .child(div().relative().top(px(f.depth)).child(label))
                            .child(
                                div()
                                    .absolute()
                                    .bottom_0()
                                    .left(gpui_kit::relative(center))
                                    .w(gpui_kit::relative(mark))
                                    .h(STROKE_FOCUS)
                                    .bg(c.accent),
                            )
                    })
                    .selected_in_content(active)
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
            .h(px(height) + clearance)
            .pb(clearance)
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
                    .bottom(clearance)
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
