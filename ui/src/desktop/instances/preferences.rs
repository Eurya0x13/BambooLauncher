use super::*;
use crate::design_system::{SheetFields, square_slider, technical_field};
use crate::desktop::settings::game::{GameHost, SettingChoice, graphics_api_label};
use crate::minecraft::settings::{MemoryInfo, MemoryMode, MemorySetting, Priority};
use gpui_kit::FontWeight;
use gpui_kit::base::slider::{Slider, SliderIndicator, SliderTrack};

fn gib(mib: u32) -> String {
    let text = format!("{:.1}", mib as f64 / 1024.);
    format!("{} GiB", text.trim_end_matches(".0"))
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
        Some(value) if !local => format!("{} · {value}", tr!("跟随全局")),
        _ => selected
            .map(|item| item.text().to_string())
            .unwrap_or_else(|| tr!("请选择").to_owned()),
    };
    let face = crate::desktop::staging::setting_face(id, caption, !local, cx);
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

    row()
        .min_h(ui_length(px(if compact { 44. } else { 56. })))
        .gap(SPACE_S2)
        .relative()
        .child(crate::design_system::Divider::Top)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(ui_length(px(15.)))
                .font_weight(FontWeight::MEDIUM)
                .child(label),
        )
        .children(reset)
        .child(menu.max_w(relative(0.61)))
}

impl AppShell {
    fn instance_memory(&self, instance: &Instance, form: &InstanceForm, cx: &Context<Self>) -> Div {
        let c = palette(cx);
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
        let choices = row()
            .gap(SPACE_S2)
            .children(modes.into_iter().enumerate().map(|(i, (mode, label))| {
                let state = game.ui.clone();
                let slider = game.slider.clone();
                Button::new(("instance-memory-mode", i), label)
                    .selected(local.map(|v| v.mode) == mode)
                    .on_click(cx.listener(move |_, _, window, cx| {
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
                    }))
            }));
        let subtitle = if local.is_some() {
            tr!("此实例单独设置")
        } else {
            tr!("跟随全局")
        };
        let amount = row()
            .gap(SPACE_S1)
            .items_baseline()
            .child(
                div()
                    .text_size(ui_length(px(30.)))
                    .line_height(ui_length(px(33.)))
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
                    .child(TEXT_CAPTION.apply(muted(format!("{} · {subtitle}", tr!("内存")), cx)))
                    .child(amount),
            )
            .child(choices);
        let mut panel = column()
            .gap(SPACE_S2)
            .p(SPACE_S4)
            .bg(c.accent.opacity(0.10))
            .g2(Curve::Panel)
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
                    .h(ui_length(px(16.)))
                    .bg(color)
                    .rounded(px(5.))
            };
            let meter = row()
                .gap(px(3.))
                .h(ui_length(px(30.)))
                .when(used > 0, |r| {
                    r.child(part(used, c.text_muted.opacity(0.55)))
                })
                .child(part(limit.min(host.available_mib), c.accent))
                .child(
                    div()
                        .flex_shrink_0()
                        .w(px(5.))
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
                .gap(SPACE_S4)
                .text_color(c.text_muted)
                .child(format!("{} {}", tr!("系统已用"), short(used)))
                .child(format!("{} {}", tr!("分给游戏"), short(limit)))
                .child(format!("{} {}", tr!("剩余"), short(free)))
                .child(div().flex_1())
                .child(format!("{} {}", tr!("总计"), gib(host.total_mib)));
            panel = panel.child(TEXT_CAPTION.apply(details)).children(
                (limit > host.available_mib).then(|| {
                    status(
                        tr_format!("超出当前可用内存 {}", gib(limit - host.available_mib)),
                        StatusTone::Warning,
                        cx,
                    )
                }),
            );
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
        let edit = div()
            .relative()
            .size(ui_length(px(58.)))
            .flex()
            .justify_center()
            .items_center()
            .bg(c.surface.blend(c.text.opacity(0.065)))
            .g2(Curve::Panel)
            .child(instance_icon_mark(
                instance,
                &form.icon.selected,
                false,
                px(34.),
                cx,
            ))
            .child(
                div()
                    .absolute()
                    .right_0()
                    .bottom_0()
                    .size(ui_length(px(24.)))
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(c.surface)
                    .rounded(px(7.))
                    .shadow_sm()
                    .g2(Curve::Control)
                    .child(crate::design_system::sized_icon(IconName::Pencil, px(14.))),
            );
        let change = Button::with_content("change-instance-icon", tr!("更换实例图标"), edit)
            .tile()
            .padding(px(0.), px(0.))
            .variant(ButtonVariant::Ghost)
            .track_focus(&form.icon.trigger)
            .on_click(cx.listener(move |view, _, win, cx| {
                view.open_instance_icon(IconTarget::Instance(id), win, cx)
            }));
        let fields = SheetFields {
            compact: false,
            background: c.surface.blend(c.text.opacity(0.065)),
        };
        let identity =
            row()
                .gap(SPACE_S3)
                .child(change)
                .child(div().min_w_0().flex_1().child(fields.inline_text(
                    "instance-name",
                    tr!("实例名称"),
                    &form.name,
                    invalid,
                    cx,
                )));
        let cell = |label: &'static str, value: String| {
            column()
                .min_w_0()
                .gap(SPACE_S1)
                .flex_1()
                .px(ui_length(px(16.)))
                .py(ui_length(px(10.)))
                .child(TEXT_CAPTION.apply(muted(label, cx)))
                .child(
                    div()
                        .truncate()
                        .text_size(ui_length(px(15.)))
                        .font_weight(FontWeight::MEDIUM)
                        .child(value),
                )
        };
        let box_cell = || {
            row()
                .min_w_0()
                .flex_1()
                .bg(c.surface.blend(c.text.opacity(0.065)))
                .g2(Curve::Panel)
        };
        let build = instance.build.as_ref().map_or_else(
            || instance.loader.label().to_owned(),
            |build| format!("{} {build}", instance.loader.label()),
        );
        let java = instance
            .required_java()
            .map_or_else(|| tr!("自动").to_owned(), |v| format!("Java {v}"));
        let versions = row()
            .gap(SPACE_S2)
            .child(box_cell().child(cell("Minecraft", instance.version.clone())))
            .child(
                box_cell()
                    .flex_grow(1.25)
                    .pr(SPACE_S2)
                    .child(cell(tr!("加载器"), build))
                    .child(
                        Button::new("change-instance-loader", tr!("更换"))
                            .state(ButtonState::disabled_if(
                                instance.directory.is_none() || self.instance_busy(id),
                            ))
                            .on_click(
                                cx.listener(move |v, _, w, cx| v.open_loader_change(id, w, cx)),
                            ),
                    ),
            )
            .child(box_cell().child(cell(tr!("所需 Java"), java)));
        let advanced = game.ui.read(cx).graphics_open;
        let ui = game.ui.clone();
        let global = &self.game_settings.saved.game;
        let java = self.game_settings.java_label(&global.java, None);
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
                    tr!("JVM 参数"),
                    &game.custom_args,
                    compact,
                    Some(args),
                    cx,
                ))
                .children(values.jvm_args.as_ref().map(|_| {
                    technical_field("game-jvm-arguments", tr!("JVM 参数"), &game.args, cx)
                }))
                .when(advanced, |rows| {
                    rows.child(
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
                })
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
            .gap(if compact { SPACE_S2 } else { SPACE_S3 })
            .child(identity)
            .children(invalid.then(|| status(tr!("请输入实例名称。"), StatusTone::Danger, cx)))
            .child(versions)
            .child(self.instance_memory(instance, form, cx))
            .child(rows.mt(-SPACE_S2))
            .children(
                game.error(&self.game_settings, cx)
                    .map(|error| status(error, StatusTone::Danger, cx)),
            );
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
