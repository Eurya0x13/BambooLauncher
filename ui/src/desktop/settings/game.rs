#[cfg(not(target_os = "android"))]
use std::path::PathBuf;

use gpui_kit::base::slider::{SliderEvent, SliderState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Div, Entity, FocusHandle, Hsla, IntoElement,
    ParentElement as _, Styled as _, Window, div, px, relative,
};

use crate::{
    design_system::{
        Button, ButtonVariant, Choice, ControlSize, IconName, InputEvent, SelectEvent,
        SelectFieldState, TextareaState, disclosure_body, inline_icon, menu_field, new_select,
        palette, square_slider, technical_field, toggle, tokens::*,
    },
    i18n::{LanguageChanged, LanguagePreference, Locale},
    minecraft::{
        self,
        settings::{
            GameDownloadSource, GameLocation, GameOptions, GlobalSettings, GraphicsApi,
            InstanceOptions, Isolation, JavaChoice, JavaScheduling, MemoryInfo, MemoryMode,
            MemorySetting, OpenGlRenderer, Priority, VulkanDriver, WindowMode, jvm_arguments,
        },
    },
};

use super::{AppShell, SettingsTab};
use crate::desktop::{
    page_scaffold::PageScaffold,
    store,
    widgets::{column, muted, panel_on, row, select},
};

#[derive(Clone)]
struct JavaEntry {
    choice: JavaChoice,
    label: String,
    summary: String,
    major: u8,
}

#[derive(Default)]
struct Platform {
    borderless: bool,
    software_gl: bool,
    zink: bool,
    #[cfg(target_os = "linux")]
    vulkan_candidates: Vec<PathBuf>,
    #[cfg(target_os = "linux")]
    adapters: Vec<minecraft::launch::vulkan::gpu::Adapter>,
    #[cfg(target_os = "android")]
    mesa_driver: Option<&'static str>,
    #[cfg(not(target_os = "android"))]
    vulkan_drivers: Vec<(PathBuf, String)>,
    vulkan_scanning: bool,
}

pub(in crate::desktop) fn graphics_api_label(api: GraphicsApi) -> &'static str {
    match api {
        GraphicsApi::Auto => tr!("自动"),
        GraphicsApi::OpenGl => tr!("OpenGL 优先"),
        GraphicsApi::Vulkan => tr!("原生 Vulkan 优先"),
        GraphicsApi::LegacyZink => tr!("原设置 - Mesa Zink"),
    }
}

pub(in crate::desktop) struct GameSettings {
    pub saved: GlobalSettings,
    pub(super) directories: super::directories::State,
    form: Option<GlobalForm>,
    platform: Option<Platform>,
    memory: Option<MemoryInfo>,
    java: Vec<JavaEntry>,
    #[cfg(any(target_os = "linux", target_os = "android"))]
    vulkan_scan_started: bool,
}

impl GameSettings {
    pub(in crate::desktop) fn new(saved: GlobalSettings) -> Self {
        Self {
            saved,
            directories: Default::default(),
            form: None,
            platform: None,
            memory: None,
            #[cfg(any(target_os = "linux", target_os = "android"))]
            vulkan_scan_started: false,
            #[cfg(not(target_os = "android"))]
            java: Vec::new(),
            #[cfg(target_os = "android")]
            java: minecraft::java::ANDROID_JAVA_VERSIONS
                .into_iter()
                .map(|major| JavaEntry {
                    choice: JavaChoice::Major(major),
                    label: tr_format!("内置 Java {major}", major = major),
                    summary: tr_format!("内置 Java {major}", major = major),
                    major,
                })
                .collect(),
        }
    }

    pub(in crate::desktop) fn prepare(&mut self) {
        self.platform.get_or_insert_with(|| {
            #[cfg(not(target_os = "android"))]
            {
                let platform = minecraft::launch::HostOptions::read();

                Platform {
                    borderless: platform.borderless,
                    software_gl: platform.software_gl,
                    zink: platform.zink,
                    #[cfg(target_os = "linux")]
                    vulkan_candidates: platform.vulkan_drivers,
                    #[cfg(target_os = "linux")]
                    adapters: Vec::new(),
                    vulkan_drivers: Vec::new(),
                    vulkan_scanning: cfg!(target_os = "linux"),
                }
            }

            #[cfg(target_os = "android")]
            Platform {
                vulkan_scanning: true,
                ..Platform::default()
            }
        });
        self.memory = MemoryInfo::read();
    }

    pub(in crate::desktop) fn java_label(
        &self,
        choice: &JavaChoice,
        required: Option<u8>,
    ) -> String {
        #[cfg(target_os = "android")]
        let required = required.and_then(minecraft::java::android_auto_java);
        match choice {
            JavaChoice::Auto => required.map_or_else(
                || tr!("自动选择").into(),
                |major| tr_format!("自动选择（Java {major}）", major = major),
            ),
            JavaChoice::Major(major) => format!("Java {major}"),
            JavaChoice::Runtime(path) => self
                .java
                .iter()
                .find(|entry| &entry.choice == choice)
                .map(|entry| entry.summary.clone())
                .unwrap_or_else(|| tr_format!("{} - 未确认可用", path.display())),
        }
    }

    pub(in crate::desktop) fn java_error(
        &self,
        choice: &JavaChoice,
        required: Option<u8>,
    ) -> Option<String> {
        let major = match choice {
            JavaChoice::Auto => None,
            JavaChoice::Major(major) => Some(*major),
            JavaChoice::Runtime(_) => self
                .java
                .iter()
                .find(|entry| &entry.choice == choice)
                .map(|entry| entry.major),
        };
        let required = required?;

        major.filter(|&major| major < required).map(|_| {
            tr_format!(
                "此实例需要 Java {required} 或更高版本。",
                required = required
            )
        })
    }

    fn java_choices(
        &self,
        local: bool,
        required: Option<u8>,
        selected: Option<JavaChoice>,
    ) -> Vec<Choice<Option<JavaChoice>>> {
        let mut choices = options(local, [(JavaChoice::Auto, "自动选择")]);
        choices.extend(
            self.java
                .iter()
                .filter(|entry| required.is_none_or(|major| entry.major >= major))
                .map(|entry| Choice::new(Some(entry.choice.clone()), entry.label.clone())),
        );

        if let Some(choice) = selected
            && !choices
                .iter()
                .any(|item| item.value.as_ref() == Some(&choice))
        {
            let label = self.java_label(&choice, None);
            choices.push(Choice::new(Some(choice), label));
        }

        choices
    }
}

fn options<T: Clone + PartialEq>(
    local: bool,
    values: impl IntoIterator<Item = (T, &'static str)>,
) -> Vec<Choice<Option<T>>> {
    local
        .then(|| Choice::localized(None, "跟随全局"))
        .into_iter()
        .chain(
            values
                .into_iter()
                .map(|(value, label)| Choice::localized(Some(value), label)),
        )
        .collect()
}

#[cfg(not(target_os = "android"))]
mod automation;

struct GlobalForm {
    pending_save: Option<gpui_kit::Task<()>>,
    #[cfg(not(target_os = "android"))]
    commands: automation::Form,
    language: Entity<SelectFieldState<LanguagePreference>>,
    sync_game_language: Entity<bool>,
    isolation: Entity<SelectFieldState<Isolation>>,
    accepted_isolation: Isolation,
    window_mode: Entity<SelectFieldState<WindowMode>>,
    integrity: Entity<bool>,
    download_source: Entity<SelectFieldState<GameDownloadSource>>,
    game: AdvancedForm,
}

impl GlobalForm {
    fn new(settings: &GameSettings, window: &mut Window, cx: &mut Context<AppShell>) -> Self {
        let saved = &settings.saved;
        let platform = settings.platform.as_ref();
        let window_choices = WindowMode::OPTIONS
            .into_iter()
            .filter(|(mode, _)| {
                *mode != WindowMode::Borderless
                    || platform.is_some_and(|host| host.borderless)
                    || *mode == saved.window_mode
            })
            .map(|(value, label)| Choice::localized(value, label))
            .collect();
        let game = &saved.game;
        let isolation = new_select(
            Isolation::OPTIONS
                .map(|(value, label)| Choice::localized(value, label))
                .into(),
            saved.isolation,
            window,
            cx,
        );

        cx.subscribe_in(&isolation, window, |view, field, event, window, cx| {
            let SelectEvent::Confirm(Some(choice)) = *event else {
                return;
            };

            let Some(form) = &mut view.game_settings.form else {
                return;
            };

            if form.isolation != *field {
                return;
            }

            if choice != Isolation::None {
                form.accepted_isolation = choice;
                view.save_global_game(window, cx);
                cx.notify();
                return;
            }

            let previous = form.accepted_isolation;
            field.update(cx, |state, cx| {
                state.set_selected_value(&previous, window, cx);
            });
            let field = field.clone();
            view.confirm(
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
        })
        .detach();
        let form = Self {
            pending_save: None,
            language: select(
                LanguagePreference::OPTIONS
                    .map(|value| Choice::localized(value, value.label()))
                    .into(),
                saved.language,
                window,
                cx,
                |_, _, _| {},
            ),
            sync_game_language: cx.new(|_| saved.sync_game_language),
            isolation,
            accepted_isolation: saved.isolation,
            window_mode: select(window_choices, saved.window_mode, window, cx, |_, _, _| {}),
            integrity: cx.new(|_| saved.check_integrity),
            download_source: select(
                GameDownloadSource::OPTIONS
                    .map(|(value, label)| Choice::localized(value, label))
                    .into(),
                saved.download_source,
                window,
                cx,
                |_, _, _| {},
            ),
            #[cfg(not(target_os = "android"))]
            commands: automation::Form::new(&saved.commands, window, cx),
            game: AdvancedForm::with_options(
                settings,
                false,
                InstanceOptions {
                    java: Some(game.java.clone()),
                    memory: Some(game.memory),
                    priority: Some(game.priority),
                    java_scheduling: Some(game.java_scheduling),
                    api: Some(game.api),
                    render_percent: game.render_percent,
                    touch_profile: game.touch_profile.clone(),
                    opengl: Some(game.opengl),
                    vulkan: Some(game.vulkan.clone()),
                    #[cfg(target_os = "linux")]
                    gpu: Some(game.gpu.clone()),
                    jvm_args: Some(game.jvm_args.clone()),
                },
                None,
                window,
                cx,
            ),
        };

        // Subscribe only to confirmed edits on the global form. Instance overrides
        // and programmatic choice refreshes must not write global preferences.
        fn watch<T: Clone + PartialEq + 'static>(
            field: &Entity<SelectFieldState<T>>,
            window: &mut Window,
            cx: &mut Context<AppShell>,
        ) {
            cx.subscribe_in(field, window, |view, _, event, window, cx| {
                if matches!(event, SelectEvent::Confirm(Some(_))) {
                    view.save_global_game(window, cx);
                }
            })
            .detach();
        }

        watch(&form.language, window, cx);
        watch(&form.window_mode, window, cx);
        watch(&form.download_source, window, cx);
        watch(&form.game.java, window, cx);
        watch(&form.game.priority, window, cx);
        watch(&form.game.java_scheduling, window, cx);
        watch(&form.game.api, window, cx);
        watch(&form.game.render_percent, window, cx);
        watch(&form.game.touch_profile, window, cx);
        watch(&form.game.opengl, window, cx);
        watch(&form.game.vulkan, window, cx);
        #[cfg(target_os = "linux")]
        watch(&form.game.gpu, window, cx);
        cx.subscribe_in(
            &form.game.args,
            window,
            |view, _, event, window, cx| match event {
                InputEvent::Change => view.schedule_game_save(window, cx),
                InputEvent::Blur => view.save_global_game(window, cx),
                _ => {}
            },
        )
        .detach();
        form
    }

    fn value(&self, saved: &GlobalSettings, cx: &App) -> GlobalSettings {
        GlobalSettings {
            #[cfg(not(target_os = "android"))]
            commands: saved.commands.clone(),
            language: self
                .language
                .read(cx)
                .selected_value()
                .copied()
                .unwrap_or(saved.language),
            sync_game_language: *self.sync_game_language.read(cx),
            isolation: self.accepted_isolation,
            window_mode: self
                .window_mode
                .read(cx)
                .selected_value()
                .copied()
                .unwrap_or(saved.window_mode),
            check_integrity: *self.integrity.read(cx),
            download_source: self
                .download_source
                .read(cx)
                .selected_value()
                .copied()
                .unwrap_or(saved.download_source),
            game: self.game.values(cx).resolve(&saved.game),
        }
    }
}

struct FormState {
    expanded: bool,
    java_open: bool,
    graphics_open: bool,
    args_open: bool,
    memory: Option<MemorySetting>,
}

pub(in crate::desktop) struct AdvancedForm {
    local: bool,
    required: Option<u8>,
    ui: Entity<FormState>,
    java: Entity<SelectFieldState<Option<JavaChoice>>>,
    slider: Entity<SliderState>,
    slider_focus: FocusHandle,
    priority: Entity<SelectFieldState<Option<Priority>>>,
    java_scheduling: Entity<SelectFieldState<Option<JavaScheduling>>>,
    api: Entity<SelectFieldState<Option<GraphicsApi>>>,
    render_percent: Entity<SelectFieldState<Option<u8>>>,
    touch_profile: Entity<SelectFieldState<Option<String>>>,
    opengl: Entity<SelectFieldState<Option<OpenGlRenderer>>>,
    vulkan: Entity<SelectFieldState<Option<VulkanDriver>>>,
    saved_vulkan: Option<VulkanDriver>,
    #[cfg(target_os = "linux")]
    gpu: Entity<SelectFieldState<Option<String>>>,
    custom_args: Entity<SelectFieldState<Option<bool>>>,
    args: Entity<TextareaState>,
}

impl AdvancedForm {
    pub(in crate::desktop) fn instance(
        settings: &GameSettings,
        values: InstanceOptions,
        required: Option<u8>,
        window: &mut Window,
        cx: &mut Context<AppShell>,
    ) -> Self {
        Self::with_options(settings, true, values, required, window, cx)
    }

    fn with_options(
        settings: &GameSettings,
        local: bool,
        values: InstanceOptions,
        required: Option<u8>,
        window: &mut Window,
        cx: &mut Context<AppShell>,
    ) -> Self {
        let (min, max) = settings
            .memory
            .map_or((1024, 4096), |info| (info.minimum(), info.total_mib));
        let limit = values
            .memory
            .unwrap_or(settings.saved.game.memory)
            .limit_mib
            .clamp(min, max);
        let ui = cx.new(|_| FormState {
            expanded: true,
            java_open: local,
            graphics_open: false,
            args_open: local,
            memory: values.memory,
        });
        let slider = cx.new(|_| {
            SliderState::new()
                .min(min as f32)
                .max(max as f32)
                .step(512.)
                .default_value(limit as f32)
        });
        let memory_ui = ui.clone();

        cx.subscribe_in(&slider, window, move |view, _, event, window, cx| {
            if let SliderEvent::Change(value) = event {
                memory_ui.update(cx, |ui, _| {
                    ui.memory = Some(MemorySetting {
                        mode: MemoryMode::Manual,
                        limit_mib: value.end().round() as u32,
                    })
                });

                if !local {
                    view.schedule_game_save(window, cx);
                }

                cx.notify();
            } else if !local {
                view.save_global_game(window, cx);
            }
        })
        .detach();

        let platform = settings.platform.as_ref();
        let mut api = options(local, []);

        if cfg!(any(target_os = "android", target_os = "linux"))
            || values.api == Some(GraphicsApi::Auto)
        {
            api.push(Choice::localized(Some(GraphicsApi::Auto), "自动"));
        }

        api.push(Choice::localized(Some(GraphicsApi::OpenGl), "OpenGL 优先"));

        if cfg!(any(target_os = "linux", target_os = "android"))
            || values.api == Some(GraphicsApi::Vulkan)
        {
            api.push(Choice::localized(
                Some(GraphicsApi::Vulkan),
                "原生 Vulkan 优先",
            ));
        }

        if values.api == Some(GraphicsApi::LegacyZink) {
            api.push(Choice::localized(
                Some(GraphicsApi::LegacyZink),
                "原设置 - Mesa Zink",
            ));
        }

        let mut scales = vec![Choice::localized(None, "原生分辨率")];
        for percent in [90, 80, 75, 70, 60, 50] {
            scales.push(Choice::new(Some(percent), format!("{percent}%")));
        }

        let mut layouts = vec![Choice::localized(None, "跟随全局")];
        if local && cfg!(target_os = "android") {
            let store = bamboo_core::touch_controls::load_store(
                super::controls::controls_file_path().as_deref(),
                super::controls::current_language(),
            );

            for profile in store.profiles {
                layouts.push(Choice::new(Some(profile.id), profile.name));
            }
        }

        let mut gl = options(local, [(OpenGlRenderer::System, "系统默认")]);
        if cfg!(target_os = "android") {
            gl.push(Choice::new(Some(OpenGlRenderer::MobileGl), "MobileGL"));
            gl.push(Choice::new(Some(OpenGlRenderer::Zink), "Zink"));
        } else {
            if platform.is_some_and(|host| host.software_gl)
                || values.opengl == Some(OpenGlRenderer::LlvmPipe)
            {
                gl.push(Choice::new(Some(OpenGlRenderer::LlvmPipe), "Mesa llvmpipe"));
            }

            if platform.is_some_and(|host| host.zink) || values.opengl == Some(OpenGlRenderer::Zink)
            {
                gl.push(Choice::new(Some(OpenGlRenderer::Zink), "Mesa Zink"));
            }
        }

        let vk = vulkan_choices(local, settings, values.vulkan.as_ref());

        let args = cx.new(|cx| {
            cx.observe_global_in::<LanguageChanged>(
                window,
                |state: &mut TextareaState, window, cx| {
                    state.set_placeholder(tr!("例如 -Dfile.encoding=UTF-8"), window, cx);
                },
            )
            .detach();

            TextareaState::new(window, cx)
                .auto_grow(1, 4)
                .placeholder(tr!("例如 -Dfile.encoding=UTF-8"))
                .default_value(
                    values
                        .jvm_args
                        .clone()
                        .unwrap_or_else(|| settings.saved.game.jvm_args.clone()),
                )
        });
        cx.subscribe(&args, |_, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();

        Self {
            local,
            required,
            ui,
            slider,
            args,
            slider_focus: cx.focus_handle().tab_stop(true),
            java: select(
                settings.java_choices(local, required, values.java.clone()),
                values.java,
                window,
                cx,
                |_, _, _| {},
            ),
            priority: select(
                options(local, Priority::OPTIONS),
                values.priority,
                window,
                cx,
                |_, _, _| {},
            ),
            java_scheduling: select(
                options(local, JavaScheduling::OPTIONS),
                values.java_scheduling,
                window,
                cx,
                |_, _, _| {},
            ),
            api: select(api, values.api, window, cx, |_, _, _| {}),
            render_percent: select(scales, values.render_percent, window, cx, |_, _, _| {}),
            touch_profile: select(layouts, values.touch_profile, window, cx, |_, _, _| {}),
            opengl: select(gl, values.opengl, window, cx, |_, _, _| {}),
            #[cfg(target_os = "linux")]
            gpu: select(
                gpu_choices(local, settings, values.gpu.as_ref()),
                values.gpu,
                window,
                cx,
                |_, _, _| {},
            ),
            saved_vulkan: values.vulkan.clone(),
            vulkan: select(vk, values.vulkan, window, cx, |_, _, _| {}),
            custom_args: select(
                options(true, [(true, "自定义")]),
                values.jvm_args.is_some().then_some(true),
                window,
                cx,
                |_, _, _| {},
            ),
        }
    }

    pub(in crate::desktop) fn sync_java(
        &self,
        settings: &GameSettings,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.java.update(cx, |field, cx| {
            let selected = field.selected_value().cloned().flatten();
            field.set_items(
                settings.java_choices(self.local, self.required, selected.clone()),
                window,
                cx,
            );
            field.set_selected_value(&selected, window, cx);
        });
    }

    #[cfg(any(target_os = "linux", target_os = "android"))]
    fn sync_vulkan(&self, settings: &GameSettings, window: &mut Window, cx: &mut App) {
        #[cfg(target_os = "linux")]
        self.gpu.update(cx, |field, cx| {
            let value = field.selected_value().cloned().flatten();
            field.set_items(
                gpu_choices(self.local, settings, value.as_ref()),
                window,
                cx,
            );
            field.set_selected_value(&value, window, cx);
        });
        self.vulkan.update(cx, |field, cx| {
            let value = field
                .selected_value()
                .cloned()
                .unwrap_or_else(|| self.saved_vulkan.clone());
            field.set_items(
                vulkan_choices(self.local, settings, value.as_ref()),
                window,
                cx,
            );
            field.set_selected_value(&value, window, cx);
        });
    }

    pub(in crate::desktop) fn set_java_requirement(
        &mut self,
        required: Option<u8>,
        settings: &GameSettings,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.required = required;
        self.sync_java(settings, window, cx);
    }

    pub(in crate::desktop) fn values(&self, cx: &App) -> InstanceOptions {
        InstanceOptions {
            java: self.java.read(cx).selected_value().cloned().flatten(),
            memory: self.ui.read(cx).memory,
            priority: self.priority.read(cx).selected_value().copied().flatten(),
            java_scheduling: self
                .java_scheduling
                .read(cx)
                .selected_value()
                .copied()
                .flatten(),
            api: self.api.read(cx).selected_value().copied().flatten(),
            render_percent: self
                .render_percent
                .read(cx)
                .selected_value()
                .copied()
                .flatten(),
            touch_profile: self
                .touch_profile
                .read(cx)
                .selected_value()
                .cloned()
                .flatten(),
            opengl: self.opengl.read(cx).selected_value().copied().flatten(),
            #[cfg(target_os = "linux")]
            gpu: self.gpu.read(cx).selected_value().cloned().flatten(),
            vulkan: self
                .vulkan
                .read(cx)
                .selected_value()
                .cloned()
                .unwrap_or_else(|| self.saved_vulkan.clone()),
            jvm_args: (!self.local
                || self.custom_args.read(cx).selected_value() == Some(&Some(true)))
            .then(|| self.args.read(cx).value().into()),
        }
    }

    pub(in crate::desktop) fn error(&self, settings: &GameSettings, cx: &App) -> Option<String> {
        let game = self.values(cx).resolve(&settings.saved.game);

        settings.java_error(&game.java, self.required).or_else(|| {
            jvm_arguments(&game.jvm_args)
                .err()
                .map(|error| error.to_string())
        })
    }

    fn reset(&self, global: &GameOptions, window: &mut Window, cx: &mut App) {
        self.java
            .update(cx, |state, cx| state.set_selected_value(&None, window, cx));
        self.priority
            .update(cx, |state, cx| state.set_selected_value(&None, window, cx));
        self.java_scheduling
            .update(cx, |state, cx| state.set_selected_value(&None, window, cx));
        self.api
            .update(cx, |state, cx| state.set_selected_value(&None, window, cx));
        self.render_percent
            .update(cx, |state, cx| state.set_selected_value(&None, window, cx));
        self.touch_profile
            .update(cx, |state, cx| state.set_selected_value(&None, window, cx));
        self.opengl
            .update(cx, |state, cx| state.set_selected_value(&None, window, cx));
        self.vulkan
            .update(cx, |state, cx| state.set_selected_value(&None, window, cx));
        #[cfg(target_os = "linux")]
        self.gpu
            .update(cx, |state, cx| state.set_selected_value(&None, window, cx));
        self.custom_args
            .update(cx, |state, cx| state.set_selected_value(&None, window, cx));
        self.args.update(cx, |state, cx| {
            state.set_value(global.jvm_args.clone(), window, cx)
        });
        self.ui.update(cx, |state, _| state.memory = None);
        self.sync_inherited_memory(global.memory, window, cx);
    }

    pub(in crate::desktop) fn sync_inherited_memory(
        &self,
        memory: MemorySetting,
        window: &mut Window,
        cx: &mut App,
    ) {
        if self.ui.read(cx).memory.is_none() {
            let slider = self.slider.read(cx);
            let limit = (memory.limit_mib as f32).clamp(slider.min_value(), slider.max_value());

            if slider.value().end() != limit {
                self.slider
                    .update(cx, |slider, cx| slider.set_value(limit, window, cx));
            }
        }
    }

    pub(in crate::desktop) fn instance_panel(
        &self,
        settings: &GameSettings,
        surface: Hsla,
        cx: &Context<AppShell>,
    ) -> impl IntoElement {
        column()
            .gap(SPACE_S1)
            .child(TEXT_LABEL.apply(div().child(tr!("实例游戏设置"))))
            .child(self.instance_game_rows(settings, surface, card(surface, cx), cx))
    }

    pub(in crate::desktop) fn detail_panel(
        &self,
        settings: &GameSettings,
        surface: Hsla,
        cx: &Context<AppShell>,
    ) -> impl IntoElement {
        self.instance_game_rows(settings, surface, column().w_full().gap_0(), cx)
    }

    fn instance_game_rows(
        &self,
        settings: &GameSettings,
        surface: Hsla,
        container: Div,
        cx: &Context<AppShell>,
    ) -> Div {
        let ui = self.ui.read(cx);
        let customized = self.values(cx) != InstanceOptions::default();
        let restore = customized.then(|| {
            Button::new("restore-global-game", tr!("恢复跟随全局"))
                .tile()
                .size(ControlSize::Small)
                .variant(ButtonVariant::Ghost)
                .on_click(cx.listener(|view, _, window, cx| {
                    if let Some(form) = view.active_instance_game_form() {
                        form.reset(&view.game_settings.saved.game, window, cx);
                        cx.notify();
                    }
                }))
        });
        let state = self.ui.clone();

        let status = if customized {
            tr!("已自定义")
        } else {
            tr!("跟随全局")
        };

        let collapse = Button::with_content(
            "instance-game-fold",
            format!(
                "{status} - {}",
                if ui.expanded {
                    tr!("收起")
                } else {
                    tr!("展开")
                }
            ),
            row()
                .gap(SPACE_S1)
                .child(TEXT_LABEL.centered_label(div(), status, 1.0))
                .child(inline_icon(if ui.expanded {
                    IconName::ChevronDown
                } else {
                    IconName::ChevronRight
                })),
        )
        .tile()
        .size(ControlSize::Small)
        .variant(ButtonVariant::Ghost)
        .on_click(cx.listener(move |_, _, _, cx| {
            state.update(cx, |state, _| state.expanded = !state.expanded);
            cx.notify();
        }));

        container
            .child(setting_row(
                tr!("高级游戏设置"),
                tr!("按项覆盖全局游戏设置。"),
                row().gap(SPACE_S1).children(restore).child(collapse),
                cx,
            ))
            .child(disclosure_body(
                "instance-game-body",
                ui.expanded.then(|| self.rows(settings, surface, cx)),
            ))
    }

    fn rows(&self, settings: &GameSettings, surface: Hsla, cx: &Context<AppShell>) -> Div {
        let ui = self.ui.read(cx);
        let values = self.values(cx);
        let game = values.resolve(&settings.saved.game);

        let java_label = if self.local && values.java.is_none() {
            tr!("跟随全局").into()
        } else {
            settings.java_label(&game.java, self.required)
        };

        let args_custom = !self.local || values.jvm_args.is_some();
        #[cfg(target_os = "linux")]
        let gpu_inherited = values.gpu.is_none();
        #[cfg(not(target_os = "linux"))]
        let gpu_inherited = true;

        let graphics = if self.local
            && gpu_inherited
            && values.api.is_none()
            && values.render_percent.is_none()
            && values.touch_profile.is_none()
            && values.opengl.is_none()
            && values.vulkan.is_none()
        {
            tr!("跟随全局")
        } else {
            graphics_api_label(game.api)
        };

        div()
            .w_full()
            .child(self.fold(
                "java-choice-fold",
                tr!("Java 选择"),
                tr!("为游戏指定 Java 运行时。"),
                &java_label,
                ui.java_open,
                |state| &mut state.java_open,
                cx,
            ).when(!self.local, |row| row.border_t(px(0.))))
            .child(disclosure_body(
                "game-java-body",
                ui.java_open.then(|| {
                    setting_row(
                        if self.local {
                            tr!("实例 Java")
                        } else {
                            tr!("默认 Java")
                        },
                        &settings.java_label(&game.java, self.required),
                        row()
                            .gap(SPACE_S2)
                            .child(menu(
                                "game-java-runtime",
                                tr!("Java 运行时"),
                                &self.java,
                                cx,
                            ))
                            .children((!self.local).then(|| {
                                Button::with_content(
                                    "manage-java-from-game",
                                    tr!("管理 Java"),
                                    row()
                                        .gap(SPACE_S2)
                                        .child(TEXT_LABEL.centered_label(
                                            div(),
                                            tr!("管理 Java"),
                                            1.0,
                                        ))
                                        .child(inline_icon(IconName::ChevronRight)),
                                )
                                .tile()
                                .size(ControlSize::Medium)
                                .variant(ButtonVariant::Outline)
                                .on_click(cx.listener(
                                    |view, _, window, cx| {
                                        view.select_settings_tab(SettingsTab::Java, window, cx)
                                    },
                                ))
                            })),
                        cx,
                    )
                }),
            ))
            .child(setting_row(
                tr!("内存分配"),
                if self.local && values.memory.is_none() {
                    tr!("跟随全局游戏设置。")
                } else {
                    tr!("设置 Minecraft 可用的最大内存。")
                },
                row().gap(SPACE_S2).children(
                    [
                        (MemoryMode::Auto, tr!("自动分配")),
                        (MemoryMode::Manual, tr!("手动分配")),
                    ]
                    .map(|(mode, label)| {
                        let local = self.local;
                        let state = self.ui.clone();
                        let slider = self.slider.clone();

                        Button::new(("memory-mode", mode as u32), label)
                            .tile()
                            .size(ControlSize::Small)
                            .min_width(RADIO_GROUP_MINIMUM_BUTTON_WIDTH)
                            .variant(ButtonVariant::Outline)
                            .selected_on_panel(game.memory.mode == mode, surface)
                            .on_click(cx.listener(move |view, _, window, cx| {
                                let value = state.read(cx).memory.unwrap_or(game.memory);
                                if mode == value.mode {
                                    return;
                                }

                                state.update(cx, |state, _| {
                                    state.memory = Some(MemorySetting { mode, ..value })
                                });
                                let slider_state = slider.read(cx);
                                let limit = (value.limit_mib as f32)
                                    .clamp(slider_state.min_value(), slider_state.max_value());
                                slider.update(cx, |slider, cx| slider.set_value(limit, window, cx));

                                if !local {
                                    view.save_global_game(window, cx);
                                }

                                cx.notify();
                            }))
                    }),
                ),
                cx,
            ))
            .children(
                (game.memory.mode == MemoryMode::Manual)
                    .then(|| self.memory_panel(game.memory, settings.memory, cx)),
            )
            .children(
                cfg!(any(windows, target_os = "linux", target_os = "macos")).then(|| {
                    setting_row(
                        tr!("进程优先级"),
                        tr!("设置游戏进程的 CPU 调度优先级。"),
                        menu(
                            "game-process-priority",
                            tr!("进程优先级"),
                            &self.priority,
                            cx,
                        ),
                        cx,
                    )
                }),
            )
            .children(cfg!(any(windows, target_os = "linux")).then(|| {
                setting_row(
                    tr!("Java 线程调度"),
                    tr!("核心亲和性在游戏优先的基础上，按共享缓存或核心类型分配线程。下次启动时生效。"),
                    menu(
                        "game-java-scheduling",
                        tr!("Java 线程调度"),
                        &self.java_scheduling,
                        cx,
                    ),
                    cx,
                )
            }))
            .child(self.fold(
                "graphics-fold",
                tr!("图形设置"),
                tr!("选择渲染器和启动时优先使用的图形 API。"),
                graphics,
                ui.graphics_open,
                |state| &mut state.graphics_open,
                cx,
            ))
            .child(disclosure_body(
                "game-graphics-body",
                ui.graphics_open.then(|| self.graphics_rows(settings, cx)),
            ))
            .children((!self.local).then(|| {
                self.fold(
                    "jvm-args-fold",
                    tr!("高级启动选项"),
                    tr!("设置游戏进程的默认 JVM 参数。"),
                    "",
                    ui.args_open,
                    |state| &mut state.args_open,
                    cx,
                )
            }))
            .child(disclosure_body(
                "game-args-body",
                ui.args_open.then(|| {
                    div()
                        .children(self.local.then(|| {
                            setting_row(
                                tr!("JVM 参数"),
                                tr!("可为此实例指定独立的启动参数。"),
                                menu("game-args-mode", tr!("JVM 参数模式"), &self.custom_args, cx),
                                cx,
                            )
                        }))
                        .children(args_custom.then(|| {
                            inset(cx)
                                .child(technical_field(
                                    "game-jvm-arguments",
                                    tr!("JVM 参数"),
                                    &self.args,
                                    cx,
                                ))
                                .children(
                                    jvm_arguments(&game.jvm_args)
                                        .err()
                                        .map(|error| error_label(error.to_string(), cx)),
                                )
                        }))
                }),
            ))
            .children(
                settings
                    .java_error(&game.java, self.required)
                    .map(|error| inset(cx).child(error_label(error, cx))),
            )
    }

    fn graphics_rows(&self, settings: &GameSettings, cx: &App) -> Div {
        let android = cfg!(target_os = "android");
        let rows = div();
        #[cfg(target_os = "linux")]
        let rows = rows.child(setting_row(
            tr!("首选显卡"),
            if settings
                .platform
                .as_ref()
                .is_some_and(|p| p.vulkan_scanning)
            {
                tr!("正在检测显卡…")
            } else {
                tr!("选择游戏优先使用的显卡。实际设备以游戏日志为准。")
            },
            menu("preferred-gpu", tr!("首选显卡"), &self.gpu, cx),
            cx,
        ));

        rows
            .children((android && self.local).then(|| setting_row(
                tr!("游戏分辨率"), tr!("按屏幕宽高缩放游戏画面，不影响启动器和触控布局。"),
                menu("render-percent", tr!("游戏分辨率"), &self.render_percent, cx), cx,
            )))
            .children((android && self.local).then(|| setting_row(
                tr!("触控方案"), tr!("方案被删除时使用全局方案。"),
                menu("touch-profile", tr!("触控方案"), &self.touch_profile, cx), cx,
            )))
            .child(setting_row(
                tr!("OpenGL 渲染器"),
                if android {
                    tr!("默认使用 MobileGL。Zink 沿用下方的 Vulkan 驱动设置。")
                } else {
                    tr!("选择系统驱动、软件渲染或 Mesa Zink。")
                },
                menu("opengl-renderer", tr!("OpenGL 渲染器"), &self.opengl, cx),
                cx,
            ))
            .child(setting_row(
                tr!("Vulkan 驱动"),
                if settings
                    .platform
                    .as_ref()
                    .is_some_and(|host| host.vulkan_scanning)
                {
                    tr!("正在检查 Vulkan 驱动…")
                } else if android {
                    tr!("自动选择优先使用系统驱动。能力不足时尝试兼容的 Mesa 驱动。")
                } else {
                    tr!("选择已通过探测的 Vulkan 驱动。")
                },
                if android {
                    menu("vulkan-renderer", tr!("Vulkan 驱动"), &self.vulkan, cx)
                } else {
                    fixed_menu(menu_field(
                        "vulkan-renderer",
                        tr!("Vulkan 驱动"),
                        &self.vulkan,
                        tr!("请选择"),
                        Some(SETTINGS_MENU_WIDTH * 2.),
                        cx,
                    ))
                },
                cx,
            ))
            .child(setting_row(
                tr!("图形 API 优先级"),
                if android {
                    tr!("自动跟随游戏默认设置。原版 26.4 起优先 Vulkan，不可用时使用所选 OpenGL 渲染器。")
                } else {
                    tr!("支持的版本可选择原生 Vulkan。Mesa Zink 在 OpenGL 渲染器中设置。")
                },
                menu("graphics-api", tr!("图形 API 优先级"), &self.api, cx),
                cx,
            ))
    }

    fn fold(
        &self,
        id: &'static str,
        title: &'static str,
        description: &'static str,
        value: &str,
        expanded: bool,
        field: fn(&mut FormState) -> &mut bool,
        cx: &Context<AppShell>,
    ) -> Div {
        let state = self.ui.clone();

        disclosure(
            id,
            title,
            description,
            value,
            expanded,
            cx.listener(move |_, _, _, cx| {
                state.update(cx, |state, _| {
                    let open = field(state);
                    *open = !*open;
                });
                cx.notify();
            }),
            cx,
        )
    }

    fn memory_panel(&self, memory: MemorySetting, host: Option<MemoryInfo>, cx: &App) -> Div {
        let Some(host) = host else {
            return inset(cx).child(muted(
                tr_format!("分配给游戏 {} - 本机内存读数不可用", gib(memory.limit_mib)),
                cx,
            ));
        };

        let colors = palette(cx);
        let limit = memory.limit_mib.clamp(host.minimum(), host.total_mib);
        let slider = square_slider(&self.slider, &self.slider_focus, tr!("最大游戏内存（MiB）"));
        let used = host.total_mib.saturating_sub(host.available_mib);
        let allocation = limit.min(host.available_mib);
        let percent = |value| relative(value as f32 / host.total_mib as f32);

        inset(cx)
            .px(SPACE_S4 + SLIDER_THUMB_SIZE / 2.)
            .gap_0()
            .child(
                row()
                    .justify_between()
                    .flex_wrap()
                    .child(legend(
                        tr!("分配占用内存"),
                        gib(limit),
                        Some(colors.memory_used),
                        cx,
                    ))
                    .child(legend(tr!("可分配最大内存"), gib(host.total_mib), None, cx).ml_auto()),
            )
            .child(slider)
            .child(
                column()
                    .gap(SPACE_S1)
                    .child(
                        row()
                            .justify_between()
                            .flex_wrap()
                            .child(legend(
                                tr!("已使用内存"),
                                format!("{} / {}", gib(used), gib(host.total_mib)),
                                Some(colors.memory_used),
                                cx,
                            ))
                            .child(legend(
                                tr!("分配给游戏"),
                                gib(limit),
                                Some(colors.memory_allocated),
                                cx,
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .w_full()
                            .h(LINEAR_TRACK_HEIGHT)
                            .bg(colors.surface_hover)
                            .border(STROKE_CONTROL)
                            .border_color(colors.border_control)
                            .child(div().h_full().w(percent(used)).bg(colors.memory_used))
                            .child(
                                div()
                                    .h_full()
                                    .w(percent(allocation))
                                    .bg(colors.memory_allocated),
                            ),
                    ),
            )
            .children((limit > host.available_mib).then(|| {
                error_label(
                    tr_format!("超出当前可用内存 {}", gib(limit - host.available_mib)),
                    cx,
                )
            }))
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
                    choice: JavaChoice::Runtime(entry.executable.clone()),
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
        number: &'static str,
        title: &'static str,
        cx: &App,
    ) -> Div {
        self.workspace_panel(cx)
            .gap_0()
            .py(SPACE_S2)
            .child(self.detail_section(number, title, cx))
    }

    pub(super) fn game_settings_page(
        &self,
        mut page: PageScaffold,
        cx: &Context<Self>,
    ) -> PageScaffold {
        let Some(form) = &self.game_settings.form else {
            return page;
        };

        let settings = &self.game_settings;
        let surface = self.appearance.workspace_surface(cx);
        let integrity = form.integrity.clone();
        let sync_game_language = form.sync_game_language.clone();
        let advanced = self
            .settings_group("02", tr!("全局游戏设置"), cx)
            .child(form.game.rows(settings, surface, cx));
        #[cfg(not(target_os = "android"))]
        let advanced = advanced.child(form.commands.render(&settings.saved.commands, cx));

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

        page = page.body(
            column()
                .gap(SPACE_S4)
                .child(
                    self.settings_group("01", tr!("基本设置"), cx)
                        .child(
                            setting_row(
                                tr!("语言"),
                                &tr_format!("当前界面语言 - {}", Locale::current().display_name()),
                                menu("launcher-language", tr!("语言"), &form.language, cx),
                                cx,
                            )
                            .border_t(px(0.)),
                        )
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
                            tr!("决定新建实例的存档、模组和设置的位置。已有实例保留当前目录。"),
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
                            tr!("用于 Minecraft 和支持镜像的加载器。自动选择按实际传输速度分流。"),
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
                                tr!("设置启动时的窗口模式。")
                            } else {
                                tr!("当前窗口系统不提供全屏窗口模式。")
                            },
                            window,
                            cx,
                        )),
                )
                .child(advanced),
        );
        page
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

fn gib(mib: u32) -> String {
    let value = format!("{:.2}", f64::from(mib) / 1024.);
    format!("{} GiB", value.trim_end_matches('0').trim_end_matches('.'))
}

#[cfg(target_os = "linux")]
fn gpu_choices(
    local: bool,
    settings: &GameSettings,
    selected: Option<&String>,
) -> Vec<Choice<Option<String>>> {
    let mut choices = options(local, [(String::new(), "系统默认")]);
    let host = settings.platform.as_ref();

    if let Some(host) = host {
        choices.extend(
            host.adapters
                .iter()
                .map(|gpu| Choice::new(Some(gpu.key.clone()), gpu.label.clone())),
        );
    }

    if let Some(saved) = selected.filter(|k| !k.is_empty())
        && !host.is_some_and(|p| p.adapters.iter().any(|gpu| &gpu.key == saved))
    {
        let label = if host.is_some_and(|p| p.vulkan_scanning) {
            tr!("正在检测显卡…")
        } else {
            tr!("已保存的显卡不可用")
        };

        choices.push(Choice::new(Some(saved.clone()), label));
    }

    choices
}

fn vulkan_choices(
    local: bool,
    settings: &GameSettings,
    _selected: Option<&VulkanDriver>,
) -> Vec<Choice<Option<VulkanDriver>>> {
    #[cfg(target_os = "android")]
    {
        let mut choices = options(
            local,
            [
                (VulkanDriver::System, "自动选择"),
                (VulkanDriver::AndroidSystem, "系统 Vulkan"),
            ],
        );

        if let Some(name) = settings.platform.as_ref().and_then(|host| host.mesa_driver) {
            choices.push(Choice::new(Some(VulkanDriver::AndroidMesa), name));
        } else if _selected == Some(&VulkanDriver::AndroidMesa) {
            // Keep the saved preference while the GPU scan is still pending.
            choices.push(Choice::new(Some(VulkanDriver::AndroidMesa), "Mesa"));
        }

        choices
    }
    #[cfg(not(target_os = "android"))]
    {
        let mut choices = options(local, [(VulkanDriver::System, "系统默认")]);
        if let Some(host) = &settings.platform {
            choices.extend(host.vulkan_drivers.iter().map(|(path, label)| {
                Choice::new(Some(VulkanDriver::Manifest(path.clone())), label.clone())
            }));
        }

        choices
    }
}

pub(super) fn menu<T: Clone + PartialEq + 'static>(
    id: &'static str,
    label: &'static str,
    state: &Entity<SelectFieldState<T>>,
    cx: &App,
) -> AnyElement {
    fixed_menu(menu_field(id, label, state, tr!("请选择"), None, cx))
}

fn fixed_menu(control: impl IntoElement) -> AnyElement {
    div()
        .w(if cfg!(target_os = "android") {
            SETTINGS_MENU_WIDTH + SPACE_S12
        } else {
            SETTINGS_MENU_WIDTH
        })
        .max_w_full()
        .flex_shrink_0()
        .child(control)
        .into_any_element()
}

pub(super) fn card(surface: Hsla, cx: &App) -> Div {
    panel_on(surface, cx)
        .w_full()
        .gap_0()
        .p_0()
        .border_t(px(0.))
}

fn inset(cx: &App) -> Div {
    column()
        .px(SPACE_S4)
        .py(SPACE_S2)
        .border_t(STROKE_DIVIDER)
        .border_color(palette(cx).border)
}

fn error_label(text: String, cx: &App) -> Div {
    TEXT_CAPTION.apply(crate::design_system::status(
        text,
        crate::design_system::StatusTone::Danger,
        cx,
    ))
}

fn legend(label: &'static str, value: String, fill: Option<gpui_kit::Hsla>, cx: &App) -> Div {
    TEXT_CAPTION.apply(
        row()
            .gap(SPACE_S1)
            .child(
                div()
                    .size(ICON_SMALL)
                    .border(STROKE_CONTROL)
                    .border_color(palette(cx).border_control)
                    .when_some(fill, |mark, fill| mark.bg(fill)),
            )
            .child(muted(label, cx))
            .child(div().child(value)),
    )
}

fn setting_labels(title: &'static str, description: &str, cx: &App) -> Div {
    column()
        .gap_0()
        .child(
            TEXT_BODY.apply(
                div()
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .child(title),
            ),
        )
        .children(
            (!description.is_empty())
                .then(|| TEXT_CAPTION.apply(muted(description.to_owned(), cx))),
        )
}

// A variable number of buttons needs a bounded row before flex wrapping can work.
pub(super) fn setting_group(title: &'static str, description: &str, buttons: Div, cx: &App) -> Div {
    column()
        .w_full()
        .px(SPACE_S4)
        .py(SPACE_S2)
        .gap(SPACE_S2)
        .border_t(STROKE_DIVIDER)
        .border_color(palette(cx).border)
        .child(setting_labels(title, description, cx))
        .child(buttons.w_full().min_w_0().flex_wrap().gap(SPACE_S2))
}

pub(super) fn setting_row(
    title: &'static str,
    description: &str,
    control: impl IntoElement,
    cx: &App,
) -> Div {
    let content = row()
        .justify_between()
        .w_full()
        .px(SPACE_S4)
        .when_else(
            cfg!(target_os = "android"),
            |row| row.min_h(CONTROL_ANDROID_MIN_TARGET_DP),
            |row| row.py(SPACE_S2),
        )
        .child(
            setting_labels(title, description, cx)
                .flex_1()
                .when(cfg!(target_os = "android"), |labels| labels.py(SPACE_S2)),
        )
        .child(control);

    content
        .border_t(STROKE_DIVIDER)
        .border_color(palette(cx).border)
}

fn disclosure(
    id: &'static str,
    title: &'static str,
    description: &'static str,
    value: &str,
    open: bool,
    click: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Div {
    div()
        .min_w_0()
        .flex_1()
        .border_t(STROKE_DIVIDER)
        .border_color(palette(cx).border)
        .child(
            Button::with_content(
                id,
                format!("{title} - {}", if open { tr!("收起") } else { tr!("展开") }),
                row()
                    .w_full()
                    .justify_between()
                    .py(SPACE_S1)
                    .child(
                        column()
                            .flex_1()
                            .gap_0()
                            .child(
                                TEXT_BODY.apply(
                                    div()
                                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                        .child(title),
                                ),
                            )
                            .child(TEXT_CAPTION.apply(muted(description, cx))),
                    )
                    .child(
                        row()
                            .gap(SPACE_S2)
                            .min_w_0()
                            .child(
                                TEXT_CAPTION
                                    .apply(muted(value.to_owned(), cx).truncate().max_w(px(176.))),
                            )
                            .child(inline_icon(if open {
                                IconName::ChevronDown
                            } else {
                                IconName::ChevronRight
                            })),
                    ),
            )
            .full_width()
            .tile()
            .variant(ButtonVariant::Ghost)
            .on_click(click),
        )
}
