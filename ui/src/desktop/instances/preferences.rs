use super::*;
use crate::design_system::{
    Divider, content::text::InlineText, disclosure_body, resize_content, segmented, square_slider,
    technical_field, text_field_on,
};
use crate::desktop::settings::game::{
    GameHost, SettingChoice, gib_number, graphics_api_label, memory_warning,
};
use crate::minecraft::settings::{MemoryInfo, MemoryMode, MemorySetting, Priority};
use bamboo_ui_widgets::settings::{Panel, Section, Select, SettingRow};
use gpui_kit::FontWeight;
use gpui_kit::base::slider::{Slider, SliderIndicator, SliderTrack};

fn setting<T: Clone + PartialEq + 'static>(
    mobile: bool,
    id: &'static str,
    label: &'static str,
    state: &SettingChoice<T>,
    summary: Option<&str>,
    cx: &Context<AppShell>,
) -> Div {
    let current = state.read(cx).selected_value().cloned().flatten();
    let local = current.is_some();
    let control = Select::selection(id, label, state, state.items(), cx);
    let control = if local {
        control
    } else {
        control.inherited(summary)
    };
    if mobile {
        return SettingRow::entry(label, "", cx)
            .gap(ui_length(SPACE_S3))
            .child(control);
    }

    // Only the supporting line changes height. Keep the picker and its focus ring
    // outside the clip so they follow the row's center through the entire edit.
    let inset = (METRIC_SETTINGS_ROW - TEXT_SETTINGS_BODY.line_height) * 0.5;
    let detail = TEXT_SETTINGS_SUPPORTING.label(
        div()
            .pt(ui_length(SPACE_S1))
            .text_color(palette(cx).text_muted),
        tr!("已自定义"),
    );
    let labels = column()
        .min_w_0()
        .flex_1()
        .gap_0()
        .py(ui_length(inset))
        .whitespace_normal()
        .child(SettingRow::label(label, cx))
        .child(
            disclosure_body((gpui_kit::ElementId::from(id), "override"), Some(detail))
                .expanded(local),
        );
    SettingRow::line().child(labels).child(control)
}

impl AppShell {
    fn instance_memory(&self, instance: &Instance, form: &InstanceForm, cx: &Context<Self>) -> Div {
        let c = palette(cx);
        let mobile = self.appearance.compact;
        let game = &form.game;
        let host = self.game_settings.memory;
        let global = self.game_settings.saved.game.memory;
        let local = game.ui.read(cx).memory;
        let value = local.unwrap_or(global);
        let manual = local.is_some() && value.mode == MemoryMode::Manual;
        let limit = MemoryInfo::allocation(host, value, instance.loader != Loader::Vanilla);
        let id = instance.id;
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
            cx.listener(move |view, index: &usize, window, cx| {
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
                view.persist_instance_edits(id, window, cx);
                cx.notify();
            }),
            cx,
        );
        let amount = row()
            .gap(ui_length(SPACE_S1))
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
                    .child(InlineText::new("instance-allocation-value").number(
                        "limit",
                        gib_number(limit),
                        u64::from(limit),
                    )),
            )
            .child(TEXT_LABEL.apply(div().child("GiB")));
        let header = row()
            .flex_wrap()
            .justify_between()
            .gap(ui_length(SPACE_S2))
            .child(
                column()
                    .gap_0()
                    .child(TEXT_CAPTION.apply(muted(tr!("内存"), cx)))
                    .child(amount),
            )
            .child(choices.when(mobile, |bar| bar.max_w_full().overflow_x_scroll()));
        let mut panel = column()
            .gap(ui_length(if mobile { SPACE_S1 } else { SPACE_S2 }))
            .py(ui_length(if mobile { SPACE_S2 } else { SPACE_S4 }))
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
                    .h(ui_length(METRIC_METER_THIN))
                    .bg(color)
                    .g2(Curve::Pill)
            };
            // The thumb takes no width of its own, so the segments keep their true scale.
            // Without a manual limit there is nothing to drag, and no thumb suggests it.
            let thumb = manual.then(|| {
                div()
                    .relative()
                    .flex_shrink_0()
                    .w_0()
                    .h(ui_length(METRIC_METER_GRIP))
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .left(ui_length(-(SLIDER_HANDLE_WIDTH / 2.)))
                            .w(ui_length(SLIDER_HANDLE_WIDTH))
                            .h_full()
                            .bg(c.accent)
                            .g2(Curve::Pill),
                    )
            });
            let meter = row()
                .gap(ui_length(SPACE_S1))
                .h(ui_length(if manual {
                    METRIC_METER_GRIP
                } else {
                    METRIC_METER_THICK
                }))
                .when(used > 0, |r| {
                    r.child(part(used, c.text_muted.opacity(0.55)))
                })
                .child(part(limit.min(host.available_mib), c.accent))
                .children(thumb)
                .when(free > 0, |r| r.child(part(free, c.track())));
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

            let metric = |key: &'static str, label: &'static str, mib: u32| {
                InlineText::new(key).fixed(label).fixed(" ").number(
                    "value",
                    gib_number(mib),
                    u64::from(mib),
                )
            };
            let details = row()
                .flex_wrap()
                .gap(if mobile { SPACE_S1 } else { SPACE_S4 })
                .text_color(c.text_muted)
                .child(metric("instance-used", tr!("系统已用"), used))
                .child(metric("instance-game", tr!("分给游戏"), limit))
                .child(metric("instance-free", tr!("剩余"), free))
                .child(div().flex_1())
                .child(metric("instance-total", tr!("总计"), host.total_mib).fixed(" GiB"));
            let details = TEXT_CAPTION
                .apply(details)
                .when(mobile, |line| line.text_size(ui_length(TEXT_MICRO.size)));
            panel = panel
                .child(details)
                .children((limit > host.available_mib).then(|| {
                    memory_warning(
                        "instance-excess",
                        limit - host.available_mib,
                        StatusTone::Warning,
                        cx,
                    )
                }));
        }
        let panel = panel.when(manual && host.is_none(), |p| {
            p.child(square_slider(
                &game.slider,
                &game.slider_focus,
                slider_label,
            ))
        });
        Section::on(c.inset_surface())
            .child(resize_content("instance-memory-layout", panel))
            .build()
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
        let name_error = self.instance_name_error(instance, form, cx);
        let desktop = !self.appearance.compact;
        let (side, inset) = if desktop {
            (METRIC_INSTANCE_ICON, SPACE_COMPACT)
        } else {
            (METRIC_SECTION_HEADER, SPACE_S2)
        };
        let art = instance_icon_mark(
            instance,
            &form.icon.selected,
            (side - inset * 2.) * self.appearance.ui_scale(),
            cx,
        );
        let change = Button::with_content("change-instance-icon", tr!("更换实例图标"), art)
            .padding(inset, inset)
            .variant(ButtonVariant::Secondary)
            .track_focus(&form.icon.trigger)
            .on_click(cx.listener(move |view, _, win, cx| {
                view.open_instance_icon(IconTarget::Instance(id), win, cx)
            }));
        let name = text_field_on(
            "instance-name",
            tr!("实例名称"),
            &form.name,
            name_error,
            if !desktop {
                c.control_surface()
            } else if c.canvas.l < 0.5 {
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
            .state(self.instance_action_state(id, instance.directory.is_none()))
            .on_click(cx.listener(move |v, _, w, cx| v.open_loader_change(id, w, cx)));
        let change_loader = if desktop {
            change_loader.into_any_element()
        } else {
            div()
                .flex_shrink_0()
                .child(
                    change_loader
                        .tile()
                        .min_width(BUTTON_MIN_WIDTH_SMALL)
                        .fill_height(BUTTON_SMALL)
                        .padding(SPACE_S1, SPACE_S1),
                )
                .into_any_element()
        };
        let versions = row()
            .gap(if desktop { SPACE_S3 } else { SPACE_S1 })
            .when(desktop, |row| {
                row.px(ui_length(SPACE_S4))
                    .py(ui_length(SPACE_S3))
                    .bg(c.inset_surface())
                    .rounded(RADIUS_PANEL)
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
        let action = if advanced {
            tr!("收起")
        } else {
            tr!("展开")
        };
        let title = tr!("高级游戏设置");
        let face = SettingRow::line()
            .child(SettingRow::label(title, cx).flex_1().min_w_0())
            .child(SettingRow::arrow("instance-advanced", advanced));
        let disclosure =
            Button::with_content("instance-advanced", format!("{title} - {action}"), face)
                .on_click(cx.listener(move |_, _, _, cx| {
                    ui.update(cx, |s, _| s.graphics_open = !s.graphics_open);
                    cx.notify();
                }));

        let surface = c.inset_surface();
        let rows = Section::on(surface)
            .child(setting(
                !desktop,
                "instance-java",
                "Java",
                &game.java,
                Some(&java),
                cx,
            ))
            .child(setting(
                !desktop,
                "graphics-api",
                tr!("图形 API"),
                &game.api,
                Some(graphics_api_label(global.api)),
                cx,
            ))
            .child(setting(
                !desktop,
                "game-priority",
                tr!("进程优先级"),
                &game.priority,
                priority,
                cx,
            ))
            .child_disclosure(
                "instance-jvm-body",
                values.jvm_args.is_some(),
                setting(
                    !desktop,
                    "game-args-mode",
                    tr!("JVM 参数模式"),
                    &game.custom_args,
                    Some(args),
                    cx,
                ),
                // Drop the editable view on close. The disclosure retains only its height.
                values
                    .jvm_args
                    .iter()
                    .map(|_| {
                        div()
                            .py(ui_length(SPACE_S3))
                            .child(technical_field(
                                "game-jvm-arguments",
                                tr!("JVM 参数"),
                                &game.args,
                                cx,
                            ))
                            .into_any_element()
                    })
                    .collect(),
            )
            .build();
        let options =
            Section::on(surface).child(Panel::new(!desktop).action_row(disclosure, SPACE_S0));
        let options = {
            #[cfg(target_os = "linux")]
            let options = options.child(setting(
                !desktop,
                "preferred-gpu",
                tr!("首选显卡"),
                &game.gpu,
                None,
                cx,
            ));
            options
                .child(setting(
                    !desktop,
                    "game-scheduling",
                    tr!("Java 线程调度"),
                    &game.java_scheduling,
                    None,
                    cx,
                ))
                .child(setting(
                    !desktop,
                    "opengl-renderer",
                    tr!("OpenGL 渲染器"),
                    &game.opengl,
                    None,
                    cx,
                ))
                .child(setting(
                    !desktop,
                    "vulkan-renderer",
                    tr!("Vulkan 驱动"),
                    &game.vulkan,
                    None,
                    cx,
                ))
        };
        let body = column()
            .gap(ui_length(if compact { SPACE_S2 } else { SPACE_S3 }))
            .when(!desktop, |el| el.pt(ui_length(SPACE_S2)))
            .child(identity)
            .child(versions)
            .children(instance.pack.as_ref().map(|pack| {
                let label = format!("{} - {}", pack.record.title, pack.record.version);
                crate::desktop::widgets::configuration_row(tr!("整合包"), label, cx)
            }))
            .child(self.instance_memory(instance, form, cx))
            .child(rows)
            .child(options.disclosure("instance-advanced-body", advanced))
            .children(
                game.error(&self.game_settings, cx)
                    .map(|error| status(error, StatusTone::Danger, cx)),
            );
        let restore =
            Button::labeled_icon("restore-global-game", tr!("全部恢复"), IconName::RotateCcw)
                .variant(ButtonVariant::Ghost)
                .state(ButtonState::disabled_if(overrides == 0))
                .on_click(cx.listener(move |view, _, win, cx| {
                    view.reset_instance_form(win, cx);
                    view.persist_instance_edits(id, win, cx);
                }));
        if !desktop {
            let body = body
                .children(self.pack_update_action(instance, cx))
                .children((overrides != 0).then(|| restore.tile()));
            return page.gutter(SPACE_S4).body(body);
        }

        let footer = row()
            .relative()
            .child(Divider::Top)
            .pt(ui_length(SPACE_S3))
            .child(
                TEXT_CAPTION.apply(
                    div()
                        .text_color(c.text_muted)
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(InlineText::new("instance-override-count").number_in(
                            "count",
                            tr_format!("{} 项单独设置，其余跟随全局", overrides),
                            overrides as u64,
                        )),
                ),
            )
            .child(restore);
        let page = if let Some(update) = self.pack_update_action(instance, cx) {
            page.actions(row().child(update))
        } else {
            page
        };

        page.body(body).footer(footer)
    }
}
