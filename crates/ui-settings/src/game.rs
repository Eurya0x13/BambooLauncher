#[cfg(not(target_os = "android"))]
use std::path::PathBuf;

use gpui_kit::base::slider::{SliderEvent, SliderState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Div, Entity, FocusHandle, Hsla, IntoElement,
    ParentElement as _, Pixels, Styled as _, Window, div, px, relative,
};

use crate::{
    design_system::{
        Button, ButtonVariant, Choice, ControlSize, IconName, InputEvent, SelectEvent,
        SelectFieldState, TextareaState, disclosure_body, inline_icon, menu_field, new_select,
        palette, segmented, square_slider, technical_field, tokens::*,
    },
    i18n::{LanguageChanged, LanguagePreference},
};
use bamboo_instance::settings::{
    GameDownloadSource, GameOptions, GlobalSettings, GraphicsApi, InstanceOptions, Isolation,
    JavaChoice, JavaScheduling, MemoryInfo, MemoryMode, MemorySetting, OpenGlRenderer, Priority,
    VulkanDriver, WindowMode, jvm_arguments,
};

use bamboo_ui_widgets::{column, muted, panel_on, row, select};

const SETTING_ROW_HEIGHT: Pixels = METRIC_SETTINGS_ROW;

pub trait GameHost: Sized + 'static {
    #[cfg(not(target_os = "android"))]
    fn setting_choice<T: Clone + PartialEq + 'static>(
        id: &'static str,
        label: &'static str,
        state: &SettingChoice<T>,
        cx: &App,
    ) -> AnyElement;

    fn game_settings_mut(&mut self) -> &mut GameSettings;
    fn save_global_game(&mut self, window: &mut Window, cx: &mut Context<Self>);
    fn schedule_game_save(&mut self, window: &mut Window, cx: &mut Context<Self>);
    fn confirm_shared_directory(
        &mut self,
        field: Entity<SelectFieldState<Isolation>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    );
    fn reset_instance_form(&mut self, window: &mut Window, cx: &mut Context<Self>);
    fn open_java_settings(&mut self, window: &mut Window, cx: &mut Context<Self>);
    #[cfg(not(target_os = "android"))]
    fn apply_commands(&mut self, window: &mut Window, cx: &mut Context<Self>);
}

#[derive(Clone)]
pub struct JavaEntry {
    pub choice: JavaChoice,
    pub label: String,
    pub summary: String,
    pub major: u8,
}

#[derive(Default)]
pub struct Platform {
    pub borderless: bool,
    pub software_gl: bool,
    pub zink: bool,
    #[cfg(target_os = "linux")]
    pub vulkan_candidates: Vec<PathBuf>,
    #[cfg(target_os = "linux")]
    pub adapters: Vec<bamboo_launch::launch::vulkan::gpu::Adapter>,
    #[cfg(target_os = "android")]
    pub mesa_driver: Option<&'static str>,
    #[cfg(not(target_os = "android"))]
    pub vulkan_drivers: Vec<(PathBuf, String)>,
    pub vulkan_scanning: bool,
}

pub fn graphics_api_label(api: GraphicsApi) -> &'static str {
    match api {
        GraphicsApi::Auto => tr!("自动"),
        GraphicsApi::OpenGl => tr!("OpenGL 优先"),
        GraphicsApi::Vulkan => tr!("原生 Vulkan 优先"),
        GraphicsApi::LegacyZink => tr!("原设置 - Mesa Zink"),
    }
}

pub struct GameSettings {
    pub saved: GlobalSettings,
    pub directories: super::directories::State,
    pub form: Option<GlobalForm>,
    pub platform: Option<Platform>,
    pub memory: Option<MemoryInfo>,
    pub java: Vec<JavaEntry>,
    #[cfg(any(target_os = "linux", target_os = "android"))]
    pub vulkan_scan_started: bool,
}

impl GameSettings {
    pub fn new(saved: GlobalSettings) -> Self {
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
            java: bamboo_java::java::ANDROID_JAVA_VERSIONS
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

    pub fn prepare(&mut self) {
        self.platform.get_or_insert_with(|| {
            #[cfg(not(target_os = "android"))]
            {
                let platform = bamboo_launch::launch::HostOptions::read();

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

    pub fn java_label(&self, choice: &JavaChoice, required: Option<u8>) -> String {
        #[cfg(target_os = "android")]
        let required = required.and_then(bamboo_java::java::android_auto_java);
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

    pub fn java_error(&self, choice: &JavaChoice, required: Option<u8>) -> Option<String> {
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
                .map(|entry| {
                    #[cfg(not(target_os = "android"))]
                    if !local && let Some(label) = self.runtime_location_label(entry) {
                        return Choice::new(Some(entry.choice.clone()), label);
                    }
                    Choice::new(Some(entry.choice.clone()), entry.label.clone())
                }),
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

    // The same release may be installed at multiple paths. Put the shortest
    // distinguishing path first, so even a narrow menu shows the difference.
    #[cfg(not(target_os = "android"))]
    fn runtime_location_label(&self, entry: &JavaEntry) -> Option<String> {
        let JavaChoice::Runtime(path) = &entry.choice else {
            return None;
        };
        let shared = self
            .java
            .iter()
            .filter_map(|other| {
                let JavaChoice::Runtime(second) = &other.choice else {
                    return None;
                };
                (entry.label == other.label && path != second).then(|| {
                    path.components()
                        .rev()
                        .zip(second.components().rev())
                        .take_while(|(a, b)| a == b)
                        .count()
                })
            })
            .max()?;
        let prefix = path.ancestors().nth(shared)?.parent()?;
        let suffix = path.strip_prefix(prefix).ok()?;
        let location = if shared == 0 {
            suffix
        } else {
            suffix.parent()?
        };
        Some(format!("{} - {}", location.display(), entry.label))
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
pub mod automation;

pub struct GlobalForm {
    pub pending_save: Option<gpui_kit::Task<()>>,
    #[cfg(not(target_os = "android"))]
    pub commands: automation::Form,
    pub language: Entity<SelectFieldState<LanguagePreference>>,
    pub sync_game_language: Entity<bool>,
    pub isolation: Entity<SelectFieldState<Isolation>>,
    pub accepted_isolation: Isolation,
    pub window_mode: Entity<SelectFieldState<WindowMode>>,
    pub integrity: Entity<bool>,
    pub download_source: Entity<SelectFieldState<GameDownloadSource>>,
    pub game: AdvancedForm,
}

impl GlobalForm {
    pub fn window_choices(settings: &GameSettings) -> Vec<Choice<WindowMode>> {
        let platform = settings.platform.as_ref();
        WindowMode::OPTIONS
            .into_iter()
            .filter(|(mode, _)| {
                *mode != WindowMode::Borderless
                    || platform.is_some_and(|host| host.borderless)
                    || *mode == settings.saved.window_mode
            })
            .map(|(value, label)| Choice::localized(value, label))
            .collect()
    }

    pub fn language_choices() -> Vec<Choice<LanguagePreference>> {
        LanguagePreference::OPTIONS
            .map(|value| Choice::localized(value, value.label()))
            .into()
    }

    pub fn isolation_choices() -> Vec<Choice<Isolation>> {
        Isolation::OPTIONS
            .map(|(value, label)| Choice::localized(value, label))
            .into()
    }

    pub fn source_choices() -> Vec<Choice<GameDownloadSource>> {
        GameDownloadSource::OPTIONS
            .map(|(value, label)| Choice::localized(value, label))
            .into()
    }

    pub fn new(
        settings: &GameSettings,
        window: &mut Window,
        cx: &mut Context<impl GameHost>,
    ) -> Self {
        let saved = &settings.saved;
        let window_choices = Self::window_choices(settings);
        let game = &saved.game;
        let isolation = new_select(Self::isolation_choices(), saved.isolation, window, cx);

        cx.subscribe_in(&isolation, window, |view, field, event, window, cx| {
            let SelectEvent::Confirm(Some(choice)) = *event else {
                return;
            };

            let Some(form) = &mut view.game_settings_mut().form else {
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
            view.confirm_shared_directory(field, window, cx);
        })
        .detach();
        let form = Self {
            pending_save: None,
            language: select(
                Self::language_choices(),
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
                Self::source_choices(),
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
            cx: &mut Context<impl GameHost>,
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

    pub fn value(&self, saved: &GlobalSettings, cx: &App) -> GlobalSettings {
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

pub struct FormState {
    pub expanded: bool,
    pub java_open: bool,
    pub graphics_open: bool,
    pub args_open: bool,
    pub memory: Option<MemorySetting>,
}

/// Keep the standard form and the scene popup on the same option snapshot.
/// Device and runtime discovery may replace that snapshot while the form is open.
pub struct SettingChoice<T: Clone + PartialEq + 'static> {
    state: Entity<SelectFieldState<Option<T>>>,
    items: std::cell::RefCell<std::rc::Rc<[Choice<Option<T>>]>>,
}

impl<T: Clone + PartialEq + 'static> std::ops::Deref for SettingChoice<T> {
    type Target = Entity<SelectFieldState<Option<T>>>;

    fn deref(&self) -> &Self::Target {
        &self.state
    }
}

impl<T: Clone + PartialEq + 'static> SettingChoice<T> {
    fn new(
        choices: Vec<Choice<Option<T>>>,
        value: Option<T>,
        window: &mut Window,
        cx: &mut Context<impl GameHost>,
    ) -> Self {
        let items = std::cell::RefCell::new(choices.clone().into());
        let state = select(choices, value, window, cx, |_, _, _| {});
        Self { state, items }
    }

    pub fn items(&self) -> std::rc::Rc<[Choice<Option<T>>]> {
        self.items.borrow().clone()
    }

    fn snapshot(&self, choices: Vec<Choice<Option<T>>>) -> Vec<Choice<Option<T>>> {
        self.items.replace(choices.clone().into());
        choices
    }
}

pub struct AdvancedForm {
    pub local: bool,
    pub required: Option<u8>,
    pub ui: Entity<FormState>,
    pub java: SettingChoice<JavaChoice>,
    pub slider: Entity<SliderState>,
    pub slider_focus: FocusHandle,
    pub priority: SettingChoice<Priority>,
    pub java_scheduling: SettingChoice<JavaScheduling>,
    pub api: SettingChoice<GraphicsApi>,
    pub render_percent: Entity<SelectFieldState<Option<u8>>>,
    pub touch_profile: Entity<SelectFieldState<Option<String>>>,
    pub opengl: SettingChoice<OpenGlRenderer>,
    pub vulkan: SettingChoice<VulkanDriver>,
    pub saved_vulkan: Option<VulkanDriver>,
    #[cfg(target_os = "linux")]
    pub gpu: SettingChoice<String>,
    pub custom_args: SettingChoice<bool>,
    pub args: Entity<TextareaState>,
}

impl AdvancedForm {
    pub fn instance(
        settings: &GameSettings,
        values: InstanceOptions,
        required: Option<u8>,
        window: &mut Window,
        cx: &mut Context<impl GameHost>,
    ) -> Self {
        Self::with_options(settings, true, values, required, window, cx)
    }

    fn with_options(
        settings: &GameSettings,
        local: bool,
        values: InstanceOptions,
        required: Option<u8>,
        window: &mut Window,
        cx: &mut Context<impl GameHost>,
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
            let store = bamboo_controls::touch_controls::load_store(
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
            java: SettingChoice::new(
                settings.java_choices(local, required, values.java.clone()),
                values.java,
                window,
                cx,
            ),
            priority: SettingChoice::new(
                options(local, Priority::OPTIONS),
                values.priority,
                window,
                cx,
            ),
            java_scheduling: SettingChoice::new(
                options(local, JavaScheduling::OPTIONS),
                values.java_scheduling,
                window,
                cx,
            ),
            api: SettingChoice::new(api, values.api, window, cx),
            render_percent: select(scales, values.render_percent, window, cx, |_, _, _| {}),
            touch_profile: select(layouts, values.touch_profile, window, cx, |_, _, _| {}),
            opengl: SettingChoice::new(gl, values.opengl, window, cx),
            #[cfg(target_os = "linux")]
            gpu: SettingChoice::new(
                gpu_choices(local, settings, values.gpu.as_ref()),
                values.gpu,
                window,
                cx,
            ),
            saved_vulkan: values.vulkan.clone(),
            vulkan: SettingChoice::new(vk, values.vulkan, window, cx),
            custom_args: SettingChoice::new(
                options(true, [(true, "自定义")]),
                values.jvm_args.is_some().then_some(true),
                window,
                cx,
            ),
        }
    }

    pub fn sync_java(&self, settings: &GameSettings, window: &mut Window, cx: &mut App) {
        self.java.update(cx, |field, cx| {
            let selected = field.selected_value().cloned().flatten();
            field.set_items(
                self.java.snapshot(settings.java_choices(
                    self.local,
                    self.required,
                    selected.clone(),
                )),
                window,
                cx,
            );
            field.set_selected_value(&selected, window, cx);
        });
    }

    #[cfg(any(target_os = "linux", target_os = "android"))]
    pub fn sync_vulkan(&self, settings: &GameSettings, window: &mut Window, cx: &mut App) {
        #[cfg(target_os = "linux")]
        self.gpu.update(cx, |field, cx| {
            let value = field.selected_value().cloned().flatten();
            field.set_items(
                self.gpu
                    .snapshot(gpu_choices(self.local, settings, value.as_ref())),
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
                self.vulkan
                    .snapshot(vulkan_choices(self.local, settings, value.as_ref())),
                window,
                cx,
            );
            field.set_selected_value(&value, window, cx);
        });
    }

    pub fn set_java_requirement(
        &mut self,
        required: Option<u8>,
        settings: &GameSettings,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.required = required;
        self.sync_java(settings, window, cx);
    }

    pub fn values(&self, cx: &App) -> InstanceOptions {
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

    pub fn error(&self, settings: &GameSettings, cx: &App) -> Option<String> {
        let game = self.values(cx).resolve(&settings.saved.game);

        settings.java_error(&game.java, self.required).or_else(|| {
            jvm_arguments(&game.jvm_args)
                .err()
                .map(|error| error.to_string())
        })
    }

    pub fn reset(&self, global: &GameOptions, window: &mut Window, cx: &mut App) {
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

    pub fn sync_inherited_memory(&self, memory: MemorySetting, window: &mut Window, cx: &mut App) {
        if self.ui.read(cx).memory.is_none() {
            let slider = self.slider.read(cx);
            let limit = (memory.limit_mib as f32).clamp(slider.min_value(), slider.max_value());

            if slider.value().end() != limit {
                self.slider
                    .update(cx, |slider, cx| slider.set_value(limit, window, cx));
            }
        }
    }

    pub fn instance_panel(
        &self,
        settings: &GameSettings,
        surface: Hsla,
        cx: &Context<impl GameHost>,
    ) -> impl IntoElement {
        column()
            .gap(SPACE_S1)
            .child(TEXT_LABEL.apply(div().child(tr!("实例游戏设置"))))
            .child(self.instance_game_rows(settings, card(surface, cx), cx))
    }

    pub fn detail_panel(
        &self,
        settings: &GameSettings,
        cx: &Context<impl GameHost>,
    ) -> impl IntoElement {
        self.instance_game_rows(settings, column().w_full().gap_0(), cx)
    }

    fn instance_game_rows(
        &self,
        settings: &GameSettings,
        container: Div,
        cx: &Context<impl GameHost>,
    ) -> Div {
        let ui = self.ui.read(cx);
        let customized = self.values(cx) != InstanceOptions::default();
        let restore = customized.then(|| {
            Button::new("restore-global-game", tr!("恢复跟随全局"))
                .tile()
                .size(ControlSize::Small)
                .variant(ButtonVariant::Ghost)
                .on_click(cx.listener(|view, _, window, cx| {
                    view.reset_instance_form(window, cx);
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
            .child(
                setting_row(
                    tr!("高级游戏设置"),
                    tr!("按项覆盖全局游戏设置。"),
                    row().gap(SPACE_S1).children(restore).child(collapse),
                    cx,
                )
                .border_t(px(0.)),
            )
            .child(disclosure_body(
                "instance-game-body",
                ui.expanded.then(|| self.rows(settings, cx)),
            ))
    }

    fn choice<T: Clone + PartialEq + 'static, H: GameHost>(
        &self,
        id: &'static str,
        label: &'static str,
        state: &SettingChoice<T>,
        cx: &Context<H>,
    ) -> AnyElement {
        #[cfg(not(target_os = "android"))]
        let control = H::setting_choice(id, label, state, cx);
        #[cfg(target_os = "android")]
        let control = menu(id, label, state, cx);
        control
    }

    pub fn rows(&self, settings: &GameSettings, cx: &Context<impl GameHost>) -> Div {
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
            ))
            .child(disclosure_body(
                "game-java-body",
                ui.java_open.then(|| {
                    let runtime =
                        self.choice("game-java-runtime", tr!("Java 运行时"), &self.java, cx);
                    let description = settings.java_label(&game.java, self.required);
                    #[cfg(not(target_os = "android"))]
                    if self.local {
                        return setting_row(tr!("实例 Java"), &description, runtime, cx);
                    }

                    setting_row(
                        if self.local {
                            tr!("实例 Java")
                        } else {
                            tr!("默认 Java")
                        },
                        &description,
                        row()
                            .when(!cfg!(target_os = "android"), setting_actions)
                            .gap(SPACE_S2)
                            .child(runtime)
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
                                    |view, _, window, cx| view.open_java_settings(window, cx),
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
                {
                    let local = self.local;
                    let state = self.ui.clone();
                    let slider = self.slider.clone();

                    segmented(
                        "memory-mode",
                        tr!("内存分配"),
                        &[(None, tr!("自动分配")), (None, tr!("手动分配"))],
                        usize::from(game.memory.mode == MemoryMode::Manual),
                        cx.listener(move |view, index: &usize, window, cx| {
                            let mode = if *index == 0 {
                                MemoryMode::Auto
                            } else {
                                MemoryMode::Manual
                            };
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
                        }),
                        cx,
                    )
                },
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
                        self.choice(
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
                    tr!("控制线程在处理器核心上的分配，下次启动时生效。"),
                    self.choice(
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
                                if cfg!(target_os = "android") {
                                    tr!("JVM 参数")
                                } else {
                                    tr!("JVM 参数模式")
                                },
                                tr!("可为此实例指定独立的启动参数。"),
                                self.choice(
                                    "game-args-mode",
                                    tr!("JVM 参数模式"),
                                    &self.custom_args,
                                    cx,
                                ),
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

    fn graphics_rows(&self, settings: &GameSettings, cx: &Context<impl GameHost>) -> Div {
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
            self.choice("preferred-gpu", tr!("首选显卡"), &self.gpu, cx),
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
                self.choice("opengl-renderer", tr!("OpenGL 渲染器"), &self.opengl, cx),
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
                self.choice("vulkan-renderer", tr!("Vulkan 驱动"), &self.vulkan, cx),
                cx,
            ))
            .child(setting_row(
                tr!("图形 API 优先级"),
                if android {
                    tr!("自动跟随游戏默认设置。原版 26.4 起优先 Vulkan，不可用时使用所选 OpenGL 渲染器。")
                } else {
                    tr!("支持的版本可选择原生 Vulkan。Mesa Zink 在 OpenGL 渲染器中设置。")
                },
                self.choice("graphics-api", tr!("图形 API 优先级"), &self.api, cx),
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
        cx: &Context<impl GameHost>,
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
            .px(SLIDER_THUMB_SIZE / 2.)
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
                            .rounded_full()
                            .overflow_hidden()
                            .bg(colors.surface_pressed)
                            .child(
                                div()
                                    .h_full()
                                    .w(percent(used))
                                    .rounded_l_full()
                                    .bg(colors.memory_used),
                            )
                            .child(
                                div()
                                    .h_full()
                                    .w(percent(allocation))
                                    .rounded_r_full()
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

pub fn gib(mib: u32) -> String {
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

pub fn menu<T: Clone + PartialEq + 'static>(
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

pub fn card(surface: Hsla, cx: &App) -> Div {
    panel_on(surface, cx)
        .w_full()
        .gap_0()
        .px(SPACE_S4)
        .py(SPACE_S2)
}

fn inset(cx: &App) -> Div {
    column()
        .py(SPACE_S2)
        .border_t(STROKE_DIVIDER)
        .border_color(palette(cx).divider())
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
                    .size(SPACE_S3)
                    .rounded_full()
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
pub fn setting_group(title: &'static str, description: &str, buttons: Div, cx: &App) -> Div {
    column()
        .w_full()
        .py(SPACE_S3)
        .gap(SPACE_S2)
        .border_t(STROKE_DIVIDER)
        .border_color(palette(cx).divider())
        .child(setting_labels(title, description, cx))
        .child(buttons.w_full().min_w_0().flex_wrap().gap(SPACE_S2))
}

/// Reserve space for the label and give grouped menus a definite width for their relative cap.
pub fn setting_actions(group: Div) -> Div {
    group.w(relative(0.70)).min_w_0().justify_end()
}

pub fn setting_row(
    title: &'static str,
    description: &str,
    control: impl IntoElement,
    cx: &App,
) -> Div {
    let content = row()
        .justify_between()
        .w_full()
        .when_else(
            cfg!(target_os = "android"),
            |row| row.min_h(CONTROL_ANDROID_MIN_TARGET_DP),
            |row| row.min_h(ui_length(SETTING_ROW_HEIGHT)),
        )
        .py(SPACE_S1)
        .child(
            setting_labels(title, description, cx)
                .flex_1()
                .when(!cfg!(target_os = "android"), |labels| labels.min_w_0())
                .when(cfg!(target_os = "android"), |labels| labels.py(SPACE_S2)),
        )
        .child(control);

    content
        .border_t(STROKE_DIVIDER)
        .border_color(palette(cx).divider())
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
        .border_color(palette(cx).divider())
        .child(
            Button::with_content(
                id,
                format!("{title} - {}", if open { tr!("收起") } else { tr!("展开") }),
                row()
                    .w_full()
                    .justify_between()
                    .when(!cfg!(target_os = "android"), |row| {
                        row.min_h(ui_length(SETTING_ROW_HEIGHT - SPACE_S3))
                    })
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
                            .children(
                                (!description.is_empty())
                                    .then(|| TEXT_CAPTION.apply(muted(description, cx))),
                            ),
                    )
                    .child(
                        row()
                            .gap(SPACE_S2)
                            .min_w_0()
                            .child(
                                TEXT_CAPTION.apply(
                                    muted(value.to_owned(), cx)
                                        .truncate()
                                        .max_w(METRIC_OPTION_NARROW),
                                ),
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
            .padding(-STROKE_CONTROL, SPACE_S1)
            .variant(ButtonVariant::Ghost)
            .on_click(click),
        )
}
