mod presets;
mod view;

use bamboo_core::touch_controls::{
    PresetKind, TouchControlsStore, TouchProfile, load_store, save_store,
};
use gpui_kit::{
    App, AppContext as _, Context, Entity, FocusHandle, Focusable as _, Window,
    base::slider::{SliderEvent, SliderState},
};

use crate::{
    design_system::{ButtonVariant, Choice, SelectEvent, SelectFieldState, new_select},
    desktop::app_shell::AppShell,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum ControlSubTab {
    #[default]
    Mode,
    Sensitivity,
    Interaction,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ControlTarget {
    Mode,
    Profiles,
    Sensitivity,
    Horizontal,
    Vertical,
    LookGesture,
    Slop,
    Interaction,
    EdgeGuard,
}

impl ControlTarget {
    pub(super) fn tab(self) -> ControlSubTab {
        match self {
            Self::Mode | Self::Profiles => ControlSubTab::Mode,
            Self::Sensitivity
            | Self::Horizontal
            | Self::Vertical
            | Self::LookGesture
            | Self::Slop => ControlSubTab::Sensitivity,
            Self::Interaction | Self::EdgeGuard => ControlSubTab::Interaction,
        }
    }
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

impl ControlRange {
    fn value(self, profile: &TouchProfile) -> f32 {
        match self {
            Self::SensX => (profile.look.sensitivity_x * 100.).round(),
            Self::SensY => (profile.look.sensitivity_y * 100.).round(),
            Self::Slop => profile.look.slop_dp,
            Self::EdgeGuard => profile.look.edge_guard_dp,
            Self::Deadzone => profile
                .joystick()
                .map_or(18., |joy| (joy.deadzone * 100.).round()),
        }
    }

    // A preview belongs to this slider alone. Other settings may save the
    // full profile even while the pointer is down or after the page unmounts.
    fn commit(self, profile: &mut TouchProfile, event: &SliderEvent) -> bool {
        let SliderEvent::Release(range) = event else {
            return false;
        };
        let value = range.end();
        if value == self.value(profile) {
            return false;
        }
        match self {
            Self::SensX => profile.look.sensitivity_x = value / 100.,
            Self::SensY => profile.look.sensitivity_y = value / 100.,
            Self::Slop => profile.look.slop_dp = value,
            Self::EdgeGuard => profile.look.edge_guard_dp = value,
            Self::Deadzone => {
                let Some(joy) = profile.joystick_mut() else {
                    return false;
                };
                joy.deadzone = value / 100.;
            }
        }
        true
    }
}

struct SliderField {
    kind: ControlRange,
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

fn new_slider(kind: ControlRange, profile: &TouchProfile, cx: &mut App) -> SliderField {
    let (min, max, step) = match kind {
        ControlRange::SensX | ControlRange::SensY => (20., 300., 5.),
        ControlRange::Slop => (0., 8., 0.5),
        ControlRange::EdgeGuard => (0., 24., 1.),
        ControlRange::Deadzone => (8., 45., 1.),
    };
    let value = kind.value(profile);
    SliderField {
        kind,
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

        let sens_x = new_slider(ControlRange::SensX, active, cx);
        let sens_y = new_slider(ControlRange::SensY, active, cx);
        let slop = new_slider(ControlRange::Slop, active, cx);
        let edge_guard = new_slider(ControlRange::EdgeGuard, active, cx);
        let deadzone = new_slider(ControlRange::Deadzone, active, cx);

        for field in [&sens_x, &sens_y, &slop, &edge_guard, &deadzone] {
            let kind = field.kind;
            cx.subscribe_in(&field.state, window, move |view, _, event, _, cx| {
                if kind.commit(view.controls.store.active_mut(), event) {
                    view.save_touch_controls(cx);
                } else if matches!(event, SliderEvent::Change(_)) {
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
        for field in [
            &self.sens_x,
            &self.sens_y,
            &self.slop,
            &self.edge_guard,
            &self.deadzone,
        ] {
            field.state.update(cx, |s, cx| {
                s.set_value(field.kind.value(active), window, cx);
            });
        }
    }
}

impl AppShell {
    fn select_control_tab(&mut self, tab: ControlSubTab) {
        self.controls.sub_tab = tab;
        self.settings_nav.return_to_top = None;
        crate::desktop::widgets::reset_scroll(&self.settings_scroll);
    }

    pub(super) fn visit_control(
        &mut self,
        target: ControlTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_control_tab(target.tab());
        // A keyboard search can continue at the field. Do not activate it or
        // bring up an editor for a pointer that simply asked to reveal the row.
        if window.last_input_was_keyboard() {
            match target {
                ControlTarget::Profiles => self.controls.profile.focus_handle(cx).focus(window, cx),
                ControlTarget::Horizontal | ControlTarget::Sensitivity => {
                    self.controls.sens_x.focus.focus(window, cx);
                }
                ControlTarget::Vertical => self.controls.sens_y.focus.focus(window, cx),
                ControlTarget::Slop => self.controls.slop.focus.focus(window, cx),
                ControlTarget::EdgeGuard => self.controls.edge_guard.focus.focus(window, cx),
                ControlTarget::Mode | ControlTarget::LookGesture | ControlTarget::Interaction => {}
            }
        }
    }

    pub(crate) fn reload_touch_controls(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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

    fn open_touch_layout_editor(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(target_os = "android")]
        {
            let result = (|| -> anyhow::Result<()> {
                let path = controls_file_path()
                    .ok_or_else(|| anyhow::anyhow!("touch controls path unavailable"))?;
                let language = current_language();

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
            // Desktop opt-in uses the identical GPUI editor with its own settings path.
            let Some(path) = controls_file_path() else {
                self.notify_error(tr!("保存目录无效"), cx);
                return;
            };
            let owner = cx.weak_entity();
            let parent = _window.window_handle();
            let opening = gpui_kit::open_window(Default::default(), cx, move |window, cx| {
                cx.new(|cx| {
                    let mut editor = crate::controls_editor::ControlsEditor::new(
                        path,
                        current_language().into(),
                        window,
                        cx,
                    );
                    editor.on_saved = Some(Box::new(move |cx| {
                        let _ = parent.update(cx, |_, window, cx| {
                            let _ = owner.update(cx, |v, cx| v.reload_touch_controls(window, cx));
                        });
                    }));
                    editor
                })
            });
            cx.spawn(async move |_, _| {
                if let Err(error) = opening.await {
                    log::error!("Could not open the control editor: {error}");
                }
            })
            .detach();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn touch_slider_previews_never_leak_into_another_setting() {
        let mut profile = TouchProfile::default();
        let original = profile.clone();
        let preview = 220_f32.into();
        let vertical = ControlRange::SensY.value(&profile).into();
        assert!(!ControlRange::SensX.commit(&mut profile, &SliderEvent::Change(preview)));
        assert!(!ControlRange::SensY.commit(&mut profile, &SliderEvent::Release(vertical)));
        assert_eq!(profile, original);
    }

    #[test]
    fn touch_slider_releases_commit_a_changed_value_once() {
        let mut profile = TouchProfile::default();
        for (kind, value) in [
            (ControlRange::SensX, 105.),
            (ControlRange::SensY, 110.),
            (ControlRange::Slop, 4.5),
            (ControlRange::EdgeGuard, 21.),
            (ControlRange::Deadzone, 33.),
        ] {
            let release = SliderEvent::Release(value.into());
            assert!(kind.commit(&mut profile, &release));
            assert_eq!(kind.value(&profile), value);
            assert!(!kind.commit(&mut profile, &release));
        }
    }
}
