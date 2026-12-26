use bamboo_core::touch_controls::{
    LookAccelMode, PresetKind, TouchControlsStore, WidgetKind, load_store, save_store,
};
use gpui_kit::base::slider::{SliderEvent, SliderState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Entity, FocusHandle, IntoElement, ParentElement as _, Pixels,
    Styled as _, Window, div, px,
};

use crate::design_system::{
    Button, ButtonState, ButtonVariant, Choice, ControlSize, IconName, SelectEvent,
    SelectFieldState, icon, new_select, palette, segmented, square_slider, toggle, tokens::*,
};
use crate::desktop::app_shell::AppShell;
use crate::desktop::widgets::{column, muted, row};

#[cfg(target_os = "android")]
use super::game::menu;
#[cfg(not(target_os = "android"))]
use super::{cards, menus};

pub(super) fn setting_row(
    title: &'static str,
    description: &str,
    control: impl IntoElement,
    cx: &App,
) -> gpui_kit::Div {
    super::game::setting_row(title, description, control, cx)
        .border_t(px(0.))
        .when(cfg!(target_os = "android"), |el| {
            el.gap(ui_length(SPACE_S2))
        })
}

fn setting_group(
    title: &'static str,
    description: &str,
    controls: gpui_kit::Div,
    cx: &App,
) -> gpui_kit::Div {
    super::game::setting_group(title, description, controls, cx)
        .border_t(px(0.))
        .py(ui_length(SPACE_S1))
}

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

pub(super) use bamboo_ui_settings::controls::*;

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
    #[cfg(target_os = "android")]
    pub(super) fn section(&self) -> usize {
        self.sub_tab as usize
    }

    #[cfg(target_os = "android")]
    pub(super) fn layout_name(&self) -> &str {
        &self.store.active().name
    }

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

    fn reset_touch_profile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut updated = self.controls.store.clone();
        updated.reset_active_to_preset(current_language());
        let active = self.controls.store.active();
        if updated.active() == active {
            self.notify_message(tr!("当前方案已是默认设置。"), cx);
            return;
        }

        let mut details = Vec::new();
        if active.preset == PresetKind::Custom {
            details.push(tr!("自定义方案将恢复为经典二指。").to_owned());
        }

        self.confirm(
            tr!("重置当前方案"),
            tr_format!(
                "重置「{}」？当前方案的按键和灵敏度更改将丢失。",
                active.name
            ),
            details,
            tr!("重置当前方案"),
            ButtonVariant::Danger,
            window,
            cx,
            move |view, window, cx| {
                if view.controls.store.active_profile_id != updated.active_profile_id {
                    return;
                }

                let result = controls_file_path()
                    .ok_or_else(|| anyhow::anyhow!(tr!("保存目录无效")))
                    .and_then(|path| save_store(&path, &updated));
                if let Err(error) = result {
                    view.notify_error(
                        tr_format!("保存触控布局失败 - {error:#}", error = error),
                        cx,
                    );
                    return;
                }

                view.controls.store = updated;
                view.controls.sync_profiles(window, cx);
                cx.notify();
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

    #[cfg(not(target_os = "android"))]
    pub(super) fn controls_actions(&self, cx: &Context<Self>) -> impl IntoElement {
        Button::labeled_icon("controls-refresh", tr!("重新加载"), IconName::RefreshCw)
            .tile()
            .variant(ButtonVariant::Outline)
            .on_click(cx.listener(|view, _, window, cx| view.reload_touch_controls(window, cx)))
    }

    #[cfg(target_os = "android")]
    fn controls_actions(&self, cx: &Context<Self>) -> gpui_kit::Div {
        let refresh = Button::icon_only("controls-refresh", tr!("重新加载"), IconName::RefreshCw);

        row()
            .gap(ui_length(SPACE_S2))
            .flex_none()
            .child(
                refresh
                    .variant(ButtonVariant::Outline)
                    .fill_height(BUTTON_MEDIUM)
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.reload_touch_controls(window, cx);
                    })),
            )
            .child(
                Button::new("controls-open-editor-top", tr!("自定义按键布局"))
                    .variant(ButtonVariant::Primary)
                    .min_width(METRIC_SETTINGS_ACTION)
                    .fill_height(BUTTON_MEDIUM)
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.open_touch_layout_editor(cx);
                    })),
            )
    }

    /// The sections and the two layout actions share one row where it fits.
    #[cfg(target_os = "android")]
    pub(super) fn controls_toolbar(&self, width: f32, cx: &Context<Self>) -> gpui_kit::Div {
        let english = crate::i18n::Locale::current() == crate::i18n::Locale::English;
        let actions = if english { 224. } else { 176. };
        let needed = if english { 336. } else { 262. };
        let actions_row = self.controls_actions(cx);

        if width < needed + actions {
            return column()
                .flex_none()
                .w_full()
                .gap(ui_length(SPACE_S2))
                .child(self.controls_selector(width, cx))
                .child(actions_row.justify_end());
        }

        row()
            .flex_none()
            .w_full()
            .justify_between()
            .gap(ui_length(SPACE_S2))
            .child(self.controls_selector(width - actions, cx).w_auto())
            .child(actions_row)
    }

    #[cfg(target_os = "android")]
    fn controls_selector(&self, width: f32, cx: &Context<Self>) -> gpui_kit::Div {
        use crate::desktop::staging::{face, subtle_material};
        use gpui_kit::{InteractiveElement as _, Role, StatefulInteractiveElement as _};

        let english = crate::i18n::Locale::current() == crate::i18n::Locale::English;
        let slots = if english {
            [88., 102., 136.]
        } else {
            [76., 88., 88.]
        };
        let available = (width - 2. * logical::SPACE_S1).max(1.);
        // Fill the pane so the tabs line up with the card below them.
        let fit = (available / slots.iter().sum::<f32>()).min(1.5);
        let items = [
            (ControlSubTab::Mode, tr!("操作模式")),
            (ControlSubTab::Sensitivity, tr!("视角灵敏度")),
            (ControlSubTab::Interaction, tr!("按键与交互")),
        ];

        // A single line of measured targets stays outside the vertical scroll view.
        let fill = self.appearance.workspace_surface(cx);
        let strip = subtle_material(row(), fill, 1., palette(cx))
            .id("controls-sub-tabs")
            .role(Role::Group)
            .aria_label(tr!("操作与布局"))
            .gap_0()
            .p(ui_length(SPACE_S1))
            .children(items.into_iter().enumerate().map(|(index, (tab, label))| {
                let size = (slots[index] * fit, 36.);
                let active = tab == self.controls.sub_tab;
                face(
                    ("controls-sub-tab", index),
                    label,
                    size,
                    active,
                    cx,
                    move |_, _, _| {
                        row()
                            .justify_center()
                            .text_center()
                            .whitespace_normal()
                            .text_size(ui_length(TEXT_CAPTION.size))
                            .line_height(ui_length(TEXT_CAPTION.line_height))
                            .child(label)
                    },
                )
                .size(ControlSize::Small)
                .on_click(cx.listener(move |view, _, _, cx| {
                    if view.controls.sub_tab != tab {
                        view.controls.sub_tab = tab;
                        crate::desktop::widgets::reset_scroll(&view.settings_scroll);
                        cx.notify();
                    }
                }))
            }));

        row().flex_none().w_full().child(strip)
    }

    pub(super) fn controls_page(&self, width: Pixels, cx: &Context<Self>) -> impl IntoElement {
        let width = f32::from(width) / self.appearance.ui_scale();
        #[cfg(not(target_os = "android"))]
        let sub_tabs = [
            (ControlSubTab::Mode, tr!("操作模式")),
            (ControlSubTab::Sensitivity, tr!("视角灵敏度")),
            (ControlSubTab::Interaction, tr!("按键与交互")),
        ];
        #[cfg(not(target_os = "android"))]
        let active_sub = sub_tabs
            .iter()
            .position(|(tab, _)| *tab == self.controls.sub_tab)
            .unwrap_or(0);

        #[cfg(not(target_os = "android"))]
        let selector = crate::design_system::tabs(
            "controls-sub-tabs",
            &sub_tabs.map(|(_, label)| label),
            active_sub,
            self.appearance.workspace_surface_opacity(),
            cx.listener(move |view, index: &usize, _, cx| {
                view.controls.sub_tab = sub_tabs[*index].0;
                crate::desktop::widgets::reset_scroll(&view.settings_scroll);
                cx.notify();
            }),
            cx,
        )
        .into_any_element();
        #[cfg(target_os = "android")]
        let page = column().w_full().flex_none();
        #[cfg(not(target_os = "android"))]
        let page = cards::stack().child(cards::panel(cx).py(ui_length(SPACE_S1)).child(selector));

        page.when(self.controls.sub_tab == ControlSubTab::Mode, |col| {
            col.child(self.controls_mode_section(width, cx))
        })
        .when(self.controls.sub_tab == ControlSubTab::Sensitivity, |col| {
            col.child(self.controls_sensitivity_section(cx))
        })
        .when(self.controls.sub_tab == ControlSubTab::Interaction, |col| {
            col.child(self.controls_interaction_section(cx))
        })
    }

    fn controls_panel(&self, glyph: IconName, title: &'static str, cx: &App) -> gpui_kit::Div {
        #[cfg(target_os = "android")]
        {
            let _ = (glyph, title);
            self.settings_panel(cx).gap(ui_length(SPACE_TIGHT))
        }

        #[cfg(not(target_os = "android"))]
        {
            // The selected tab already names the section.
            let _ = (glyph, title);
            cards::panel(cx).gap(ui_length(SPACE_TIGHT))
        }
    }

    fn controls_mode_section(&self, width: f32, cx: &Context<Self>) -> impl IntoElement {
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

        let scale = self.appearance.ui_scale();
        let cards = cfg!(target_os = "android") && width >= 308.;
        let container = if cards {
            row()
                .w_full()
                .items_stretch()
                .gap(ui_length(SPACE_S1))
                .p(ui_length(SPACE_TIGHT))
                .map(|modes| {
                    let fill = self.appearance.workspace_surface(cx);
                    crate::desktop::staging::subtle_material(modes, fill, 1., colors)
                })
        } else {
            self.controls_panel(IconName::Hand, tr!("操作模式"), cx)
        };

        let modes = container.children(presets.into_iter().enumerate().map(
            |(index, (kind, title, desc))| {
                let selected = active.preset == kind;
                let id = match kind {
                    PresetKind::TwoFinger => "preset-two-finger",
                    PresetKind::FourFinger => "preset-four-finger",
                    PresetKind::ClassicDpad => "preset-classic-dpad",
                    PresetKind::Custom => "preset-custom",
                };
                let select = cx.listener(move |view, _, window, cx| {
                    if view.controls.store.active().preset != kind {
                        view.controls.store.select_preset(kind, current_language());
                        view.controls.sync_profiles(window, cx);
                        view.save_touch_controls(cx);
                    }
                });

                if cards {
                    let content = preset_tile(kind, title, selected, scale, cx);
                    let choice = Button::with_content(id, format!("{title} - {desc}"), content)
                        .tile()
                        .full_width()
                        .variant(ButtonVariant::Ghost)
                        .padding(SPACE_S0, SPACE_S0)
                        .selected_in_content(selected)
                        .on_click(select);
                    return div().flex_1().min_w_0().flex().child(choice);
                }

                let content = row()
                    .w_full()
                    .when(width >= 440., |r| {
                        r.child(
                            div()
                                .w(METRIC_PRESET_PREVIEW * scale)
                                .flex_shrink_0()
                                .child(preset_schematic(kind, selected, scale, cx)),
                        )
                    })
                    .child(
                        column()
                            .flex_1()
                            .gap(SPACE_S1)
                            .child(TEXT_LABEL.apply(div().child(title)))
                            .child(TEXT_CAPTION.apply(muted(desc, cx).whitespace_normal())),
                    )
                    .child(
                        div()
                            .w(SPACE_S4)
                            .flex_shrink_0()
                            .text_color(colors.accent)
                            .children(selected.then(|| icon(IconName::Check))),
                    );

                div()
                    .when(index > 0, |d| {
                        d.border_t(STROKE_DIVIDER)
                            .border_color(self.appearance.workspace_divider(cx))
                    })
                    .child(
                        Button::with_content(id, format!("{title} - {desc}"), content)
                            .tile()
                            .full_width()
                            .variant(ButtonVariant::Ghost)
                            .padding(SPACE_S2, SPACE_S2)
                            .selected_row(selected)
                            .on_click(select),
                    )
            },
        ));

        let action_size = ControlSize::Medium;
        let profile_actions = [
            Button::new("controls-duplicate", tr!("复制当前方案"))
                .tile()
                .size(action_size)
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
            Button::new("controls-share", tr!("分享方案"))
                .tile()
                .size(action_size)
                .variant(ButtonVariant::Outline)
                .on_click(cx.listener(|view, _, _, cx| view.share_touch_profile(cx))),
            Button::new("controls-reset", tr!("重置当前方案"))
                .tile()
                .size(action_size)
                .variant(ButtonVariant::DangerOutline)
                .on_click(cx.listener(|view, _, window, cx| view.reset_touch_profile(window, cx))),
            Button::new("controls-delete", tr!("删除方案"))
                .tile()
                .size(action_size)
                .variant(ButtonVariant::DangerOutline)
                .state(ButtonState::disabled_if(
                    !self.controls.store.can_delete_active(),
                ))
                .on_click(cx.listener(|view, _, window, cx| view.delete_touch_profile(window, cx))),
        ];

        let widget_summary = tr_format!(
            "当前包含 {count} 个自定义控件。游戏内点击齿轮，在「触控」中编辑布局。",
            count = active.widgets.len()
        );

        #[cfg(not(target_os = "android"))]
        {
            // When the row wraps, keep the two destructive actions together.
            let [duplicate, share, reset, delete] = profile_actions;
            let pair = |first, second| row().gap(ui_length(SPACE_S2)).child(first).child(second);
            let profile_actions = row()
                .w_full()
                .gap(ui_length(SPACE_S2))
                .flex_wrap()
                .child(pair(duplicate, share))
                .child(pair(reset, delete));

            let customize = Button::new("controls-open-editor", tr!("自定义按键布局"))
                .tile()
                .variant(ButtonVariant::Outline)
                .on_click(cx.listener(|view, _, _, cx| view.open_touch_layout_editor(cx)));
            let profiles = cards::panel(cx)
                .gap(ui_length(SPACE_S3))
                .child(
                    row()
                        .w_full()
                        .justify_between()
                        .flex_wrap()
                        .child(cards::heading(tr!("布局方案"), cx))
                        .child(customize),
                )
                .child(setting_row(
                    tr!("当前"),
                    &widget_summary,
                    menus::selection(
                        "controls-profile",
                        tr!("布局方案"),
                        &self.controls.profile,
                        profile_choices(&self.controls.store),
                        cx,
                    ),
                    cx,
                ))
                .child(profile_actions);

            cards::stack().child(modes).child(profiles)
        }
        #[cfg(target_os = "android")]
        {
            // Equal targets keep the safe pair above the two destructive actions.
            let profile_actions = div()
                .grid()
                .grid_cols(2)
                .w_full()
                .gap(ui_length(SPACE_S2))
                .children(profile_actions.map(|button| div().min_w_0().child(button.full_width())));
            column().gap(ui_length(SPACE_S2)).child(modes).child(
                self.settings_group(tr!("布局方案"), cx)
                    .child(setting_row(
                        tr!("当前"),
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
    }

    fn controls_sensitivity_section(&self, cx: &Context<Self>) -> impl IntoElement {
        let look = &self.controls.store.active().look;
        let modes = [
            (LookAccelMode::Fixed, tr!("固定速度")),
            (LookAccelMode::Distance, tr!("距离加速")),
            (LookAccelMode::Speed, tr!("速度加速")),
        ];
        let accel_modes = row().child(segmented(
            "controls-acceleration",
            tr!("转向加速模式"),
            &modes.map(|(_, label)| (None, label)),
            modes
                .iter()
                .position(|(mode, _)| *mode == look.accel_mode)
                .unwrap_or(0),
            cx.listener(move |view, index: &usize, _, cx| {
                view.controls.store.active_mut().look.accel_mode = modes[*index].0;
                view.save_touch_controls(cx);
            }),
            cx,
        ));

        self.controls_panel(IconName::Eye, tr!("视角灵敏度"), cx)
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

    fn controls_interaction_section(&self, cx: &Context<Self>) -> impl IntoElement {
        let active = self.controls.store.active();
        let look = &active.look;
        let joystick = active.joystick();
        let any_drag_look = active
            .widgets
            .iter()
            .any(|w| w.kind == WidgetKind::Button && w.drag_look);

        let mut panel = self.controls_panel(IconName::Hand, tr!("按键与交互"), cx);

        if let Some(joy) = joystick {
            let floating = joy.floating;
            let sprint_lock = joy.sprint_lock;
            let deadzone_pct = joy.deadzone * 100.0;

            panel = panel
                .child(setting_row(
                    tr!("摇杆定位方式"),
                    tr!("浮动模式在左半屏任意落点生成圆心，几乎不会按空。"),
                    segmented(
                        "controls-joystick",
                        tr!("摇杆定位方式"),
                        &[(None, tr!("浮动跟随")), (None, tr!("固定圆心"))],
                        usize::from(!floating),
                        cx.listener(|view, index: &usize, _, cx| {
                            if let Some(j) = view.controls.store.active_mut().joystick_mut() {
                                j.floating = *index == 0;
                            }

                            view.save_touch_controls(cx);
                        }),
                        cx,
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
                .w(ui_length(METRIC_SLIDER_TRACK))
                .when(!cfg!(target_os = "android"), |track| {
                    track.w(ui_length(METRIC_SLIDER_TRACK_WIDE))
                })
                .child(square_slider(&field.state, &field.focus, label)),
        )
        .child(
            div()
                .w(ui_length(METRIC_SLIDER_READOUT))
                .whitespace_nowrap()
                .when(!cfg!(target_os = "android"), |number| {
                    number
                        .w(ui_length(METRIC_SLIDER_READOUT_WIDE))
                        .whitespace_nowrap()
                })
                .text_right()
                .child(value),
        )
}

fn preset_tile(
    kind: PresetKind,
    title: &'static str,
    selected: bool,
    scale: f32,
    cx: &App,
) -> gpui_kit::Div {
    use crate::design_system::{Continuous as _, Curve, sized_icon};

    let colors = palette(cx);
    let description = match kind {
        PresetKind::TwoFinger => tr!("左手移动，右手拖动视角。上推摇杆即可疾跑。"),
        PresetKind::FourFinger => tr!("左上挖掘、放置，右上跳跃、潜行，右下专心瞄准。"),
        PresetKind::ClassicDpad => tr!("传统 WASD 方向键，单指滑动即可切换方向。"),
        PresetKind::Custom => "",
    };
    let ink = if selected { colors.accent } else { colors.text };
    column()
        .w_full()
        .min_w_0()
        .min_h(ui_length(METRIC_PRESET_TILE))
        .p(ui_length(SPACE_TIGHT))
        .gap(ui_length(SPACE_TIGHT))
        .when(selected, |el| el.bg(colors.surface_selected))
        .g2(Curve::Control)
        .child(preset_schematic(kind, selected, scale * 1.42, cx))
        .child(
            row()
                .gap(ui_length(SPACE_MICRO))
                .text_color(ink)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .whitespace_normal()
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .text_size(ui_length(TEXT_CAPTION.size))
                        .line_height(ui_length(TEXT_CAPTION.line_height))
                        .child(title),
                )
                .children(selected.then(|| {
                    row()
                        .size(ui_length(ICON_COMPACT))
                        .justify_center()
                        .bg(colors.accent)
                        .text_color(colors.on_accent)
                        .g2(Curve::Chip)
                        .child(sized_icon(IconName::Check, ICON_TINY))
                })),
        )
        .child(
            muted(description, cx)
                .whitespace_normal()
                .text_size(ui_length(TEXT_MICRO.size))
                .line_height(ui_length(TEXT_CAPTION.line_height)),
        )
}

/// Miniature FPS schematic preview for each control preset card.
fn preset_schematic(kind: PresetKind, selected: bool, scale: f32, cx: &App) -> impl IntoElement {
    use crate::design_system::{Continuous as _, Curve};

    let colors = palette(cx);
    let accent = if selected {
        colors.accent
    } else {
        colors.text_muted
    };

    let unit = |value: f32| px(value * 0.48 * scale);
    let dot = |size: f32, circle: bool| {
        div()
            .w(unit(size))
            .h(unit(size))
            .border(STROKE_DIVIDER)
            .border_color(accent)
            .when(circle, |d| d.rounded_full())
            .when(cfg!(target_os = "android") && size >= 32., |d| {
                d.flex().items_center().justify_center().child(
                    div()
                        .size(unit(11.))
                        .rounded_full()
                        .border(STROKE_DIVIDER)
                        .border_color(accent),
                )
            })
    };

    div()
        .relative()
        .w_full()
        .h(unit(86.))
        .bg(if selected {
            colors.surface
        } else {
            colors.surface_raised
        })
        .g2(Curve::Control)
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
                .child(
                    div()
                        .relative()
                        .w(unit(if cfg!(target_os = "android") { 11. } else { 8. }))
                        .h(unit(2.))
                        .bg(colors.border)
                        .when(cfg!(target_os = "android"), |cross| {
                            cross.child(
                                div()
                                    .absolute()
                                    .left(unit(4.5))
                                    .top(unit(-4.5))
                                    .w(unit(2.))
                                    .h(unit(11.))
                                    .bg(colors.border),
                            )
                        }),
                ),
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
