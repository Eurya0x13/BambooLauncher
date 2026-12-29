mod view;

use bamboo_core::touch_controls::{PresetKind, TouchControlsStore, load_store, save_store};
use gpui_kit::{
    App, AppContext as _, Context, Entity, FocusHandle, Window,
    base::slider::{SliderEvent, SliderState},
};

use crate::{
    design_system::{ButtonVariant, Choice, SelectEvent, SelectFieldState, new_select},
    desktop::app_shell::AppShell,
};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum ControlSubTab {
    #[default]
    Mode,
    Sensitivity,
    Interaction,
}

impl ControlSubTab {
    fn items() -> [(Self, &'static str); 3] {
        [
            (Self::Mode, tr!("操作模式")),
            (Self::Sensitivity, tr!("视角灵敏度")),
            (Self::Interaction, tr!("按键与交互")),
        ]
    }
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
    pub(super) available: bool,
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
    pub(super) fn section(&self) -> usize {
        self.sub_tab as usize
    }

    pub(crate) fn new(window: &mut Window, cx: &mut Context<AppShell>) -> Self {
        let path = controls_file_path();
        #[cfg(target_os = "android")]
        let host = bamboo_core::android::app().is_ok() && path.is_some();
        #[cfg(not(target_os = "android"))]
        let host = false;
        let available = host || std::env::var_os("BAMBOO_SHOW_TOUCH_SETTINGS").is_some();
        let store = load_store(path.as_deref(), current_language());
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
            available,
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
}
