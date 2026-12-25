use super::*;
#[cfg(not(target_os = "android"))]
use crate::design_system::text_field_on;
use crate::design_system::{segmented, square_slider, technical_field};
use crate::desktop::settings::game::{GameHost, SettingChoice, graphics_api_label};
use crate::minecraft::settings::{MemoryInfo, MemoryMode, MemorySetting, Priority};
use gpui_kit::FontWeight;
use gpui_kit::base::slider::{Slider, SliderIndicator, SliderTrack};
use gpui_kit::component::tooltip::Tooltip;

fn gib(mib: u32) -> String {
    let text = format!("{:.1}", mib as f64 / 1024.);
    format!("{} GiB", text.trim_end_matches(".0"))
}

#[cfg(target_os = "android")]
#[derive(IntoElement)]
struct InstanceName {
    state: Entity<InputState>,
    invalid: bool,
}

#[cfg(target_os = "android")]
impl gpui_kit::RenderOnce for InstanceName {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = palette(cx);
        let focus = self.state.focus_handle(cx);
        let focused = focus.is_focused(window);
        let label = tr!("实例名称");
        let error = tr!("请输入实例名称。");
        let input = gpui_kit::component::input::Input::new(&self.state)
            .id("instance-name")
            .accessibility_id("instance-name")
            .aria_label(if self.invalid {
                format!("{label}。{error}")
            } else {
                label.to_owned()
            })
            .appearance(false)
            .w_full()
            .h(ui_length(TEXT_BODY.line_height))
            .min_h(ui_length(TEXT_BODY.line_height))
            .p_0()
            .border_0()
            .text_color(c.text)
            .text_size(ui_length(TEXT_LABEL.size));
        let outline = if self.invalid {
            c.danger
        } else if focused {
            c.focus_ring
        } else {
            gpui_kit::transparent_black()
        };
        let field = column()
            .gap_0()
            .justify_center()
            .h(ui_length(METRIC_SECTION_HEADER))
            .px(ui_length(SPACE_COMPACT))
            .bg(c.control_surface())
            .border(STROKE_FIELD)
            .border_color(outline)
            .g2_stroke(Curve::Control, STROKE_FIELD)
            .child(
                muted(label, cx)
                    .text_size(ui_length(TEXT_MICRO.size))
                    .line_height(ui_length(TEXT_MICRO.line_height))
                    .on_mouse_down(gpui_kit::MouseButton::Left, move |_, window, cx| {
                        focus.focus(window, cx);
                    }),
            )
            .child(input);

        column()
            .gap(SPACE_S1)
            .child(field)
            .children(self.invalid.then(|| status(error, StatusTone::Danger, cx)))
    }
}

fn setting<T: Clone + PartialEq + 'static>(
    id: &'static str,
    label: &'static str,
    state: &SettingChoice<T>,
    compact: bool,
    summary: Option<&str>,
    cx: &Context<AppShell>,
) -> Div {
    let current = state.read(cx).selected_value().cloned().flatten();
    let local = current.is_some();
    let choices = state.items();
    let selected = choices.iter().find(|item| item.value == current);
    let caption = match summary {
        Some(value) if !local => value.to_owned(),
        _ => selected
            .map(|item| item.text().to_string())
            .unwrap_or_else(|| tr!("请选择").to_owned()),
    };
    let full_value = (caption.chars().count() > 20).then(|| caption.clone());
    #[cfg(not(target_os = "android"))]
    let face = crate::desktop::staging::setting_face(id, caption, !local, cx);
    #[cfg(target_os = "android")]
    let face = {
        let c = palette(cx);
        move |open: bool| {
            let name = format!("{label} - {caption}");
            Button::animated(id, name, 180, move |f| {
                row()
                    .w_full()
                    .h(ui_length(BUTTON_MEDIUM))
                    .justify_end()
                    .gap(SPACE_S1)
                    .text_size(ui_length(TEXT_CAPTION.size))
                    .text_color(if local { c.text } else { c.text_muted })
                    .bg(c.surface_hover.opacity(if open { 1. } else { f.tint }))
                    .g2(Curve::Control)
                    .child(div().min_w_0().truncate().child(caption))
                    .child(crate::design_system::sized_icon(
                        IconName::ChevronRight,
                        ICON_COMPACT,
                    ))
            })
            .full_width()
            .focus_inside(Curve::Control)
        }
    };
    let menu = crate::desktop::staging::filter_menu(id, label, face, choices, current, state);
    let reset = local.then(|| {
        let field = Entity::clone(state);

        Button::icon_only(
            format!("reset-{id}"),
            tr!("恢复跟随全局"),
            IconName::RotateCcw,
        )
        .variant(ButtonVariant::Ghost)
        .on_click(cx.listener(move |_, _, window, cx| {
            crate::desktop::staging::choose(&field, &None, window, cx);
            cx.notify();
        }))
    });

    let mobile = cfg!(target_os = "android");
    let height = if mobile {
        40.
    } else if compact {
        48.
    } else {
        50.
    };
    row()
        .min_h(ui_length(px(height)))
        .when(mobile, |line| {
            line.border_t(STROKE_DIVIDER)
                .border_color(palette(cx).divider())
        })
        .gap(SPACE_S2)
        .child(
            column()
                .flex_1()
                .gap_0()
                .child(
                    TEXT_LABEL
                        .apply(div().child(label))
                        .when(mobile, |el| el.text_size(ui_length(TEXT_CAPTION.size))),
                )
                .children(
                    (!mobile && !local && summary.is_some())
                        .then(|| TEXT_CAPTION.apply(muted(tr!("跟随全局"), cx))),
                ),
        )
        .children(reset)
        .child(
            menu.w(ui_length(METRIC_OPTION_MAX))
                .max_w(relative(if mobile && !local { 0.66 } else { 0.56 }))
                .id(gpui_kit::SharedString::from(format!("instance-value-{id}")))
                .when_some(full_value, |menu, value| {
                    menu.tooltip(move |window, cx| Tooltip::new(value.clone()).build(window, cx))
                }),
        )
}

impl AppShell {
    fn instance_memory(&self, instance: &Instance, form: &InstanceForm, cx: &Context<Self>) -> Div {
        let c = palette(cx);
        let mobile = cfg!(target_os = "android");
        let game = &form.game;
        let host = self.game_settings.memory;
        let global = self.game_settings.saved.game.memory;
        let local = game.ui.read(cx).memory;
        let value = local.unwrap_or(global);
        let manual = local.is_some() && value.mode == MemoryMode::Manual;
        let limit = MemoryInfo::allocation(host, value, instance.loader != Loader::Vanilla);
        let modes = [
            (None, tr!("跟随全局")),
            (Some(MemoryMode::Auto), tr!("自动")),
            (Some(MemoryMode::Manual), tr!("手动")),
        ];
        let state = game.ui.clone();
        let slider = game.slider.clone();
        let selected = modes
            .iter()
            .position(|(mode, _)| *mode == local.map(|v| v.mode))
            .unwrap_or(0);
        let choices = segmented(
            "instance-memory-mode",
            tr!("内存分配"),
            &modes.map(|(_, label)| (None, label)),
            selected,
            cx.listener(move |_, index: &usize, window, cx| {
                let mode = modes[*index].0;
                let amount = if mode.is_none() {
                    global.limit_mib
                } else {
                    value.limit_mib
                };
                let current = slider.read(cx);
                let mib = (amount as f32).clamp(current.min_value(), current.max_value());

                slider.update(cx, |s, cx| s.set_value(mib, window, cx));
                state.update(cx, |s, _| {
                    s.memory = mode.map(|mode| MemorySetting {
                        mode,
                        limit_mib: mib as u32,
                    })
                });
                cx.notify();
            }),
            cx,
        );
        let amount = row()
            .gap(SPACE_S1)
            .items_baseline()
            .child(
                div()
                    .text_size(ui_length(if mobile {
                        TEXT_H2.size
                    } else {
                        TEXT_DISPLAY.size
                    }))
                    .line_height(ui_length(if mobile {
                        TEXT_H3.line_height
                    } else {
                        TEXT_H1.line_height
                    }))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(gib(limit).trim_end_matches(" GiB").to_owned()),
            )
            .child(TEXT_LABEL.apply(div().child("GiB")));
        let header = row()
            .flex_wrap()
            .justify_between()
            .gap(SPACE_S2)
            .child(
                column()
                    .gap_0()
                    .child(TEXT_CAPTION.apply(muted(tr!("内存"), cx)))
                    .child(amount),
            )
            .child(choices.when(mobile, |bar| bar.max_w_full().overflow_x_scroll()));
        let mut panel = column()
            .gap(if mobile { SPACE_S1 } else { SPACE_S2 })
            .when_else(
                mobile,
                |el| {
                    el.pt(SPACE_S2)
                        .border_t(STROKE_DIVIDER)
                        .border_color(c.divider())
                },
                |el| {
                    el.p(SPACE_S4)
                        .bg(c.floating_surface())
                        .rounded(RADIUS_PANEL)
                        .shadow(detail_shadow(c))
                        .g2(Curve::Panel)
                },
            )
            .child(header);

        let slider_label = tr!("最大游戏内存（MiB）");

        if let Some(host) = host {
            let used = host.total_mib.saturating_sub(host.available_mib);
            let free = host.available_mib.saturating_sub(limit);
            let part = |n: u32, color| {
                div()
                    .min_w_0()
                    .flex_1()
                    .flex_grow(n as f32)
                    .h(ui_length(if mobile {
                        METRIC_METER_THIN
                    } else {
                        METRIC_METER_THICK
                    }))
                    .bg(color)
                    .g2(Curve::Uniform(RADIUS_SM))
            };
            let meter = row()
                .gap(SPACE_S1)
                .h(ui_length(if mobile && !manual {
                    METRIC_METER_THICK
                } else {
                    METRIC_METER_GRIP
                }))
                .when(used > 0, |r| {
                    r.child(part(used, c.text_muted.opacity(0.55)))
                })
                .child(part(limit.min(host.available_mib), c.accent))
                .child(
                    div()
                        .flex_shrink_0()
                        .w(METRIC_METER_THUMB)
                        .h_full()
                        .bg(c.text)
                        .rounded_full(),
                )
                .when(free > 0, |r| r.child(part(free, c.text.opacity(0.12))));
            let state = game.slider.read(cx);
            let min = state.min_value();
            let max = state.max_value();
            let total = host.total_mib.max(1) as f32;

            // Only the game allocation is adjustable. Align pointer coordinates
            // with the total-memory scale, including the non-editable prefix.
            if manual && host.available_mib as f32 > min && limit <= host.available_mib {
                let focus = game.slider_focus.clone();
                let indicator = SliderIndicator::new(&game.slider)
                    .absolute()
                    .left(relative((used as f32 + min) / total))
                    .w(relative((max - min) / total))
                    .h_full();
                let track = SliderTrack::new(&game.slider)
                    .relative()
                    .cursor_pointer()
                    .overflow_hidden()
                    .w_full()
                    .capture_any_mouse_down(move |event, window, cx| {
                        if event.button == gpui_kit::MouseButton::Left {
                            focus.focus(window, cx);
                        }
                    })
                    .child(indicator)
                    .child(meter);

                panel = panel.child(
                    Slider::new(&game.slider)
                        .track_focus(&game.slider_focus)
                        .accessibility_label(slider_label)
                        .w_full()
                        .child(track),
                );
            } else if !manual {
                panel = panel.child(meter);
            } else {
                panel = panel.child(square_slider(
                    &game.slider,
                    &game.slider_focus,
                    slider_label,
                ));
            }

            let short = |n| gib(n).trim_end_matches(" GiB").to_owned();
            let details = row()
                .flex_wrap()
                .gap(if mobile { SPACE_S1 } else { SPACE_S4 })
                .text_color(c.text_muted)
                .child(format!("{} {}", tr!("系统已用"), short(used)))
                .child(format!("{} {}", tr!("分给游戏"), short(limit)))
                .child(format!("{} {}", tr!("剩余"), short(free)))
                .child(div().flex_1())
                .child(format!("{} {}", tr!("总计"), gib(host.total_mib)));
            let details = TEXT_CAPTION
                .apply(details)
                .when(mobile, |line| line.text_size(ui_length(TEXT_MICRO.size)));
            panel = panel
                .child(details)
                .children((limit > host.available_mib).then(|| {
                    status(
                        tr_format!("超出当前可用内存 {}", gib(limit - host.available_mib)),
                        StatusTone::Warning,
                        cx,
                    )
                }));
        }
        panel.when(manual && host.is_none(), |p| {
            p.child(square_slider(
                &game.slider,
                &game.slider_focus,
                slider_label,
            ))
        })
    }

    pub(super) fn stage_preferences(
        &self,
        page: PageScaffold,
        compact: bool,
        instance: &Instance,
        cx: &Context<Self>,
    ) -> PageScaffold {
        let id = instance.id;
        let Some(form) = self.detail.settings.get(&id) else {
            return page;
        };
        let c = palette(cx);
        let game = &form.game;
        let values = game.values(cx);
        let overrides = [
            values.memory.is_some(),
            values.java.is_some(),
            values.priority.is_some(),
            values.java_scheduling.is_some(),
            values.api.is_some(),
            values.opengl.is_some(),
            values.vulkan.is_some(),
            values.jvm_args.is_some(),
            #[cfg(target_os = "linux")]
            values.gpu.is_some(),
        ]
        .into_iter()
        .filter(|item| *item)
        .count();
        let invalid = form.name.read(cx).value().trim().is_empty();
        let desktop = !cfg!(target_os = "android");
        let scale = if desktop {
            self.appearance.ui_scale()
        } else {
            1.
        };
        let icon_side = if desktop { 34. } else { 24. };
        let art = instance_icon_mark(
            instance,
            &form.icon.selected,
            false,
            px(icon_side) * scale,
            cx,
        );
        let edit = move |f: crate::design_system::ButtonMotion| {
            let hover = f.icon_hover.clamp(0., 1.);
            let depth = f.icon_depth;
            let ink = c.text.blend(c.accent.opacity(f.tint));
            let offset = |v: f32| px((v * scale).round());
            let surface = if desktop {
                c.floating_surface()
            } else {
                c.control_surface()
            };
            let base = c.state_layer(surface, f.tint, f.depth);

            // The pencil draws a short underline, then sinks onto it while held.
            let pencil = div()
                .absolute()
                .right_0()
                .bottom_0()
                .size(ui_length(ICON_LARGE))
                .flex()
                .items_center()
                .justify_center()
                .bg(c.surface)
                .rounded(RADIUS_CHIP)
                .shadow(detail_shadow(c))
                .g2(Curve::Control)
                .text_color(ink)
                .when(hover > 0., |badge| {
                    badge.child(
                        div()
                            .absolute()
                            .bottom(offset(5.))
                            .left(offset(4.))
                            .w(offset(9. * hover))
                            .h(px((1.5 * scale).round()))
                            .bg(ink)
                            .rounded_full(),
                    )
                })
                .child(
                    div()
                        .relative()
                        .left(offset(3. * hover))
                        .top(offset(2. * depth - 2. * hover))
                        .child(crate::design_system::sized_icon(
                            IconName::Pencil,
                            ICON_COMPACT * f.icon_scale(),
                        )),
                );
            div()
                .relative()
                .size(ui_length(if desktop {
                    METRIC_INSTANCE_ICON
                } else {
                    METRIC_SECTION_HEADER
                }))
                .flex()
                .justify_center()
                .items_center()
                .bg(base)
                .when(desktop, |face| {
                    face.rounded(RADIUS_PANEL).shadow(detail_shadow(c))
                })
                .g2(if desktop {
                    Curve::Panel
                } else {
                    Curve::Control
                })
                .child(
                    div()
                        .relative()
                        .left(offset(-2. * hover))
                        .top(offset(2. * depth - 2. * hover))
                        .child(art),
                )
                .when(desktop, |button| button.child(pencil))
        };
        let key = "change-instance-icon";
        let label = tr!("更换实例图标");
        let change = if desktop {
            Button::animated(key, label, 210, edit).focus_curve(Curve::Panel)
        } else {
            Button::with_content(key, label, edit(Default::default()))
                .tile()
                .padding(SPACE_S0, SPACE_S0)
                .variant(ButtonVariant::Ghost)
        }
        .track_focus(&form.icon.trigger)
        .on_click(cx.listener(move |view, _, win, cx| {
            view.open_instance_icon(IconTarget::Instance(id), win, cx)
        }));
        #[cfg(target_os = "android")]
        let name = InstanceName {
            state: form.name.clone(),
            invalid,
        };
        #[cfg(not(target_os = "android"))]
        let name = text_field_on(
            "instance-name",
            tr!("实例名称"),
            &form.name,
            invalid.then_some(tr!("请输入实例名称。")),
            if c.canvas.l < 0.5 {
                c.floating_surface()
            } else {
                c.canvas
            },
            cx,
        );
        let identity = row()
            .gap(if desktop { SPACE_S3 } else { SPACE_S2 })
            .child(change)
            .child(div().min_w_0().flex_1().child(name));
        let cell = |label: &'static str, value: String| {
            column()
                .gap(if desktop { SPACE_S1 } else { SPACE_S0 })
                .child(TEXT_CAPTION.apply(muted(label, cx)).when(!desktop, |el| {
                    el.text_size(ui_length(TEXT_MICRO.size)).truncate()
                }))
                .child(
                    TEXT_LABEL
                        .apply(div().truncate().child(value))
                        .when(!desktop, |el| el.text_size(ui_length(TEXT_LABEL.size))),
                )
        };
        let build = instance.build.as_ref().filter(|_| desktop).map_or_else(
            || instance.loader.label().to_owned(),
            |build| format!("{} {build}", instance.loader.label()),
        );
        let java = instance
            .required_java()
            .map_or_else(|| tr!("自动").to_owned(), |v| format!("Java {v}"));
        let change_loader = Button::new("change-instance-loader", tr!("更换"))
            .state(ButtonState::disabled_if(
                instance.directory.is_none() || self.instance_busy(id),
            ))
            .on_click(cx.listener(move |v, _, w, cx| v.open_loader_change(id, w, cx)));
        #[cfg(target_os = "android")]
        let change_loader = div().flex_shrink_0().child(
            change_loader
                .tile()
                .min_width(BUTTON_MIN_WIDTH_SMALL)
                .fill_height(BUTTON_SMALL)
                .padding(SPACE_S1, SPACE_S1),
        );
        let versions = row()
            .gap(if desktop { SPACE_S3 } else { SPACE_S1 })
            .when(desktop, |row| {
                row.px(SPACE_S4)
                    .py(SPACE_S3)
                    .bg(c.floating_surface())
                    .rounded(RADIUS_PANEL)
                    .shadow(detail_shadow(c))
                    .g2(Curve::Panel)
            })
            .child(
                cell("Minecraft", instance.version.clone())
                    .flex_1()
                    .when(!desktop, |el| el.flex_grow(1.24)),
            )
            .child(
                cell(tr!("加载器"), build)
                    .flex_1()
                    .flex_grow(if desktop { 1.6 } else { 1. }),
            )
            .child(cell(tr!("所需 Java"), java).when_else(
                desktop,
                |cell| cell.flex_shrink_0(),
                |cell| cell.flex_1(),
            ))
            .child(change_loader);
        let advanced = game.ui.read(cx).graphics_open;
        let ui = game.ui.clone();
        let global = &self.game_settings.saved.game;
        let java = self.game_settings.java_label(&global.java, game.required);
        let priority = Priority::OPTIONS
            .into_iter()
            .find(|(value, _)| *value == global.priority)
            .map(|(_, label)| crate::i18n::text(label));
        let args = if global.jvm_args.trim().is_empty() {
            tr!("未设置")
        } else {
            tr!("已自定义")
        };
        let rows =
            column()
                .gap_0()
                .child(setting(
                    "instance-java",
                    "Java",
                    &game.java,
                    compact,
                    Some(&java),
                    cx,
                ))
                .child(setting(
                    "graphics-api",
                    tr!("图形 API"),
                    &game.api,
                    compact,
                    Some(graphics_api_label(global.api)),
                    cx,
                ))
                .child(setting(
                    "game-priority",
                    tr!("进程优先级"),
                    &game.priority,
                    compact,
                    priority,
                    cx,
                ))
                .child(setting(
                    "game-args-mode",
                    tr!("JVM 参数模式"),
                    &game.custom_args,
                    compact,
                    Some(args),
                    cx,
                ))
                .children(values.jvm_args.as_ref().map(|_| {
                    technical_field("game-jvm-arguments", tr!("JVM 参数"), &game.args, cx)
                }))
                .child(
                    Button::labeled_icon(
                        "instance-advanced",
                        tr!("高级游戏设置"),
                        if advanced {
                            IconName::ChevronUp
                        } else {
                            IconName::ChevronDown
                        },
                    )
                    .variant(ButtonVariant::Ghost)
                    .on_click(cx.listener(move |_, _, _, cx| {
                        ui.update(cx, |s, _| s.graphics_open = !s.graphics_open);
                        cx.notify();
                    })),
                )
                .when(advanced, |rows| {
                    #[cfg(target_os = "linux")]
                    let rows = rows.child(setting(
                        "preferred-gpu",
                        tr!("首选显卡"),
                        &game.gpu,
                        compact,
                        None,
                        cx,
                    ));
                    rows.child(setting(
                        "game-scheduling",
                        tr!("Java 线程调度"),
                        &game.java_scheduling,
                        compact,
                        None,
                        cx,
                    ))
                    .child(setting(
                        "opengl-renderer",
                        tr!("OpenGL 渲染器"),
                        &game.opengl,
                        compact,
                        None,
                        cx,
                    ))
                    .child(setting(
                        "vulkan-renderer",
                        tr!("Vulkan 驱动"),
                        &game.vulkan,
                        compact,
                        None,
                        cx,
                    ))
                });
        let body = column()
            .gap(if desktop {
                if compact { SPACE_S2 } else { SPACE_S3 }
            } else {
                px(10.)
            })
            .when(!desktop, |el| el.pt(ui_length(SPACE_S2)))
            .child(identity)
            .child(versions)
            .child(self.instance_memory(instance, form, cx))
            .child(rows)
            .children(
                game.error(&self.game_settings, cx)
                    .map(|error| status(error, StatusTone::Danger, cx)),
            );
        if !desktop {
            let changed = form.name.read(cx).value().trim() != instance.name
                || form.icon.selected != instance.icon
                || values != instance.options;
            let restore =
                Button::labeled_icon("restore-global-game", tr!("全部恢复"), IconName::RotateCcw)
                    .tile()
                    .variant(ButtonVariant::Ghost)
                    .on_click(cx.listener(|view, _, win, cx| view.reset_instance_form(win, cx)));
            let body = body
                .children(self.pack_update_action(instance, cx))
                .children((overrides != 0).then_some(restore));
            return page
                .body(body)
                .when(changed || self.detail.saving.contains_key(&id), |page| {
                    page.footer(
                        self.save_settings_button(instance, cx)
                            .full_width()
                            .variant(ButtonVariant::Primary),
                    )
                });
        }

        let footer = row()
            .relative()
            .child(crate::design_system::Divider::Top)
            .pt(SPACE_S3)
            .child(
                TEXT_CAPTION.apply(
                    muted(tr_format!("{} 项单独设置，其余跟随全局", overrides), cx)
                        .flex_1()
                        .min_w_0()
                        .truncate(),
                ),
            )
            .child(
                Button::labeled_icon("restore-global-game", tr!("全部恢复"), IconName::RotateCcw)
                    .variant(ButtonVariant::Ghost)
                    .state(ButtonState::disabled_if(overrides == 0))
                    .on_click(cx.listener(|view, _, win, cx| view.reset_instance_form(win, cx))),
            )
            .child(
                self.save_settings_button(instance, cx)
                    .variant(ButtonVariant::Primary),
            );
        let page = if let Some(update) = self.pack_update_action(instance, cx) {
            page.actions(row().child(update))
        } else {
            page
        };

        page.body(body).footer(footer)
    }
}
