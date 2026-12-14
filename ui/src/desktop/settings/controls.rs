use std::path::PathBuf;

use bamboo_core::{
    i18n::Locale,
    touch_controls::{
        LookAccelMode, PresetKind, TouchControlsStore, WidgetKind, load_store, save_store,
    },
};
use gpui_kit::base::slider::{SliderEvent, SliderState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Entity, FocusHandle, IntoElement, ParentElement as _, Pixels,
    Styled as _, Window, div, px,
};

use crate::design_system::{
    Button, ButtonState, ButtonVariant, Choice, ControlSize, SelectEvent, SelectFieldState,
    new_select, palette, square_slider, tabs, toggle, tokens::*,
};
use crate::desktop::app_shell::AppShell;
use crate::desktop::widgets::{column, muted, row};

use super::game::{card, menu, setting_group, setting_row};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum ControlSubTab {
    #[default]
    Mode,
    Sensitivity,
    Interaction,
}

#[derive(Clone, Copy)]
enum ControlRange {
    SensX,
    SensY,
    Slop,
    EdgeGuard,
    Deadzone,
}

struct SliderField {
    state: Entity<SliderState>,
    focus: FocusHandle,
}

pub(crate) struct ControlSettings {
    sub_tab: ControlSubTab,
    store: TouchControlsStore,
    profile: Entity<SelectFieldState<String>>,
    sens_x: SliderField,
    sens_y: SliderField,
    slop: SliderField,
    edge_guard: SliderField,
    deadzone: SliderField,
}

pub(super) fn current_language() -> &'static str {
    match Locale::current() {
        Locale::Chinese => "zh-CN",
        Locale::English => "en-US",
    }
}

pub(super) fn controls_file_path() -> Option<PathBuf> {
    #[cfg(target_os = "android")]
    {
        bamboo_core::android::touch_controls_path()
    }
    #[cfg(not(target_os = "android"))]
    {
        Some(
            dirs::config_dir()?
                .join("BambooLauncher")
                .join("touch-controls.json"),
        )
    }
}

pub(super) fn show_controls_tab() -> bool {
    cfg!(target_os = "android") || std::env::var_os("BAMBOO_SHOW_TOUCH_SETTINGS").is_some()
}

fn new_slider(min: f32, max: f32, step: f32, value: f32, cx: &mut App) -> SliderField {
    SliderField {
        state: cx.new(|_| {
            SliderState::new()
                .min(min)
                .max(max)
                .step(step)
                .default_value(value.clamp(min, max))
        }),
        focus: cx.focus_handle(),
    }
}

fn profile_choices(store: &TouchControlsStore) -> Vec<Choice<String>> {
    store
        .profiles
        .iter()
        .map(|item| Choice::new(item.id.clone(), item.name.clone()))
        .collect()
}

impl ControlSettings {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<AppShell>) -> Self {
        let store = load_store(controls_file_path().as_deref(), current_language());
        let active = store.active();
        let profile = new_select(profile_choices(&store), active.id.clone(), window, cx);
        cx.subscribe_in(&profile, window, |view, _, event, window, cx| {
            let SelectEvent::Confirm(Some(id)) = event else {
                return;
            };
            let store = &mut view.controls.store;
            if *id == store.active_profile_id || !store.profiles.iter().any(|item| item.id == *id) {
                return;
            }
            store.active_profile_id.clone_from(id);
            view.controls.sync_sliders(window, cx);
            view.save_touch_controls(cx);
        })
        .detach();
        let look = &active.look;
        let deadzone_pct = active
            .joystick()
            .map(|j| (j.deadzone * 100.0).round())
            .unwrap_or(18.0);

        let sens_x = new_slider(20.0, 300.0, 5.0, (look.sensitivity_x * 100.0).round(), cx);
        let sens_y = new_slider(20.0, 300.0, 5.0, (look.sensitivity_y * 100.0).round(), cx);
        let slop = new_slider(0.0, 8.0, 0.5, look.slop_dp, cx);
        let edge_guard = new_slider(0.0, 24.0, 1.0, look.edge_guard_dp, cx);
        let deadzone = new_slider(8.0, 45.0, 1.0, deadzone_pct, cx);

        for (kind, field) in [
            (ControlRange::SensX, &sens_x),
            (ControlRange::SensY, &sens_y),
            (ControlRange::Slop, &slop),
            (ControlRange::EdgeGuard, &edge_guard),
            (ControlRange::Deadzone, &deadzone),
        ] {
            cx.subscribe_in(&field.state, window, move |view, _, event, _window, cx| {
                if matches!(event, SliderEvent::Release(_)) {
                    view.save_touch_controls(cx);
                    return;
                }
                if let SliderEvent::Change(range) = event {
                    let v = range.end();
                    let active = view.controls.store.active_mut();
                    match kind {
                        ControlRange::SensX => active.look.sensitivity_x = v / 100.0,
                        ControlRange::SensY => active.look.sensitivity_y = v / 100.0,
                        ControlRange::Slop => active.look.slop_dp = v,
                        ControlRange::EdgeGuard => active.look.edge_guard_dp = v,
                        ControlRange::Deadzone => {
                            if let Some(joy) = active.joystick_mut() {
                                joy.deadzone = v / 100.0;
                            }
                        }
                    }
                    cx.notify();
                }
            })
            .detach();
        }

        Self {
            sub_tab: ControlSubTab::Mode,
            store,
            profile,
            sens_x,
            sens_y,
            slop,
            edge_guard,
            deadzone,
        }
    }

    fn sync_profiles(&self, window: &mut Window, cx: &mut Context<AppShell>) {
        self.profile.update(cx, |field, cx| {
            field.set_items(profile_choices(&self.store), window, cx);
            field.set_selected_value(&self.store.active().id, window, cx);
        });
        self.sync_sliders(window, cx);
    }

    fn sync_sliders(&self, window: &mut Window, cx: &mut Context<AppShell>) {
        let active = self.store.active();
        let look = &active.look;
        let deadzone_pct = active
            .joystick()
            .map(|j| (j.deadzone * 100.0).round())
            .unwrap_or(18.0);
        self.sens_x.state.update(cx, |s, cx| {
            s.set_value((look.sensitivity_x * 100.0).round(), window, cx)
        });
        self.sens_y.state.update(cx, |s, cx| {
            s.set_value((look.sensitivity_y * 100.0).round(), window, cx)
        });
        self.slop
            .state
            .update(cx, |s, cx| s.set_value(look.slop_dp, window, cx));
        self.edge_guard
            .state
            .update(cx, |s, cx| s.set_value(look.edge_guard_dp, window, cx));
        self.deadzone
            .state
            .update(cx, |s, cx| s.set_value(deadzone_pct, window, cx));
    }
}

impl AppShell {
    pub(super) fn reload_touch_controls(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.controls.store = load_store(controls_file_path().as_deref(), current_language());
        self.controls.sync_profiles(window, cx);
        cx.notify();
    }

    fn save_touch_controls(&mut self, cx: &mut Context<Self>) {
        self.controls.store.sanitize(current_language());
        if let Some(path) = controls_file_path()
            && let Err(error) = save_store(&path, &self.controls.store)
        {
            self.notify_error(
                tr_format!("保存触控布局失败 - {error:#}", error = error),
                cx,
            );
        }
        cx.notify();
    }

    fn share_touch_profile(&mut self, cx: &mut Context<Self>) {
        let result = self.controls.store.export_active_json().and_then(|json| {
            #[cfg(target_os = "android")]
            {
                bamboo_core::android::share_profile(&json, &self.controls.store.active().name)
            }
            #[cfg(not(target_os = "android"))]
            {
                cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(json));
                self.notify_success(tr!("已复制方案 JSON 到剪贴板"), cx);
                Ok(())
            }
        });
        if let Err(error) = result {
            self.notify_error(tr_format!("无法分享方案 - {error:#}", error = error), cx);
        }
    }

    fn delete_touch_profile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.controls.store.can_delete_active() {
            return;
        }
        let active = self.controls.store.active();
        let id = active.id.clone();
        self.confirm(
            tr!("删除方案"),
            tr_format!(
                "删除「{}」？此操作无法撤销。使用该方案的实例将跟随当前方案。",
                active.name
            ),
            Vec::new(),
            tr!("删除方案"),
            ButtonVariant::Danger,
            window,
            cx,
            move |view, window, cx| {
                let mut updated = view.controls.store.clone();
                let result = updated.delete_active(&id).and_then(|()| {
                    let path = controls_file_path()
                        .ok_or_else(|| anyhow::anyhow!("touch controls path unavailable"))?;
                    save_store(&path, &updated)
                });
                if let Err(error) = result {
                    view.notify_error(tr_format!("无法删除方案 - {error:#}", error = error), cx);
                    return;
                }
                view.controls.store = updated;
                view.controls.sync_profiles(window, cx);
                view.notify_success(tr!("已删除方案"), cx);
            },
        );
    }

    fn open_touch_layout_editor(&mut self, cx: &mut Context<Self>) {
        #[cfg(target_os = "android")]
        {
            let result = (|| -> anyhow::Result<()> {
                let path = controls_file_path()
                    .ok_or_else(|| anyhow::anyhow!("touch controls path unavailable"))?;
                let language = current_language();
                if !path.try_exists()? {
                    // Seed the native editor once, including any existing Lua layout.
                    save_store(&path, &load_store(Some(&path), language))?;
                }
                bamboo_core::android::open_layout_editor(&path, language)
            })();
            if let Err(error) = result {
                self.notify_error(
                    tr_format!("无法打开布局编辑器 - {error:#}", error = error),
                    cx,
                );
            }
        }
        #[cfg(not(target_os = "android"))]
        {
            self.notify_message(tr!("全屏拖拽布局编辑器在 Android 设备上可用。"), cx);
        }
    }

    pub(super) fn controls_actions(&self, cx: &Context<Self>) -> impl IntoElement {
        row()
            .gap(SPACE_S2)
            .child(
                Button::new("controls-refresh", tr!("重新加载"))
                    .variant(ButtonVariant::Outline)
                    .tile()
                    .size(ControlSize::Small)
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.reload_touch_controls(window, cx);
                    })),
            )
            .child(
                Button::new("controls-open-editor-top", tr!("自定义按键布局"))
                    .variant(ButtonVariant::Primary)
                    .tile()
                    .size(ControlSize::Small)
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.open_touch_layout_editor(cx);
                    })),
            )
    }

    pub(super) fn controls_page(&self, width: Pixels, cx: &Context<Self>) -> impl IntoElement {
        let surface = self.appearance.workspace_surface(cx);
        // Three previews need room for two button clusters and a centre crosshair.
        let preset_min = if cfg!(target_os = "android") {
            px(180.) * 3. + SPACE_S3 * 2. + DESKTOP_MAIN_PADDING * 2.
        } else {
            px(760.)
        };
        let narrow = width < preset_min * self.appearance.ui_scale();
        let sub_tabs = [
            (ControlSubTab::Mode, tr!("操作模式")),
            (ControlSubTab::Sensitivity, tr!("视角灵敏度")),
            (ControlSubTab::Interaction, tr!("按键与交互")),
        ];
        let active_sub = sub_tabs
            .iter()
            .position(|(tab, _)| *tab == self.controls.sub_tab)
            .unwrap_or(0);

        column()
            .gap(if cfg!(target_os = "android") {
                SPACE_S2
            } else {
                SPACE_S4
            })
            .child(tabs(
                "controls-sub-tabs",
                &sub_tabs.map(|(_, label)| label),
                active_sub,
                self.appearance.workspace_surface_opacity(),
                cx.listener(move |view, index: &usize, _, cx| {
                    view.controls.sub_tab = sub_tabs[*index].0;
                    cx.notify();
                }),
                cx,
            ))
            .when(self.controls.sub_tab == ControlSubTab::Mode, |col| {
                col.child(self.controls_mode_section(narrow, surface, cx))
            })
            .when(self.controls.sub_tab == ControlSubTab::Sensitivity, |col| {
                col.child(self.controls_sensitivity_section(surface, cx))
            })
            .when(self.controls.sub_tab == ControlSubTab::Interaction, |col| {
                col.child(self.controls_interaction_section(surface, cx))
            })
    }

    fn controls_mode_section(
        &self,
        narrow: bool,
        surface: gpui_kit::Hsla,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let colors = palette(cx);
        let active = self.controls.store.active();
        let presets = [
            (
                PresetKind::TwoFinger,
                tr!("经典二指"),
                tr!("左半屏浮动摇杆（上推锁疾跑）+ 右手按键拖动转视角，上手最顺滑。"),
            ),
            (
                PresetKind::FourFinger,
                tr!("四指爪"),
                tr!("固定摇杆 + 左上挖/放 + 右上跳/蹲，右下整块留给纯瞄准。"),
            ),
            (
                PresetKind::ClassicDpad,
                tr!("滑切十字键"),
                tr!("传统 WASD 方块支持单指滑切不断触，兼顾旧操作习惯。"),
            ),
        ];

        let preset_cards = div()
            .flex()
            .gap(SPACE_S3)
            .when_else(narrow, |d| d.flex_col(), |d| d.flex_row())
            .children(presets.into_iter().map(|(kind, title, desc)| {
                let selected = active.preset == kind;
                let preview = preset_schematic(kind, selected, cx);
                column()
                    .when_else(narrow, |card| card.w_full(), |card| card.flex_1())
                    .bg(surface)
                    .border(STROKE_DIVIDER)
                    .border_color(if selected {
                        colors.accent
                    } else {
                        colors.border
                    })
                    .p(if cfg!(target_os = "android") {
                        SPACE_S2
                    } else {
                        SPACE_S3
                    })
                    .gap(if cfg!(target_os = "android") {
                        SPACE_S1
                    } else {
                        SPACE_S2
                    })
                    .child(preview)
                    .child(
                        row()
                            .justify_between()
                            .items_center()
                            .child(TEXT_LABEL.apply(div().child(title)))
                            .children(selected.then(|| {
                                div()
                                    .px(SPACE_S2)
                                    .line_height(ui_length(TEXT_LABEL.line_height))
                                    .flex_shrink_0()
                                    .bg(colors.accent)
                                    .text_color(colors.on_accent)
                                    .text_size(px(11.))
                                    .child(tr!("当前"))
                            })),
                    )
                    .child(muted(desc, cx).flex_grow(1.))
                    .child(
                        Button::new(
                            match kind {
                                PresetKind::TwoFinger => "preset-two-finger",
                                PresetKind::FourFinger => "preset-four-finger",
                                PresetKind::ClassicDpad => "preset-classic-dpad",
                                PresetKind::Custom => "preset-custom",
                            },
                            if selected {
                                tr!("已启用")
                            } else {
                                tr!("切换为此模式")
                            },
                        )
                        .tile()
                        .variant(ButtonVariant::Outline)
                        .selected_on_panel(selected, surface)
                        .size(ControlSize::Small)
                        .on_click(cx.listener(
                            move |view, _, window, cx| {
                                view.controls.store.select_preset(kind, current_language());
                                view.controls.sync_profiles(window, cx);
                                view.save_touch_controls(cx);
                            },
                        )),
                    )
            }));

        let profile_actions = row()
            .child(
                Button::new("controls-duplicate", tr!("复制当前方案"))
                    .tile()
                    .size(ControlSize::Small)
                    .variant(ButtonVariant::Outline)
                    .on_click(cx.listener(|view, _, window, cx| {
                        match view.controls.store.duplicate_active(current_language()) {
                            Ok(_) => {
                                view.controls.sync_profiles(window, cx);
                                view.save_touch_controls(cx);
                            }
                            Err(error) => view.notify_error(error.to_string(), cx),
                        }
                    })),
            )
            .child(
                Button::new("controls-share", tr!("分享方案"))
                    .tile()
                    .size(ControlSize::Small)
                    .variant(ButtonVariant::Outline)
                    .on_click(cx.listener(|view, _, _, cx| view.share_touch_profile(cx))),
            )
            .child(
                Button::new("controls-reset", tr!("重置当前方案"))
                    .tile()
                    .size(ControlSize::Small)
                    .variant(ButtonVariant::DangerOutline)
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.controls
                            .store
                            .reset_active_to_preset(current_language());
                        view.controls.sync_profiles(window, cx);
                        view.save_touch_controls(cx);
                    })),
            )
            .child(
                Button::new("controls-delete", tr!("删除方案"))
                    .tile()
                    .size(ControlSize::Small)
                    .variant(ButtonVariant::DangerOutline)
                    .state(ButtonState::disabled_if(
                        !self.controls.store.can_delete_active(),
                    ))
                    .on_click(
                        cx.listener(|view, _, window, cx| view.delete_touch_profile(window, cx)),
                    ),
            );

        let widget_summary = tr_format!(
            "当前包含 {count} 个自定义控件。游戏内点击齿轮，在「触控」中编辑布局。",
            count = active.widgets.len()
        );

        column().gap(SPACE_S4).child(preset_cards).child(
            card(surface, cx)
                .child(setting_row(
                    tr!("布局方案"),
                    &widget_summary,
                    menu(
                        "controls-profile",
                        tr!("布局方案"),
                        &self.controls.profile,
                        cx,
                    ),
                    cx,
                ))
                .child(setting_group(tr!("方案管理"), "", profile_actions, cx)),
        )
    }

    fn controls_sensitivity_section(
        &self,
        surface: gpui_kit::Hsla,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let look = &self.controls.store.active().look;
        let accel_modes = row().children(
            [
                (LookAccelMode::Fixed, "accel-fixed", tr!("固定速度")),
                (LookAccelMode::Distance, "accel-distance", tr!("距离加速")),
                (LookAccelMode::Speed, "accel-speed", tr!("速度加速")),
            ]
            .map(|(mode, id, label)| {
                Button::new(id, label)
                    .tile()
                    .variant(ButtonVariant::Outline)
                    .selected_on_panel(look.accel_mode == mode, surface)
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.controls.store.active_mut().look.accel_mode = mode;
                        view.save_touch_controls(cx);
                    }))
            }),
        );

        card(surface, cx)
            .child(setting_row(
                tr!("水平灵敏度（X 轴）"),
                tr!("按屏幕物理 dp 归一化，换不同分辨率设备手感保持一致。"),
                slider_with_value(
                    &self.controls.sens_x,
                    tr!("水平灵敏度"),
                    format!("{:.0}%", look.sensitivity_x * 100.0),
                ),
                cx,
            ))
            .child(setting_row(
                tr!("垂直灵敏度（Y 轴）"),
                tr!("可独立调低垂直灵敏度以方便水平跟枪与建桥。"),
                slider_with_value(
                    &self.controls.sens_y,
                    tr!("垂直灵敏度"),
                    format!("{:.0}%", look.sensitivity_y * 100.0),
                ),
                cx,
            ))
            .child(setting_group(
                tr!("转向加速模式"),
                tr!("固定速度最跟手；速度加速适合小幅精瞄 + 快速 180° 转身。"),
                accel_modes,
                cx,
            ))
            .child(setting_row(
                tr!("反转 Y 轴"),
                tr!("向上滑动向下看，向下滑动向上看。"),
                toggle(
                    "controls-invert-y",
                    tr!("反转 Y 轴"),
                    look.invert_y,
                    false,
                    cx.listener(|view, checked, _, cx| {
                        view.controls.store.active_mut().look.invert_y = *checked;
                        view.save_touch_controls(cx);
                    }),
                ),
                cx,
            ))
            .child(setting_row(
                tr!("视角起滑死区"),
                tr!("过滤轻触手指微颤，设为 0 则触屏即刻响应。"),
                slider_with_value(
                    &self.controls.slop,
                    tr!("视角起滑死区"),
                    format!("{:.1} dp", look.slop_dp),
                ),
                cx,
            ))
            .child(setting_row(
                tr!("左半屏禁止抢占视角"),
                tr!("防止左手按偏摇杆或移动键时锁死右手划屏转视角。"),
                toggle(
                    "controls-left-block-look",
                    tr!("左半屏禁止抢占视角"),
                    look.left_zone_blocks_look,
                    false,
                    cx.listener(|view, checked, _, cx| {
                        view.controls.store.active_mut().look.left_zone_blocks_look = *checked;
                        view.save_touch_controls(cx);
                    }),
                ),
                cx,
            ))
            .child(setting_row(
                tr!("多指视角无缝接力"),
                tr!("主视角手指抬起时，屏幕上的备用手指平滑接管转视角不断触。"),
                toggle(
                    "controls-camera-handoff",
                    tr!("多指视角无缝接力"),
                    look.camera_handoff,
                    false,
                    cx.listener(|view, checked, _, cx| {
                        view.controls.store.active_mut().look.camera_handoff = *checked;
                        view.save_touch_controls(cx);
                    }),
                ),
                cx,
            ))
    }

    fn controls_interaction_section(
        &self,
        surface: gpui_kit::Hsla,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let active = self.controls.store.active();
        let look = &active.look;
        let joystick = active.joystick();
        let any_drag_look = active
            .widgets
            .iter()
            .any(|w| w.kind == WidgetKind::Button && w.drag_look);

        let mut panel = card(surface, cx);

        if let Some(joy) = joystick {
            let floating = joy.floating;
            let sprint_lock = joy.sprint_lock;
            let deadzone_pct = joy.deadzone * 100.0;
            panel = panel
                .child(setting_row(
                    tr!("摇杆定位方式"),
                    tr!("浮动模式在左半屏任意落点生成圆心，几乎不会按空。"),
                    row()
                        .gap(SPACE_S2)
                        .child(
                            Button::new("joy-floating", tr!("浮动跟随"))
                                .tile()
                                .variant(ButtonVariant::Outline)
                                .selected_on_panel(floating, surface)
                                .on_click(cx.listener(|view, _, _, cx| {
                                    if let Some(j) = view.controls.store.active_mut().joystick_mut()
                                    {
                                        j.floating = true;
                                    }
                                    view.save_touch_controls(cx);
                                })),
                        )
                        .child(
                            Button::new("joy-fixed", tr!("固定圆心"))
                                .tile()
                                .variant(ButtonVariant::Outline)
                                .selected_on_panel(!floating, surface)
                                .on_click(cx.listener(|view, _, _, cx| {
                                    if let Some(j) = view.controls.store.active_mut().joystick_mut()
                                    {
                                        j.floating = false;
                                    }
                                    view.save_touch_controls(cx);
                                })),
                        ),
                    cx,
                ))
                .child(setting_row(
                    tr!("上推锁定疾跑"),
                    tr!("将摇杆推过上方锁定区后松手保持自动奔跑，再次触碰摇杆解除。"),
                    toggle(
                        "controls-sprint-lock",
                        tr!("上推锁定疾跑"),
                        sprint_lock,
                        false,
                        cx.listener(|view, checked, _, cx| {
                            if let Some(j) = view.controls.store.active_mut().joystick_mut() {
                                j.sprint_lock = *checked;
                            }
                            view.save_touch_controls(cx);
                        }),
                    ),
                    cx,
                ))
                .child(setting_row(
                    tr!("摇杆中心死区"),
                    tr!("死区以内不输出方向键，防止微漂移。"),
                    slider_with_value(
                        &self.controls.deadzone,
                        tr!("摇杆中心死区"),
                        format!("{deadzone_pct:.0}%"),
                    ),
                    cx,
                ));
        }

        panel
            .child(setting_row(
                tr!("动作键拖动转视角"),
                tr!("按住「挖」「放」「跳」时拖动同一根手指即可同步压枪/转头。"),
                toggle(
                    "controls-batch-drag-look",
                    tr!("动作键拖动转视角"),
                    any_drag_look,
                    false,
                    cx.listener(|view, checked, _, cx| {
                        for w in &mut view.controls.store.active_mut().widgets {
                            if w.kind == WidgetKind::Button && matches!(w.binding, -1 | -2 | 32) {
                                w.drag_look = *checked;
                            }
                        }
                        view.save_touch_controls(cx);
                    }),
                ),
                cx,
            ))
            .child(setting_row(
                tr!("菜单/背包辅助按键"),
                tr!("打开背包或箱子时自动显示 Shift（快捷转移）、拆分（右键）与 Esc。"),
                toggle(
                    "controls-menu-assist",
                    tr!("菜单/背包辅助按键"),
                    look.menu_assist_enabled,
                    false,
                    cx.listener(|view, checked, _, cx| {
                        view.controls.store.active_mut().look.menu_assist_enabled = *checked;
                        view.save_touch_controls(cx);
                    }),
                ),
                cx,
            ))
            .child(setting_row(
                tr!("边缘防误触保护"),
                tr!("忽略贴近屏幕左右边缘空白区域的掌心误触（不影响边角按键）。"),
                slider_with_value(
                    &self.controls.edge_guard,
                    tr!("边缘防误触保护"),
                    format!("{:.0} dp", look.edge_guard_dp),
                ),
                cx,
            ))
    }
}

fn slider_with_value(
    field: &SliderField,
    label: impl Into<gpui_kit::SharedString>,
    value: String,
) -> impl IntoElement {
    row()
        .gap(SPACE_S3)
        .items_center()
        .child(
            div()
                .w(px(164.))
                .child(square_slider(&field.state, &field.focus, label)),
        )
        .child(div().w(px(54.)).text_right().child(value))
}

/// Miniature FPS schematic preview for each control preset card.
fn preset_schematic(kind: PresetKind, selected: bool, cx: &App) -> impl IntoElement {
    let colors = palette(cx);
    let accent = if selected {
        colors.accent
    } else {
        colors.border
    };
    let unit = |value: f32| px(value) / SHELL_SCALE;
    let dot = |size: f32, circle: bool| {
        div()
            .w(unit(size))
            .h(unit(size))
            .border(STROKE_DIVIDER)
            .border_color(accent)
            .when(circle, |d| d.rounded_full())
    };

    div()
        .relative()
        .w_full()
        .h(unit(86.))
        .when(cfg!(target_os = "android"), |preview| {
            preview.max_w(px(180.)).mx_auto()
        })
        .border(STROKE_DIVIDER)
        .border_color(colors.border)
        .overflow_hidden()
        .child(
            // Subtle center crosshair
            div()
                .absolute()
                .left(unit(0.))
                .right(unit(0.))
                .top(unit(39.))
                .flex()
                .justify_center()
                .child(div().w(unit(8.)).h(unit(2.)).bg(colors.border)),
        )
        .when(kind == PresetKind::TwoFinger, |canvas| {
            canvas
                .child(
                    div()
                        .absolute()
                        .left(unit(12.))
                        .bottom(unit(10.))
                        .child(dot(34., true)),
                )
                .child(
                    div()
                        .absolute()
                        .right(unit(36.))
                        .bottom(unit(10.))
                        .child(dot(18., true)),
                )
                .child(
                    div()
                        .absolute()
                        .right(unit(10.))
                        .bottom(unit(14.))
                        .child(dot(16., true)),
                )
                .child(
                    div()
                        .absolute()
                        .right(unit(12.))
                        .bottom(unit(36.))
                        .child(dot(16., true)),
                )
                .child(
                    div()
                        .absolute()
                        .right(unit(36.))
                        .bottom(unit(34.))
                        .child(dot(14., true)),
                )
        })
        .when(kind == PresetKind::FourFinger, |canvas| {
            canvas
                .child(
                    div()
                        .absolute()
                        .left(unit(12.))
                        .bottom(unit(10.))
                        .child(dot(32., true)),
                )
                .child(
                    div()
                        .absolute()
                        .left(unit(12.))
                        .top(unit(10.))
                        .child(dot(18., true)),
                )
                .child(
                    div()
                        .absolute()
                        .left(unit(34.))
                        .top(unit(10.))
                        .child(dot(16., true)),
                )
                .child(
                    div()
                        .absolute()
                        .right(unit(12.))
                        .top(unit(10.))
                        .child(dot(18., true)),
                )
                .child(
                    div()
                        .absolute()
                        .right(unit(34.))
                        .top(unit(10.))
                        .child(dot(14., true)),
                )
                .child(
                    div()
                        .absolute()
                        .right(unit(12.))
                        .bottom(unit(10.))
                        .child(dot(14., false)),
                )
        })
        .when(kind == PresetKind::ClassicDpad, |canvas| {
            canvas
                .child(
                    div()
                        .absolute()
                        .left(unit(26.))
                        .bottom(unit(28.))
                        .child(dot(14., false)),
                )
                .child(
                    div()
                        .absolute()
                        .left(unit(10.))
                        .bottom(unit(12.))
                        .child(dot(14., false)),
                )
                .child(
                    div()
                        .absolute()
                        .left(unit(26.))
                        .bottom(unit(12.))
                        .child(dot(14., false)),
                )
                .child(
                    div()
                        .absolute()
                        .left(unit(42.))
                        .bottom(unit(12.))
                        .child(dot(14., false)),
                )
                .child(
                    div()
                        .absolute()
                        .right(unit(32.))
                        .bottom(unit(10.))
                        .child(dot(16., true)),
                )
                .child(
                    div()
                        .absolute()
                        .right(unit(10.))
                        .bottom(unit(10.))
                        .child(dot(16., true)),
                )
                .child(
                    div()
                        .absolute()
                        .right(unit(10.))
                        .bottom(unit(32.))
                        .child(dot(16., true)),
                )
        })
}
