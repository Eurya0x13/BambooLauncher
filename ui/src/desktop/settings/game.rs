use super::{AppShell, SettingsTab};
use crate::desktop::{store, widgets::muted};
use crate::{
    design_system::{ButtonVariant, SelectFieldState, toggle, tokens::*},
    i18n::Locale,
    minecraft::{
        self,
        settings::{GameLocation, GlobalSettings, Isolation, jvm_arguments},
    },
};
pub(in crate::desktop) use bamboo_ui_settings::game::*;
use bamboo_ui_widgets::settings::Select;
use gpui_kit::{
    AnyElement, App, Context, Div, Entity, IntoElement, ParentElement as _, Styled as _, Window,
    div,
};

mod desktop;

impl GameHost for AppShell {
    fn setting_choice<T: Clone + PartialEq + 'static>(
        id: &'static str,
        label: &'static str,
        state: &SettingChoice<T>,
        cx: &App,
    ) -> AnyElement {
        Select::selection(id, label, state, state.items(), cx).into_any_element()
    }

    fn game_settings_mut(&mut self) -> &mut GameSettings {
        &mut self.game_settings
    }

    fn confirm_shared_directory(
        &mut self,
        field: Entity<SelectFieldState<Isolation>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.confirm(
                tr!("不隔离实例"),
                tr!("不隔离时，共用目录中的实例会共享模组、配置和存档。混用不同游戏版本或加载器可能导致模组冲突、启动失败或存档不兼容。").into(),
                Vec::new(),
                tr!("仍不隔离"),
                ButtonVariant::Warning,
                window,
                cx,
                move |view, window, cx| {
                    if let Some(form) = &mut view.game_settings.form
                        && form.isolation == field
                    {
                        form.accepted_isolation = Isolation::None;
                        field.update(cx, |state, cx| {
                            state.set_selected_value(&Isolation::None, window, cx);
                        });
                        view.save_global_game(window, cx);
                    }
                },
            );
    }

    fn reset_instance_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(form) = self.active_instance_game_form() {
            form.reset(&self.game_settings.saved.game, window, cx);
            cx.notify();
        }
    }

    fn open_java_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.select_settings_tab(SettingsTab::Java, window, cx);
    }

    fn schedule_game_save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(form) = self.game_settings.form.as_mut() {
            form.pending_save = Some(cx.spawn_in(window, async move |view, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(350))
                    .await;
                let _ = view.update_in(cx, |view, window, cx| view.save_global_game(window, cx));
            }));
        }
    }

    fn save_global_game(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.game_settings.form.as_mut() else {
            return;
        };

        form.pending_save = None;
        let saved = &self.game_settings.saved;
        let mut value = form.value(saved, cx);

        // A partially typed JVM argument must not block unrelated settings.
        if jvm_arguments(&value.game.jvm_args).is_err() {
            value.game.jvm_args.clone_from(&saved.game.jvm_args);
        }

        if value != *saved {
            self.persist_game_settings(value, window, cx);
        }
    }

    #[cfg(not(target_os = "android"))]
    fn apply_commands(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &self.game_settings.form else {
            return;
        };

        let mut value = self.game_settings.saved.clone();
        value.commands = form.commands.value(cx);

        if value.commands != self.game_settings.saved.commands && !value.commands.is_empty() {
            if let Err(error) = value.commands.validate() {
                self.notify_error(format!("{error:#}"), cx);
                return;
            }

            self.confirm(
                tr!("允许执行本机命令？"),
                tr!("所有常规启动都会运行以下程序。请只使用你信任的程序，安全启动会跳过这些命令。")
                    .into(),
                automation::summary(&value.commands),
                tr!("确认并保存"),
                ButtonVariant::Primary,
                window,
                cx,
                move |view, window, cx| {
                    let mut latest = view.game_settings.saved.clone();
                    latest.commands = value.commands;
                    view.persist_game_settings(latest, window, cx);
                },
            );
            return;
        }

        self.persist_game_settings(value, window, cx);
    }
}

impl AppShell {
    pub(super) fn prepare_game_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.game_settings.prepare();

        if self.game_settings.form.is_none() {
            self.game_settings.form = Some(GlobalForm::new(&self.game_settings, window, cx));
        }

        self.ensure_java_choices(window, cx);
        self.ensure_graphics_choices(window, cx);
    }

    pub(in crate::desktop) fn ensure_graphics_choices(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(any(target_os = "linux", target_os = "android"))]
        {
            if self.game_settings.vulkan_scan_started {
                return;
            }

            let Some(_platform) = &self.game_settings.platform else {
                return;
            };

            self.game_settings.vulkan_scan_started = true;
            #[cfg(target_os = "android")]
            let scan = {
                cx.background_executor()
                    .spawn(async { minecraft::launch::android_vulkan::mesa_driver_label() })
            };
            #[cfg(target_os = "linux")]
            let paths = _platform.vulkan_candidates.clone();
            #[cfg(target_os = "linux")]
            let scan = cx.background_executor().spawn(async move {
                (
                    minecraft::launch::vulkan::menu_drivers(&paths),
                    minecraft::launch::vulkan::gpu::adapters(),
                )
            });

            cx.spawn_in(window, async move |view, cx| {
                let drivers = scan.await;
                let _ = view.update_in(cx, |view, window, cx| {
                    if let Some(host) = &mut view.game_settings.platform {
                        #[cfg(target_os = "linux")]
                        {
                            (host.vulkan_drivers, host.adapters) = drivers;
                        }
                        #[cfg(target_os = "android")]
                        {
                            host.mesa_driver = drivers;
                        }
                        host.vulkan_scanning = false;
                    }

                    let settings = &view.game_settings;
                    if let Some(form) = &settings.form {
                        form.game.sync_vulkan(settings, window, cx);
                    }

                    for form in view.detail.settings.values() {
                        form.game.sync_vulkan(settings, window, cx);
                    }

                    if let Some(form) = view.wizard.as_ref().and_then(|wizard| wizard.form.as_ref())
                    {
                        form.game.sync_vulkan(settings, window, cx);
                    }

                    cx.notify();
                });
            })
            .detach();
        }
        #[cfg(not(any(target_os = "linux", target_os = "android")))]
        let _ = (window, cx);
    }

    pub(in crate::desktop) fn ensure_java_choices(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(not(target_os = "android"))]
        if self.java_settings.needs_scan() {
            self.refresh_java(window, cx);
        }

        #[cfg(target_os = "android")]
        let _ = (window, cx);
    }

    #[cfg(not(target_os = "android"))]
    pub(in crate::desktop) fn sync_game_java(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.game_settings.java = self
            .java_settings
            .runtimes()
            .iter()
            .filter(|entry| entry.available())
            .filter_map(|entry| {
                let major = entry.major()?;
                let summary = entry.label();

                Some(JavaEntry {
                    choice: minecraft::settings::JavaChoice::Runtime(entry.executable.clone()),
                    label: format!("Java {major} - {summary}"),
                    summary,
                    major,
                })
            })
            .collect();

        if let Some(form) = &self.game_settings.form {
            form.game.sync_java(&self.game_settings, window, cx);
        }

        for form in self.detail.settings.values() {
            form.game.sync_java(&self.game_settings, window, cx);
        }

        if let Some(form) = self.wizard.as_ref().and_then(|wizard| wizard.form.as_ref()) {
            form.game.sync_java(&self.game_settings, window, cx);
        }
    }

    fn active_instance_game_form(&self) -> Option<&AdvancedForm> {
        match self.route {
            super::Route::Create => self.wizard.as_ref()?.form.as_ref().map(|form| &form.game),
            super::Route::Detail(id) => self.detail.settings.get(&id).map(|form| &form.game),
            _ => None,
        }
    }

    fn persist_game_settings(
        &mut self,
        value: GlobalSettings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Err(error) = jvm_arguments(&value.game.jvm_args) {
            self.notify_error(
                tr_format!("保存游戏设置失败 - {error:#}", error = error),
                cx,
            );
            return;
        }

        // Keep the UI responsive during fsync. A single writer picks up the latest
        // complete settings after each write, including edits made while it was busy.
        if self.game_save.is_none() {
            let mut durable = self.game_settings.saved.clone();
            let mut snapshot = value.clone();
            self.game_save = Some(cx.spawn_in(window, async move |view, cx| {
                loop {
                    let (written, result) = cx
                        .background_executor()
                        .spawn(async move {
                            let result = store::save_global_settings(&snapshot);
                            (snapshot, result)
                        })
                        .await;
                    let next = view.update_in(cx, |view, window, cx| {
                        let changed = written != view.game_settings.saved;
                        if result.is_ok() {
                            durable = written;
                        }
                        if changed && durable != view.game_settings.saved {
                            return Some(view.game_settings.saved.clone());
                        }
                        view.game_save = None;
                        if let Err(error) = result
                            && !changed
                        {
                            view.close_after_save = false;
                            view.restore_game_settings(&durable, window, cx);
                            view.notify_error(
                                tr_format!("保存游戏设置失败 - {error:#}", error = error),
                                cx,
                            );
                        } else {
                            view.finish_pending_close(window, cx);
                        }
                        None
                    });
                    let Ok(Some(next)) = next else {
                        break;
                    };
                    snapshot = next;
                }
            }));
        }
        self.apply_game_settings(value, window, cx);
    }

    fn restore_game_settings(
        &mut self,
        durable: &GlobalSettings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Preserve unrelated text drafts when reverting a rejected toggle.
        if let Some(form) = &self.game_settings.form {
            form.sync_game_language
                .update(cx, |v, _| *v = durable.sync_game_language);
            form.integrity
                .update(cx, |v, _| *v = durable.check_integrity);
        }
        self.apply_game_settings(durable.clone(), window, cx);
    }

    fn apply_game_settings(
        &mut self,
        value: GlobalSettings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let locale = value.language.resolve();
        if value.download_source != self.game_settings.saved.download_source {
            self.game_versions = Default::default();
        }

        self.game_settings.saved = value;

        if locale != Locale::current() {
            crate::i18n::apply(locale, cx);
            self.resources
                .update(cx, |view, cx| view.localize(window, cx));
        }

        let memory = self.game_settings.saved.game.memory;
        for form in self.detail.settings.values() {
            form.game.sync_inherited_memory(memory, window, cx);
        }

        if let Some(form) = self.wizard.as_ref().and_then(|wizard| wizard.form.as_ref()) {
            form.game.sync_inherited_memory(memory, window, cx);
        }

        cx.notify();
    }

    pub(in crate::desktop) fn apply_storage_policy(
        &self,
        instance: &mut crate::desktop::model::Instance,
        location: GameLocation,
    ) -> anyhow::Result<()> {
        instance.shared_directory = match location {
            GameLocation::Isolated => None,
            GameLocation::Shared => Some(store::shared_directory()?),
        };
        Ok(())
    }
}
