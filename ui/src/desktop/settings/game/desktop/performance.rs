use super::*;
#[cfg(not(target_os = "android"))]
use crate::design_system::ButtonState;
use crate::design_system::{
    IconName, StatusTone, TextareaState,
    chart::LinearGauge,
    content::{
        placement::linked_split,
        text::{TextChange, selection_text},
    },
    palette, resize_content, square_slider, status, technical_field,
};
use crate::minecraft::settings::{MemoryInfo, MemoryMode, MemorySetting};
use bamboo_ui_widgets::settings::Section;

impl AppShell {
    pub(in crate::desktop::settings) fn performance_settings_rows(
        &self,
        width: f32,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<Groups> {
        let settings = &self.game_settings;
        let form = settings.form.as_ref()?;
        let game = &form.game;
        let ui = game.ui.read(cx);
        let api = game.api.read(cx).selected_value().copied().flatten();
        let graphics = self.fold_settings(
            ("graphics-fold", Group::Graphics),
            tr!("图形设置"),
            graphics_api_label(api.unwrap_or(settings.saved.game.api)),
            ui.graphics_open,
            game.ui.clone(),
            |state| &mut state.graphics_open,
            cx,
        );
        let graphics = graphics_options(graphics, self, width, game, cx)
            .disclosure("game-graphics-body", ui.graphics_open);

        let args = game.args.read(cx).value();
        let args_status = if args.trim().is_empty() {
            tr!("未设置")
        } else if args.as_ref() != settings.saved.game.jvm_args.as_str() {
            tr!("待应用")
        } else {
            tr!("自定义")
        };
        let jvm = self
            .fold_settings(
                ("jvm-args-fold", Group::Jvm),
                tr!("高级启动选项"),
                args_status,
                ui.args_open,
                game.ui.clone(),
                |state| &mut state.args_open,
                cx,
            )
            .child({
                expanded()
                    .child(self.setting_editor(
                        "game-jvm-arguments",
                        tr!("JVM 参数"),
                        &game.args,
                        cx,
                    ))
                    .children(
                        jvm_arguments(&args)
                            .err()
                            .map(|error| status(error.to_string(), StatusTone::Danger, cx)),
                    )
            })
            .disclosure("game-args-body", ui.args_open);

        Some(vec![
            (Group::Memory, memory(self, game, width, window, cx)),
            (Group::Runtime, runtime(self, width, game, cx)),
            (Group::Graphics, graphics),
            (Group::Jvm, jvm),
            #[cfg(not(target_os = "android"))]
            (Group::Commands, commands(self, form, cx)),
        ])
    }
}

fn memory(
    view: &AppShell,
    game: &AdvancedForm,
    width: f32,
    window: &Window,
    cx: &Context<AppShell>,
) -> Div {
    let settings = &view.game_settings;
    let state = game.ui.clone();
    let slider = game.slider.clone();
    let host = settings.memory;
    let value = state.read(cx).memory.unwrap_or(settings.saved.game.memory);
    let manual = value.mode == MemoryMode::Manual;
    let picker = PickerBar::segmented(
        "memory-mode",
        tr!("内存分配"),
        &[(None, tr!("自动分配")), (None, tr!("手动分配"))],
        usize::from(manual),
        cx.listener(move |view, index: &usize, window, cx| {
            let mode = if *index == 0 {
                MemoryMode::Auto
            } else {
                MemoryMode::Manual
            };
            if mode == value.mode {
                return;
            }

            let current = slider.read(cx);
            let limit = (value.limit_mib as f32).clamp(current.min_value(), current.max_value());
            slider.update(cx, |s, cx| s.set_value(limit, window, cx));
            state.update(cx, |s, _| {
                s.memory = Some(MemorySetting {
                    mode,
                    limit_mib: limit as u32,
                });
            });
            view.save_global_game(window, cx);
            cx.notify();
        }),
        cx,
    );
    let change = TextChange::new(usize::from(manual));
    let caption = || TEXT_CAPTION.apply(div().text_color(palette(cx).text_muted));
    let amount = |id: &'static str, mib| {
        div()
            .whitespace_nowrap()
            .text_size(ui_length(TEXT_H1.size))
            .line_height(ui_length(TEXT_H1.line_height))
            .font_weight(FontWeight::SEMIBOLD)
            .child(gib_reading(id, mib).together(change))
    };
    let limit = MemoryInfo::allocation(host, value, false);
    let top = SettingRow::line()
        .flex_wrap()
        .child(SettingRow::label(tr!("内存分配"), cx))
        .child(picker);

    let label = if manual {
        tr!("分给游戏")
    } else {
        tr!("原版")
    };
    let primary_label = caption()
        .child(selection_text("allocation-label", label, usize::from(manual)).together(change));
    let primary = amount("allocation-value", limit);
    // The outgoing automatic estimate stays visible during a mode change.
    let automatic = MemorySetting {
        mode: MemoryMode::Auto,
        ..value
    };
    let modded_limit = MemoryInfo::allocation(host, automatic, true);
    let modded = column()
        .items_center()
        .gap_0()
        .child(caption().child(tr!("模组实例")))
        .child(amount("allocation-modded", modded_limit));
    let amounts = if let Some(info) = host {
        // The host's available memory is independent of the slider position.
        let available = amount("allocation-available", info.available_mib);
        linked_split("allocation-readouts", 0.5, primary, available)
            .captions(primary_label, caption().child(tr!("当前可用")))
            .middle(!manual, modded)
            .into_any_element()
    } else {
        row()
            .flex_wrap()
            .child(column().gap_0().child(primary_label).child(primary))
            .children((!manual).then_some(modded))
            .into_any_element()
    };
    let card = view
        .settings_panel(cx)
        .gap(ui_length(SPACE_S2))
        .child(view.setting_row(tr!("内存分配"), top));

    let body = if manual {
        let body = column().w_full().gap(ui_length(SPACE_S2)).child(amounts);
        manual_memory(view, game, host, limit, body, cx)
    } else {
        let room = view.settings_layout().inner_width(width);
        automatic_memory(amounts, host, [limit, modded_limit], room, window, cx)
    };
    card.child(resize_content("memory-layout", body))
}

fn automatic_memory(
    amounts: AnyElement,
    host: Option<MemoryInfo>,
    [vanilla, modded]: [u32; 2],
    room: f32,
    window: &Window,
    cx: &App,
) -> Div {
    let body = column().w_full().gap(ui_length(SPACE_S2));
    let note = tr!("按启动时的可用内存自动调整。");
    let Some(info) = host.filter(|info| info.total_mib > 0) else {
        return body
            .child(amounts)
            .child(TEXT_CAPTION.apply(muted(note, cx)));
    };

    // These are alternative launch budgets, not parts of one allocation.
    // Each gauge uses the same physical capacity as its upper bound.
    let colors = palette(cx);
    let readings = [
        ("vanilla-budget", tr!("原版"), vanilla, colors.accent),
        ("modded-budget", tr!("模组实例"), modded, colors.accent),
        (
            "available-memory",
            tr!("当前可用"),
            info.available_mib,
            colors.text_muted,
        ),
    ];
    // Keep a gauge with its label when the widest translation or value
    // can no longer fit an equal share of the row.
    let scale = f32::from(window.rem_size()) / 16.;
    let mut style = window.text_style();
    let mut measure = |text: &str, size, weight| {
        style.font_weight = weight;
        crate::desktop::staging::line_width(text, size * scale, &style, window).ceil() / scale
    };
    let stacked = readings.iter().any(|(_, label, mib, _)| {
        let name = measure(label, TEXT_CAPTION.size, FontWeight::NORMAL);
        let value = measure(&gib(*mib), TEXT_H1.size, FontWeight::SEMIBOLD);
        name.max(value) * 3. + 2. * logical::SPACE_S2 > room
    });
    let cells = readings.into_iter().map(|(id, label, mib, color)| {
        let gauge = LinearGauge::new(id, f64::from(mib))
            .range(0.0..=f64::from(info.total_mib))
            .accessibility_label(format!("{label} · {}", gib(mib)))
            .color(color)
            .track_color(colors.surface_pressed);
        if stacked {
            let line = row()
                .w_full()
                .flex_wrap()
                .justify_between()
                .child(TEXT_CAPTION.apply(muted(label, cx)))
                .child(TEXT_ACTION.apply(
                    div().child(gib_reading((gpui_kit::ElementId::from(id), "reading"), mib)),
                ));
            column().gap(ui_length(SPACE_S1)).child(line).child(gauge)
        } else {
            div().flex_1().min_w_0().child(gauge)
        }
    });
    let body = if stacked {
        body.children(cells)
    } else {
        body.child(amounts)
            .child(row().w_full().gap(ui_length(SPACE_S2)).children(cells))
    };
    let details = SettingRow::line()
        .min_h(SPACE_S0)
        .flex_wrap()
        .child(muted(note, cx))
        .child(muted(
            format!("{} {}", tr!("总计"), gib(info.total_mib)),
            cx,
        ));
    body.child(TEXT_CAPTION.apply(details))
}

fn manual_memory(
    view: &AppShell,
    game: &AdvancedForm,
    host: Option<MemoryInfo>,
    limit: u32,
    card: Div,
    cx: &Context<AppShell>,
) -> Div {
    let slider = square_slider(&game.slider, &game.slider_focus, tr!("最大游戏内存（MiB）"));
    let card = card.child(view.setting_row(tr!("最大游戏内存（MiB）"), slider));
    let Some(info) = host else {
        return card.child(TEXT_CAPTION.apply(muted(
            tr_format!("分配给游戏 {} - 本机内存读数不可用", gib(limit)),
            cx,
        )));
    };
    let used = info.total_mib.saturating_sub(info.available_mib);
    let details = SettingRow::line()
        .min_h(SPACE_S0)
        .flex_wrap()
        .child(muted(format!("{} {}", tr!("已使用内存"), gib(used)), cx))
        .child(muted(
            format!("{} {}", tr!("总计"), gib(info.total_mib)),
            cx,
        ));
    card.child(TEXT_CAPTION.apply(details))
        .children((limit > info.available_mib).then(|| {
            memory_warning(
                "allocation-excess",
                limit - info.available_mib,
                StatusTone::Warning,
                cx,
            )
        }))
}

fn runtime(view: &AppShell, width: f32, game: &AdvancedForm, cx: &Context<AppShell>) -> Div {
    let manage = Button::labeled_icon(
        "manage-java-from-game",
        tr!("管理 Java"),
        IconName::ArrowUpRight,
    )
    .variant(ButtonVariant::Ghost)
    .on_click(cx.listener(|view, _, window, cx| view.open_java_settings(window, cx)));
    let card = view
        .settings_section(cx)
        .with_symbols()
        .header(
            view.setting_row(
                tr!("管理 Java"),
                row()
                    .w_full()
                    .justify_between()
                    .flex_wrap()
                    .child(heading(tr!("Java 与进程"), cx))
                    .child(manage),
            ),
        )
        .child(view.game_choice_row(
            width,
            Some(IconName::Coffee),
            "game-java-runtime",
            tr!("默认 Java"),
            "",
            &game.java,
            game.java.items(),
            cx,
        ));
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    let card = card.child(view.game_choice_row(
        width,
        Some(IconName::Gauge),
        "game-process-priority",
        tr!("进程优先级"),
        "",
        &game.priority,
        game.priority.items(),
        cx,
    ));
    #[cfg(any(windows, target_os = "linux"))]
    let card = card.child(view.game_choice_row(
        width,
        Some(IconName::Cpu),
        "game-java-scheduling",
        tr!("Java 线程调度"),
        tr!("控制线程在处理器核心上的分配，下次启动时生效。"),
        &game.java_scheduling,
        game.java_scheduling.items(),
        cx,
    ));
    card.build()
}

fn graphics_options(
    fields: Section,
    view: &AppShell,
    width: f32,
    game: &AdvancedForm,
    cx: &App,
) -> Section {
    let scanning = view
        .game_settings
        .platform
        .as_ref()
        .is_some_and(|host| host.vulkan_scanning);
    let fields = fields.child(view.game_choice_row(
        width,
        None,
        "graphics-api",
        tr!("图形 API 优先级"),
        if cfg!(target_os = "android") {
            tr!("自动跟随游戏默认设置。原版 26.4 起优先 Vulkan，不可用时使用所选 OpenGL 渲染器。")
        } else {
            tr!("支持的版本可选择原生 Vulkan。Mesa Zink 在 OpenGL 渲染器中设置。")
        },
        &game.api,
        game.api.items(),
        cx,
    ));
    #[cfg(target_os = "linux")]
    let fields = fields.child(view.game_choice_row(
        width,
        None,
        "preferred-gpu",
        tr!("首选显卡"),
        if scanning {
            tr!("正在检测显卡…")
        } else {
            ""
        },
        &game.gpu,
        game.gpu.items(),
        cx,
    ));
    fields
        .child(view.game_choice_row(
            width,
            None,
            "opengl-renderer",
            tr!("OpenGL 渲染器"),
            if cfg!(target_os = "android") {
                tr!("默认使用 MobileGL。Zink 沿用下方的 Vulkan 驱动设置。")
            } else {
                ""
            },
            &game.opengl,
            game.opengl.items(),
            cx,
        ))
        .child(view.game_choice_row(
            width,
            None,
            "vulkan-renderer",
            tr!("Vulkan 驱动"),
            if scanning {
                tr!("正在检查 Vulkan 驱动…")
            } else if cfg!(target_os = "android") {
                tr!("自动选择优先使用系统驱动。能力不足时尝试兼容的 Mesa 驱动。")
            } else {
                ""
            },
            &game.vulkan,
            game.vulkan.items(),
            cx,
        ))
}

fn expanded() -> Div {
    column()
        .w_full()
        .gap(ui_length(SPACE_S2))
        .py(ui_length(SPACE_S3))
}

impl AppShell {
    fn fold_settings<T: 'static>(
        &self,
        (id, group): (&'static str, Group),
        title: &'static str,
        summary: &'static str,
        open: bool,
        state: Entity<T>,
        field: fn(&mut T) -> &mut bool,
        cx: &Context<AppShell>,
    ) -> Section {
        let action = if open { tr!("收起") } else { tr!("展开") };
        // In a separate MochiListRow, a value without another subtitle goes below the title.
        let contents = SettingRow::control(title, summary, SettingRow::arrow(id, open), cx);
        let trigger = Button::with_content(id, format!("{title} - {action}"), contents).on_click(
            cx.listener(move |view, _, _, cx| {
                let opened = state.update(cx, |state, _| {
                    let open = field(state);
                    *open = !*open;
                    *open
                });
                if opened {
                    view.settings_nav.reveal(group);
                }
                cx.notify();
            }),
        );

        let trigger = self.settings_layout().action_row(trigger, SPACE_S0);
        self.settings_section(cx)
            .child(self.setting_row(title, trigger))
    }

    fn setting_editor(
        &self,
        id: &'static str,
        label: &'static str,
        state: &Entity<TextareaState>,
        cx: &App,
    ) -> TrackedRow {
        self.setting_row(label, technical_field(id, label, state, cx))
    }
}

#[cfg(not(target_os = "android"))]
fn commands(view: &AppShell, form: &GlobalForm, cx: &Context<AppShell>) -> Div {
    let commands = &form.commands;
    let draft = commands.value(cx);
    let changed = draft != view.game_settings.saved.commands;
    let summary = if changed {
        tr!("待应用")
    } else if draft.is_empty() {
        tr!("未启用")
    } else {
        tr!("已启用")
    };
    let open = *commands.open.read(cx);
    view.fold_settings(
        ("game-automation", Group::Commands),
        tr!("启动与退出命令"),
        summary,
        open,
        commands.open.clone(),
        |state| state,
        cx,
    )
    .child({
        let error = draft.validate().err();
        let save = Button::new("apply-launch-commands", tr!("应用更改"))
            .variant(ButtonVariant::Primary)
            .state(ButtonState::disabled_if(!changed || error.is_some()))
            .on_click(cx.listener(|view, _, window, cx| view.apply_commands(window, cx)));
        let hint = |text: &'static str| TEXT_CAPTION.apply(muted(text, cx));

        expanded()
            .child(hint(tr!(
                "在游戏启动前或退出后运行本机程序。安全启动时跳过。"
            )))
            .child(hint(tr!(
                "填写程序绝对路径和参数，用双引号包住含空格的路径。留空即关闭。"
            )))
            .child(view.setting_editor(
                "game-command-before",
                tr!("启动前命令"),
                &commands.before,
                cx,
            ))
            .child(view.setting_editor(
                "game-command-after",
                tr!("退出后命令"),
                &commands.after,
                cx,
            ))
            .children(error.map(|e| status(format!("{e:#}"), StatusTone::Danger, cx)))
            .child(hint(tr!(
                "每条命令最多等待 60 秒。启动前命令失败会中止启动。退出后命令需要启动器保持打开。"
            )))
            .child(view.setting_row(tr!("应用更改"), row().justify_end().child(save)))
    })
    .disclosure("game-automation-body", open)
}
