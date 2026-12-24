use std::{collections::HashMap, fs, path::PathBuf, sync::Arc, time::Duration};

use anyhow::{Context as _, Result};
use gpui_kit::base::slider::{SliderEvent, SliderState};
use gpui_kit::component::{input::InputState, select::SelectEvent};
use gpui_kit::{
    App, AppContext as _, Context, Entity, FocusHandle, Hsla, PathPromptOptions, RenderImage, Task,
    Window,
};
use image::RgbaImage;
use serde::{Deserialize, Serialize};

use super::{ThemePreference, preference_path, wallpaper};
use crate::design_system::{Appearance, Choice, SelectFieldState, accent_palette, new_select};
use crate::desktop::{app_shell::AppShell, store};

mod page;
mod stage;

#[cfg(not(target_os = "android"))]
use crate::desktop::launch::behavior::Action as LaunchAction;

const PALETTES: [(u32, &str); 8] = [
    (0x179b74, "竹色"),
    (0x146b55, "松绿"),
    (0x398add, "湖蓝"),
    (0x847ae1, "紫藤"),
    (0xce4d7a, "玫红"),
    (0xbf7a1e, "琥珀"),
    (0xe94f4a, "朱红"),
    (0x73837b, "石灰"),
];

#[derive(Clone, Copy, Default, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
enum Background {
    #[default]
    Solid,
    Builtin,
    Custom,
}

impl Background {
    const OPTIONS: [(Self, &'static str); 3] = [
        (Self::Solid, "纯色"),
        (Self::Builtin, "内置壁纸"),
        (Self::Custom, "自定义图片"),
    ];

    fn path(self) -> Option<PathBuf> {
        (self == Self::Custom)
            .then(|| preference_path().map(|path| path.with_file_name("wallpaper.png")))
            .flatten()
    }
}

#[derive(Clone, Copy, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum InstanceView {
    #[default]
    Grid,
    List,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(default)]
struct Preferences {
    mode: ThemePreference,
    accent: Option<u32>,
    background: Background,
    opacity: u8,
    blur: u8,
    scale: u8,
    instance_view: InstanceView,
    compact: bool,
    reduce_motion: Option<bool>,
    #[cfg(not(target_os = "android"))]
    after_launch: LaunchAction,
    #[cfg(not(target_os = "android"))]
    restore_window: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            mode: ThemePreference::Dark,
            accent: None,
            background: Background::Solid,
            opacity: 45,
            blur: 0,
            scale: 100,
            instance_view: InstanceView::Grid,
            compact: false,
            reduce_motion: None,
            #[cfg(not(target_os = "android"))]
            after_launch: LaunchAction::Keep,
            #[cfg(not(target_os = "android"))]
            restore_window: true,
        }
    }
}

impl Preferences {
    fn apply_motion(&self, cx: &mut App) {
        use gpui_kit::base::{ReduceMotionPreference, set_reduce_motion_preference};

        if let Some(reduce) = self.reduce_motion {
            let preference = if reduce {
                ReduceMotionPreference::Reduce
            } else {
                ReduceMotionPreference::Allow
            };

            set_reduce_motion_preference(preference, cx);
        }
    }

    fn load() -> Result<Self> {
        let Some(path) = preferences_path() else {
            return Ok(Self::default());
        };

        let mut saved: Self = match fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes)?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                let mut defaults = Self::default();
                if let Some(mode) = preference_path()
                    .and_then(|path| fs::read_to_string(path).ok())
                    .and_then(|value| ThemePreference::parse(value.trim()))
                {
                    defaults.mode = mode;
                }

                defaults
            }
            Err(error) => return Err(error.into()),
        };
        saved.accent = saved.accent.filter(|color| *color <= 0xffffff);
        saved.opacity = saved.opacity.min(100);
        saved.blur = saved.blur.min(24);
        saved.scale = saved.scale.clamp(80, 150);

        Ok(saved)
    }

    fn save(self) -> Result<()> {
        let path = preferences_path().context(tr!("保存目录无效"))?;
        fs::create_dir_all(path.parent().context(tr!("保存目录无效"))?)?;
        store::write(&path, &self)
    }
}

fn preferences_path() -> Option<PathBuf> {
    preference_path().map(|path| path.with_file_name("appearance.json"))
}

#[derive(Clone, Copy)]
enum RangeKind {
    Opacity,
    Blur,
    Scale,
}

impl RangeKind {
    fn slider(self, state: Preferences, cx: &mut App) -> RangeControl {
        let (min, max, step, value): (u8, u8, u8, u8) = match self {
            Self::Opacity => (0, 100, 5, state.opacity),
            Self::Blur => (0, 24, 1, state.blur),
            Self::Scale => (80, 150, 5, state.scale),
        };

        RangeControl {
            state: cx.new(|_| {
                SliderState::new()
                    .min(f32::from(min))
                    .max(f32::from(max))
                    .step(f32::from(step))
                    .default_value(f32::from(value))
            }),
            focus: cx.focus_handle(),
        }
    }
}

struct RangeControl {
    state: Entity<SliderState>,
    focus: FocusHandle,
}

struct ColorDialog {
    focus: FocusHandle,
    input: Entity<InputState>,
    error: bool,
}

struct CachedWallpaper {
    pixels: Arc<RgbaImage>,
    rendered: Option<(u8, Arc<RenderImage>)>,
}

pub(crate) struct AppearanceSettings {
    /// The current page floats panels on a scene.
    pub(crate) staged: bool,
    saved: Preferences,
    #[cfg(not(target_os = "android"))]
    after_launch: Entity<SelectFieldState<LaunchAction>>,
    source: Entity<SelectFieldState<Background>>,
    opacity: RangeControl,
    blur: RangeControl,
    scale: RangeControl,
    save_pending: bool,
    save_task: Option<Task<()>>,
    wallpaper_task: Option<(Background, Task<()>)>,
    wallpapers: HashMap<Background, CachedWallpaper>,
    preview: Option<(Background, Arc<RenderImage>)>,
    pick_in_progress: bool,
    color_dialog: Option<ColorDialog>,
    color_trigger: FocusHandle,
    layout_dialog_open: bool,
    layout_focus: FocusHandle,
    layout_trigger: FocusHandle,
}

impl AppearanceSettings {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<AppShell>) -> (Self, Option<String>) {
        let (saved, error) = match Preferences::load() {
            Ok(saved) => (saved, None),
            Err(error) => (
                Preferences::default(),
                Some(tr_format!("读取外观失败 - {error:#}", error = error)),
            ),
        };
        saved.apply_motion(cx);
        #[cfg(not(target_os = "android"))]
        let after_launch = {
            let choices = [
                (LaunchAction::Keep, "保持打开"),
                (LaunchAction::Minimize, "最小化"),
                (LaunchAction::Hide, "隐藏窗口"),
                (LaunchAction::Exit, "退出启动器"),
            ]
            .into_iter()
            .filter(|(action, _)| action.supported(window) == *action)
            .map(|(action, label)| Choice::localized(action, label))
            .collect();
            let field = new_select(choices, saved.after_launch.supported(window), window, cx);
            cx.subscribe(&field, |view, _, event, cx| {
                if let SelectEvent::Confirm(Some(action)) = event {
                    view.appearance.saved.after_launch = *action;
                    view.save_appearance(cx);
                }
            })
            .detach();
            field
        };
        let source = new_select(
            Background::OPTIONS
                .into_iter()
                .map(|(value, label)| Choice::localized(value, label))
                .collect(),
            saved.background,
            window,
            cx,
        );
        cx.subscribe_in(&source, window, |view, _, event, window, cx| {
            if let SelectEvent::Confirm(Some(source)) = event {
                if *source == Background::Custom
                    && !Background::Custom.path().is_some_and(|path| path.is_file())
                {
                    view.choose_wallpaper(window, cx);
                    return;
                }

                view.appearance.saved.background = *source;
                view.refresh_wallpaper(window, cx);
                view.save_appearance(cx);
            }
        })
        .detach();

        let [opacity, blur, scale] =
            [RangeKind::Opacity, RangeKind::Blur, RangeKind::Scale].map(|kind| {
                let control = kind.slider(saved, cx);
                cx.subscribe_in(&control.state, window, move |view, _, event, window, cx| {
                    let saved = &mut view.appearance.saved;
                    match (kind, event) {
                        (RangeKind::Opacity, SliderEvent::Change(value)) => {
                            let was_hidden = saved.opacity == 0;
                            saved.opacity = value.end().round() as u8;

                            if was_hidden && saved.opacity > 0 {
                                view.refresh_wallpaper(window, cx);
                            }
                        }
                        (RangeKind::Blur, SliderEvent::Change(value)) => {
                            let blur = value.end().round() as u8;
                            if saved.blur == blur {
                                return;
                            }

                            saved.blur = blur;
                            view.refresh_wallpaper(window, cx);
                        }
                        (RangeKind::Scale, SliderEvent::Change(_)) => {
                            // Reflow would move the track under an active pointer.
                            cx.notify();
                            return;
                        }
                        (RangeKind::Scale, SliderEvent::Release(value)) => {
                            let scale = value.end().round() as u8;
                            if saved.scale == scale {
                                return;
                            }

                            saved.scale = scale;
                        }
                        (_, SliderEvent::Release(_)) => return,
                    }

                    view.save_appearance(cx);
                })
                .detach();
                control
            });

        (
            Self {
                staged: false,
                saved,
                #[cfg(not(target_os = "android"))]
                after_launch,
                source,
                opacity,
                blur,
                scale,
                save_pending: false,
                save_task: None,
                wallpaper_task: None,
                wallpapers: HashMap::new(),
                preview: None,
                pick_in_progress: false,
                color_dialog: None,
                color_trigger: cx.focus_handle(),
                layout_dialog_open: false,
                layout_focus: cx.focus_handle(),
                layout_trigger: cx.focus_handle(),
            },
            error,
        )
    }

    #[cfg(not(target_os = "android"))]
    pub(in crate::desktop) fn launch_behavior(&self) -> (LaunchAction, bool) {
        (self.saved.after_launch, self.saved.restore_window)
    }

    pub(crate) fn instance_grid(&self) -> bool {
        self.saved.instance_view == InstanceView::Grid
    }

    pub(crate) fn compact_instances(&self) -> bool {
        self.saved.compact
    }

    pub(crate) fn ui_scale(&self) -> f32 {
        f32::from(self.saved.scale) / 100.
    }

    pub(super) fn theme_summary(&self) -> String {
        let mode = match self.saved.mode {
            ThemePreference::Dark => tr!("深色"),
            ThemePreference::Light => tr!("浅色"),
            ThemePreference::System => tr!("跟随系统"),
        };
        let accent = match self.saved.accent {
            None => tr!(PALETTES[0].1),
            Some(seed) => PALETTES
                .iter()
                .find(|(preset, _)| *preset == seed)
                .map(|(_, name)| tr!(*name))
                .unwrap_or_else(|| tr!("自定义")),
        };

        format!("{mode} · {accent}")
    }

    fn backdrop_image(&self) -> Option<&Arc<RenderImage>> {
        if self.saved.opacity == 0 {
            return None;
        }

        let source = self.saved.background;

        self.wallpapers
            .get(&source)
            .and_then(|cached| cached.rendered.as_ref().map(|(_, image)| image))
            .or_else(|| {
                self.preview
                    .as_ref()
                    .filter(|(active, _)| *active == source)
                    .map(|(_, image)| image)
            })
    }

    pub(crate) fn backdrop(&self) -> Option<(Arc<RenderImage>, f32)> {
        Some((
            self.backdrop_image()?.clone(),
            f32::from(self.saved.opacity) / 100.,
        ))
    }

    pub(crate) fn has_backdrop(&self) -> bool {
        !self.staged && self.backdrop_image().is_some()
    }

    // Keep the divider's space so loading a wallpaper never shifts the layout.
    pub(crate) fn workspace_divider(&self, cx: &App) -> Hsla {
        if self.has_backdrop() {
            gpui_kit::transparent_black()
        } else {
            crate::design_system::palette(cx).border
        }
    }

    pub(crate) fn workspace_surface_opacity(&self) -> f32 {
        if self.has_backdrop() {
            crate::design_system::tokens::WALLPAPER_CONTROL_OPACITY
        } else {
            1.0
        }
    }

    pub(crate) fn workspace_surface(&self, cx: &App) -> Hsla {
        crate::design_system::palette(cx)
            .surface
            .opacity(self.workspace_surface_opacity())
    }

    fn rendered_blur(&self, source: Background) -> Option<u8> {
        self.wallpapers
            .get(&source)?
            .rendered
            .as_ref()
            .map(|(blur, _)| *blur)
    }

    pub(crate) fn night(&self, window: &Window) -> bool {
        matches!(self.saved.mode.resolve(window), Appearance::Dark)
    }

    pub(crate) fn apply_theme(&self, window: &Window, cx: &mut App) {
        let appearance = self.saved.mode.resolve(window);
        let colors = if self.staged {
            crate::desktop::home::stage_palette(appearance, self.saved.accent)
        } else if let Some(accent) = self.saved.accent {
            accent_palette(appearance, appearance.default_palette(), accent)
        } else {
            appearance.default_palette()
        };

        appearance.apply_palette(colors, cx);
    }

    pub(crate) fn flush(&mut self) -> Result<()> {
        if self.save_pending {
            self.saved.save()?;
            self.save_pending = false;
        }

        Ok(())
    }
}

impl AppShell {
    pub(crate) fn apply_theme(&self, window: &Window, cx: &mut Context<Self>) {
        self.appearance.apply_theme(window, cx);
    }

    pub(in crate::desktop) fn set_theme(
        &mut self,
        mode: ThemePreference,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.appearance.saved.mode = mode;
        self.apply_theme(window, cx);
        self.save_appearance(cx);
    }

    fn set_background(&mut self, source: Background, window: &mut Window, cx: &mut Context<Self>) {
        if source == Background::Custom
            && !Background::Custom.path().is_some_and(|path| path.is_file())
        {
            self.choose_wallpaper(window, cx);
            return;
        }

        if self.appearance.saved.background == source {
            return;
        }

        self.appearance.saved.background = source;
        self.appearance.source.update(cx, |field, cx| {
            field.set_selected_value(&source, window, cx);
        });
        self.refresh_wallpaper(window, cx);
        self.save_appearance(cx);
    }

    fn set_scale(&mut self, scale: u8, window: &mut Window, cx: &mut Context<Self>) {
        let scale = scale.clamp(80, 150);
        if self.appearance.saved.scale == scale {
            return;
        }

        self.appearance.saved.scale = scale;
        self.appearance.scale.state.update(cx, |slider, cx| {
            slider.set_value(f32::from(scale), window, cx);
        });
        self.save_appearance(cx);
    }

    pub(crate) fn set_instance_grid(&mut self, grid: bool, cx: &mut Context<Self>) {
        if self.appearance.instance_grid() != grid {
            self.appearance.saved.instance_view = if grid {
                InstanceView::Grid
            } else {
                InstanceView::List
            };
            self.save_appearance(cx);
        }
    }

    fn save_appearance(&mut self, cx: &mut Context<Self>) {
        self.appearance.save_pending = true;
        self.appearance.save_task = Some(cx.spawn(async |view, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(250))
                .await;
            let _ = view.update(cx, |view, cx| {
                if let Err(error) = view.appearance.flush() {
                    view.notify_error(tr_format!("保存外观失败 - {error:#}", error = error), cx);
                }
            });
        }));
        cx.notify();
    }

    pub(crate) fn refresh_wallpaper(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = &mut self.appearance;
        let source = state.saved.background;

        if state
            .wallpaper_task
            .as_ref()
            .is_some_and(|(active, _)| *active == source)
        {
            // The active render picks up the latest slider value on completion.
            return;
        }

        state.wallpaper_task = None;

        if let Some((_, image)) = state.preview.take() {
            cx.drop_image(image, Some(window));
        }

        if source == Background::Solid || state.saved.opacity == 0 {
            return;
        }

        let blur = state.saved.blur;
        if state.rendered_blur(source) == Some(blur) {
            return;
        }

        let cached = state
            .wallpapers
            .get(&source)
            .map(|wallpaper| wallpaper.pixels.clone());

        if cached.is_none() {
            let preview = match source {
                Background::Builtin => wallpaper::first_frame(None, blur),
                Background::Custom => source
                    .path()
                    .and_then(|path| wallpaper::first_frame(Some(&path), blur)),
                Background::Solid => None,
            };
            state.preview = preview.map(|image| (source, image));
        }

        let needs_preview = state.preview.is_none();
        let task = cx.spawn_in(window, async move |view, cx| {
            let outcome = cx
                .background_executor()
                .spawn(async move {
                    let (pixels, pending_cache) = match (cached, source) {
                        (Some(image), _) => (image, None),
                        (_, Background::Builtin) => (Arc::new(wallpaper::builtin()?), None),
                        (_, Background::Custom) => {
                            let path = source.path().context(tr!("保存目录无效"))?;
                            let (image, cache) = wallpaper::open_managed(&path, needs_preview)?;
                            (Arc::new(image), cache)
                        }
                        (_, Background::Solid) => unreachable!(),
                    };
                    let image = wallpaper::render(&pixels, blur);
                    Ok::<_, anyhow::Error>((pixels, image, pending_cache))
                })
                .await;
            let _ = view.update_in(cx, |view, window, cx| {
                let state = &mut view.appearance;
                state.wallpaper_task = None;
                let requested = state.saved.blur;
                if state.rendered_blur(source) == Some(requested) {
                    return;
                }

                match outcome {
                    Ok((pixels, image, pending_cache)) => {
                        if let Some((_, preview)) = state.preview.take() {
                            cx.drop_image(preview, Some(window));
                        }

                        if let Some(cache) = pending_cache {
                            let original = pixels.clone();
                            cx.background_executor()
                                .spawn(async move {
                                    let _ = cache.write(&original);
                                })
                                .detach();
                        }

                        let previous = state.wallpapers.insert(
                            source,
                            CachedWallpaper {
                                pixels,
                                rendered: Some((blur, image)),
                            },
                        );

                        if let Some((_, image)) = previous.and_then(|wallpaper| wallpaper.rendered)
                        {
                            cx.drop_image(image, Some(window));
                        }

                        cx.notify();

                        if requested != blur {
                            view.refresh_wallpaper(window, cx);
                        }
                    }
                    Err(error) => {
                        if let Some((_, image)) = state.preview.take() {
                            cx.drop_image(image, Some(window));
                        }

                        view.appearance.saved.background = Background::Solid;
                        view.appearance.source.update(cx, |state, cx| {
                            state.set_selected_value(&Background::Solid, window, cx)
                        });
                        view.save_appearance(cx);
                        view.notify_error(
                            tr_format!("无法读取壁纸 - {error:#}", error = error),
                            cx,
                        );
                    }
                }
            });
        });
        state.wallpaper_task = Some((source, task));
    }

    fn choose_wallpaper(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(path) = Background::Custom.path() else {
            return;
        };

        if self.appearance.pick_in_progress {
            return;
        }

        self.appearance.pick_in_progress = true;
        let selection = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(tr!("选择图片").into()),
        });
        cx.spawn_in(window, async move |view, cx| {
            let outcome = async {
                let Some(source) = selection.await??.and_then(|paths| paths.into_iter().next())
                else {
                    return Ok(None);
                };

                cx.background_executor()
                    .spawn(async move {
                        let pixels = wallpaper::open(&source)?;
                        wallpaper::save(&pixels, &path)?;
                        Ok::<_, anyhow::Error>(Some(Arc::new(pixels)))
                    })
                    .await
            }
            .await;
            let _ = view.update_in(cx, |view, window, cx| {
                let state = &mut view.appearance;
                state.pick_in_progress = false;

                match outcome {
                    Ok(Some(image)) => {
                        state.wallpaper_task = None;
                        state.saved.background = Background::Custom;
                        state.source.update(cx, |state, cx| {
                            state.set_selected_value(&Background::Custom, window, cx)
                        });
                        let previous = state.wallpapers.insert(
                            Background::Custom,
                            CachedWallpaper {
                                pixels: image,
                                rendered: None,
                            },
                        );

                        if let Some((_, image)) = previous.and_then(|wallpaper| wallpaper.rendered)
                        {
                            cx.drop_image(image, Some(window));
                        }

                        view.refresh_wallpaper(window, cx);
                        view.save_appearance(cx);
                    }
                    Ok(None) => {
                        state.source.update(cx, |source, cx| {
                            source.set_selected_value(&state.saved.background, window, cx)
                        });
                    }
                    Err(error) => {
                        state.source.update(cx, |source, cx| {
                            source.set_selected_value(&state.saved.background, window, cx)
                        });
                        view.notify_error(
                            tr_format!("无法读取壁纸 - {error:#}", error = error),
                            cx,
                        );
                    }
                }

                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}
