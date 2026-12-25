use super::{AppShell, SettingsTab};
use crate::desktop::{
    page_scaffold::PageScaffold,
    store,
    widgets::{group_heading, muted},
};
use crate::{
    design_system::{ButtonVariant, IconName, SelectFieldState, toggle, tokens::*},
    i18n::Locale,
    minecraft::{
        self,
        settings::{GameLocation, GlobalSettings, Isolation, jvm_arguments},
    },
};
pub(in crate::desktop) use bamboo_ui_settings::game::*;
use gpui_kit::{
    AnyElement, App, Context, Div, Entity, IntoElement, ParentElement as _, Pixels, Styled as _,
    Window, div, prelude::FluentBuilder as _, px,
};

const SETTINGS_SPLIT_WIDTH: Pixels = px(960.);

impl GameHost for AppShell {
    #[cfg(not(target_os = "android"))]
    fn setting_choice<T: Clone + PartialEq + 'static>(
        id: &'static str,
        label: &'static str,
        state: &SettingChoice<T>,
        cx: &App,
    ) -> AnyElement {
        super::menus::selection(id, label, state, state.items(), cx)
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
        if let Err(error) =
            jvm_arguments(&value.game.jvm_args).and_then(|_| store::save_global_settings(&value))
        {
            self.notify_error(
                tr_format!("保存游戏设置失败 - {error:#}", error = error),
                cx,
            );
            return;
        }

        let locale = value.language.resolve();
        if value.download_source != self.game_settings.saved.download_source {
            self.game_versions = Default::default();
        }

        self.game_settings.saved = value;

        if locale != Locale::current() {
            crate::i18n::apply(locale, cx);
            self.resources.refresh_options(&self.library, window, cx);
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

    pub(in crate::desktop) fn settings_group(
        &self,
        glyph: IconName,
        title: &'static str,
        cx: &App,
    ) -> Div {
        self.settings_panel(cx)
            .gap_0()
            .child(group_heading(glyph, title, cx))
    }

    pub(in crate::desktop) fn settings_panel(&self, cx: &App) -> Div {
        self.workspace_panel(cx).w_full().px(SPACE_S6).py(SPACE_S3)
    }

    /// Two groups share a row once each label fits beside its widest menu.
    pub(in crate::desktop) fn settings_columns(
        &self,
        width: Pixels,
        first: impl IntoElement,
        second: impl IntoElement,
    ) -> Div {
        let split = width >= SETTINGS_SPLIT_WIDTH * self.appearance.ui_scale();
        let half = || {
            div()
                .min_w_0()
                .when_else(split, |half| half.flex_1(), |half| half.w_full())
        };

        div()
            .flex()
            .w_full()
            .items_start()
            .gap(SPACE_S4)
            .when(!split, |groups| groups.flex_col())
            .child(half().child(first))
            .child(half().child(second))
    }

    pub(super) fn general_settings_rows(&self, cx: &Context<Self>) -> Option<Div> {
        let form = self.game_settings.form.as_ref()?;
        let settings = &self.game_settings;
        let integrity = form.integrity.clone();
        let sync_game_language = form.sync_game_language.clone();
        let window: AnyElement = if cfg!(target_os = "android") {
            TEXT_LABEL.apply(muted(tr!("全屏"), cx)).into_any_element()
        } else {
            menu(
                "game-window-mode",
                tr!("游戏窗口大小"),
                &form.window_mode,
                cx,
            )
        };

        Some(
            div()
                .flex()
                .flex_col()
                .w_full()
                .child(setting_row(
                    tr!("语言"),
                    "",
                    menu("launcher-language", tr!("语言"), &form.language, cx),
                    cx,
                ))
                .child(setting_row(
                    tr!("游戏语言跟随启动器"),
                    tr!("下次启动 Minecraft 时应用同一语言。"),
                    toggle(
                        "sync-game-language",
                        tr!("游戏语言跟随启动器"),
                        *sync_game_language.read(cx),
                        false,
                        cx.listener(move |view, enabled, window, cx| {
                            sync_game_language.update(cx, |value, _| *value = *enabled);
                            view.save_global_game(window, cx);
                        }),
                    ),
                    cx,
                ))
                .child(setting_row(
                    tr!("全局版本隔离"),
                    tr!("只影响新建实例。"),
                    menu("isolation", tr!("全局版本隔离"), &form.isolation, cx),
                    cx,
                ))
                .child(setting_row(
                    tr!("检查游戏完整性"),
                    tr!("启动前校验必要的游戏文件。"),
                    toggle(
                        "game-integrity",
                        tr!("检查游戏完整性"),
                        *integrity.read(cx),
                        false,
                        cx.listener(move |view, enabled, window, cx| {
                            integrity.update(cx, |value, _| *value = *enabled);
                            view.save_global_game(window, cx);
                        }),
                    ),
                    cx,
                ))
                .child(setting_row(
                    tr!("游戏文件下载源"),
                    "",
                    menu(
                        "game-download-source",
                        tr!("游戏文件下载源"),
                        &form.download_source,
                        cx,
                    ),
                    cx,
                ))
                .child(setting_row(
                    tr!("游戏窗口大小"),
                    if cfg!(target_os = "android") {
                        tr!("Android 上的游戏固定全屏运行。")
                    } else if settings
                        .platform
                        .as_ref()
                        .is_some_and(|host| host.borderless)
                    {
                        ""
                    } else {
                        tr!("当前窗口系统不提供全屏窗口模式。")
                    },
                    window,
                    cx,
                )),
        )
    }

    pub(super) fn performance_settings_rows(&self, cx: &Context<Self>) -> Option<Div> {
        let form = self.game_settings.form.as_ref()?;
        let settings = &self.game_settings;
        let body = div()
            .flex()
            .flex_col()
            .w_full()
            .child(form.game.rows(settings, cx));
        #[cfg(not(target_os = "android"))]
        let body = body.child(form.commands.render(&settings.saved.commands, cx));

        Some(body)
    }

    pub(super) fn general_settings_page(
        &self,
        page: PageScaffold,
        cx: &Context<Self>,
    ) -> PageScaffold {
        let Some(rows) = self.general_settings_rows(cx) else {
            return page;
        };

        page.body(
            self.settings_group(IconName::Settings, tr!("基本设置"), cx)
                .child(rows),
        )
    }

    pub(super) fn performance_settings_page(
        &self,
        page: PageScaffold,
        cx: &Context<Self>,
    ) -> PageScaffold {
        let Some(rows) = self.performance_settings_rows(cx) else {
            return page;
        };

        page.body(
            self.settings_group(IconName::Cpu, tr!("全局游戏设置"), cx)
                .child(rows),
        )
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
