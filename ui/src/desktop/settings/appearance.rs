use std::{fs, path::PathBuf, sync::Arc, time::Duration};

use anyhow::{Context as _, Result};
use gpui_kit::base::slider::{SliderEvent, SliderState};
use gpui_kit::component::input::InputState;
#[cfg(not(target_os = "android"))]
use gpui_kit::component::select::SelectEvent;
use gpui_kit::{
    App, AppContext as _, Context, Entity, FocusHandle, Hsla, PathPromptOptions, RenderImage, Task,
    Window,
};
use image::RgbaImage;
use serde::{Deserialize, Serialize};

use super::{ThemePreference, preference_path, wallpaper};
use crate::design_system::{Appearance, Choice};
#[cfg(not(target_os = "android"))]
use crate::design_system::{SelectFieldState, new_select};
use crate::desktop::{app_shell::AppShell, store};

#[cfg(target_os = "android")]
use bamboo_design::android::HapticProfile;

#[cfg(target_os = "android")]
#[derive(Serialize, Deserialize)]
#[serde(remote = "HapticProfile", rename_all = "snake_case")]
enum ProfilePreference {
    IosLike,
    Rich,
    Off,
}

mod page;
mod stage;

#[cfg(not(target_os = "android"))]
use crate::desktop::launch::behavior::Action as LaunchAction;

// Presets are source colors. The rendered primary also depends on light or dark mode.
const PALETTES: [(u32, &str); 7] = [
    (crate::design_system::tokens::DEFAULT_THEME_SEED, "默认"),
    (0x3f8230, "竹色"),
    (0x1e6ef4, "蓝色"),
    (0xb02fc2, "紫色"),
    (0xe7124d, "粉色"),
    (0xc55300, "橙色"),
    (0x6b6862, "石墨"),
];

#[derive(Clone, Copy, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Background {
    #[default]
    #[serde(alias = "builtin")]
    Solid,
    Custom,
}

impl Background {
    const OPTIONS: [(Self, &'static str); 2] =
        [(Self::Solid, "纯色"), (Self::Custom, "自定义图片")];

    fn custom_path() -> Option<PathBuf> {
        preference_path().map(|path| path.with_file_name("wallpaper.png"))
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
    // Preserve the previous layout choice when saving unrelated preferences.
    instance_view: InstanceView,
    compact: bool,
    /// Whether the sidebar shows labels. `None` follows the window width.
    sidebar: Option<bool>,
    reduce_motion: Option<bool>,
    #[cfg(target_os = "android")]
    #[serde(with = "ProfilePreference")]
    haptics: HapticProfile,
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
            sidebar: None,
            reduce_motion: None,
            #[cfg(target_os = "android")]
            haptics: HapticProfile::default(),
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

/// Apply the same persisted palette and motion choices in the standalone editor,
/// without creating the launcher's settings page, wallpaper jobs or save timers.
#[cfg(target_os = "android")]
pub(crate) fn editor_appearance(window: &Window, cx: &mut App) -> f32 {
    let saved = Preferences::load().unwrap_or_default();
    saved.apply_motion(cx);
    let appearance = saved.mode.resolve(window);
    appearance.apply_palette(theme_palette(appearance, saved.accent), cx);
    effective_scale(saved.scale, 1.)
}

fn effective_scale(preference: u8, density: f32) -> f32 {
    f32::from(preference) / 100. * density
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
    /// Current safe viewport after UI scaling, independent of saved instance density.
    pub(crate) compact: bool,
    /// Follows the window and never reaches the saved preferences.
    density: f32,
    saved: Preferences,
    #[cfg(not(target_os = "android"))]
    after_launch: Entity<SelectFieldState<LaunchAction>>,
    #[cfg(not(target_os = "android"))]
    launch_choices: std::rc::Rc<[Choice<LaunchAction>]>,
    opacity: RangeControl,
    blur: RangeControl,
    scale: RangeControl,
    save_pending: bool,
    save_task: Option<Task<()>>,
    wallpaper_task: Option<Task<()>>,
    wallpaper: Option<CachedWallpaper>,
    preview: Option<Arc<RenderImage>>,
    pick_in_progress: bool,
    color_dialog: Option<ColorDialog>,
    color_trigger: FocusHandle,
    #[cfg(target_os = "android")]
    swatch_ticks: [bamboo_design::android::Ticks; PALETTES.len()],
    #[cfg(target_os = "android")]
    custom_ticks: bamboo_design::android::Ticks,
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
        #[cfg(target_os = "android")]
        bamboo_design::android::set_profile(cx, saved.haptics);
        #[cfg(not(target_os = "android"))]
        let (after_launch, launch_choices) = {
            let choices: Vec<_> = [
                (LaunchAction::Keep, "保持打开"),
                (LaunchAction::Minimize, "最小化"),
                (LaunchAction::Hide, "隐藏窗口"),
                (LaunchAction::Exit, "退出启动器"),
            ]
            .into_iter()
            .filter(|(action, _)| action.supported(window) == *action)
            .map(|(action, label)| Choice::localized(action, label))
            .collect();
            let field = new_select(
                choices.clone(),
                saved.after_launch.supported(window),
                window,
                cx,
            );
            cx.subscribe(&field, |view, _, event, cx| {
                if let SelectEvent::Confirm(Some(action)) = event {
                    view.appearance.saved.after_launch = *action;
                    view.save_appearance(cx);
                }
            })
            .detach();
            (field, choices.into())
        };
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
                compact: false,
                density: 1.,
                saved,
                #[cfg(not(target_os = "android"))]
                after_launch,
                #[cfg(not(target_os = "android"))]
                launch_choices,
                opacity,
                blur,
                scale,
                save_pending: false,
                save_task: None,
                wallpaper_task: None,
                wallpaper: None,
                preview: None,
                pick_in_progress: false,
                color_dialog: None,
                color_trigger: cx.focus_handle(),
                #[cfg(target_os = "android")]
                swatch_ticks: Default::default(),
                #[cfg(target_os = "android")]
                custom_ticks: Default::default(),
            },
            error,
        )
    }

    #[cfg(not(target_os = "android"))]
    pub(in crate::desktop) fn launch_behavior(&self) -> (LaunchAction, bool) {
        (self.saved.after_launch, self.saved.restore_window)
    }

    pub(crate) fn compact_instances(&self) -> bool {
        self.saved.compact
    }

    /// Call before anything measures the frame. Takes the unscaled safe window.
    pub(crate) fn fit_density(&mut self, width: f32, height: f32) {
        self.density = crate::design_system::tokens::landscape_density(width, height);
    }

    /// The page chooses its layout from the space that the sidebar leaves.
    pub(crate) fn fit_page(&mut self, width: f32, height: f32) {
        use crate::design_system::tokens::compact_layout;

        let scale = self.ui_scale();
        self.compact = compact_layout(width / scale, height / scale);
    }

    pub(crate) fn sidebar(&self) -> Option<bool> {
        self.saved.sidebar
    }

    /// The scale that both rendering and layout use. Settings show the saved one.
    pub(crate) fn ui_scale(&self) -> f32 {
        effective_scale(self.saved.scale, self.density)
    }

    pub(crate) fn preferred_scale(&self) -> f32 {
        effective_scale(self.saved.scale, 1.)
    }

    fn backdrop_image(&self) -> Option<&Arc<RenderImage>> {
        if self.saved.background != Background::Custom || self.saved.opacity == 0 {
            return None;
        }

        self.wallpaper
            .as_ref()
            .and_then(|cached| cached.rendered.as_ref().map(|(_, image)| image))
            .or(self.preview.as_ref())
    }

    pub(crate) fn backdrop(&self) -> Option<(Arc<RenderImage>, f32)> {
        Some((
            self.backdrop_image()?.clone(),
            f32::from(self.saved.opacity) / 100.,
        ))
    }

    // Stage selection runs before staged has been updated for this frame.
    pub(crate) fn wallpaper_ready(&self) -> bool {
        self.backdrop_image().is_some()
    }

    pub(crate) fn has_backdrop(&self) -> bool {
        !self.staged && self.wallpaper_ready()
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

    fn rendered_blur(&self) -> Option<u8> {
        self.wallpaper
            .as_ref()?
            .rendered
            .as_ref()
            .map(|(blur, _)| *blur)
    }

    pub(crate) fn night(&self, window: &Window) -> bool {
        matches!(self.saved.mode.resolve(window), Appearance::Dark)
    }

    pub(crate) fn apply_theme(&self, window: &Window, cx: &mut App) {
        let appearance = self.saved.mode.resolve(window);
        let colors = theme_palette(appearance, self.saved.accent);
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

fn theme_palette(
    appearance: Appearance,
    accent: Option<u32>,
) -> crate::design_system::tokens::Palette {
    let colors = appearance.palette_for(accent);

    #[cfg(feature = "dev-shell")]
    let colors = crate::design_system::dev::palette(appearance, colors);
    colors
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

    pub(in crate::desktop) fn set_sidebar(&mut self, open: bool, cx: &mut Context<Self>) {
        self.appearance.saved.sidebar = Some(open);
        self.save_appearance(cx);
    }

    fn set_background(&mut self, source: Background, window: &mut Window, cx: &mut Context<Self>) {
        if source == Background::Custom
            && !Background::custom_path().is_some_and(|path| path.is_file())
        {
            self.choose_wallpaper(window, cx);
            return;
        }

        if self.appearance.saved.background == source {
            return;
        }

        self.appearance.saved.background = source;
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
        if state.saved.background == Background::Solid || state.saved.opacity == 0 {
            state.wallpaper_task = None;
            if let Some(preview) = state.preview.take() {
                cx.drop_image(preview, Some(window));
            }
            return;
        }

        let blur = state.saved.blur;
        // The active render picks up the latest slider value on completion.
        if state.wallpaper_task.is_some() || state.rendered_blur() == Some(blur) {
            return;
        }

        let cached = state
            .wallpaper
            .as_ref()
            .map(|wallpaper| wallpaper.pixels.clone());
        if cached.is_none() {
            state.preview =
                Background::custom_path().and_then(|path| wallpaper::first_frame(&path, blur));
        }

        let needs_preview = state.preview.is_none();
        let task = cx.spawn_in(window, async move |view, cx| {
            let outcome = cx
                .background_executor()
                .spawn(async move {
                    let (pixels, pending_cache) = match cached {
                        Some(image) => (image, None),
                        None => {
                            let path = Background::custom_path().context(tr!("保存目录无效"))?;
                            let (image, cache) = wallpaper::open_managed(&path, needs_preview)?;
                            (Arc::new(image), cache)
                        }
                    };
                    let image = wallpaper::render(&pixels, blur);
                    Ok::<_, anyhow::Error>((pixels, image, pending_cache))
                })
                .await;
            let _ = view.update_in(cx, |view, window, cx| {
                let state = &mut view.appearance;
                state.wallpaper_task = None;
                let requested = state.saved.blur;
                if state.rendered_blur() == Some(requested) {
                    return;
                }

                match outcome {
                    Ok((pixels, image, pending_cache)) => {
                        if let Some(preview) = state.preview.take() {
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

                        let previous = state.wallpaper.replace(CachedWallpaper {
                            pixels,
                            rendered: Some((blur, image)),
                        });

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
                        if let Some(image) = state.preview.take() {
                            cx.drop_image(image, Some(window));
                        }

                        view.appearance.saved.background = Background::Solid;
                        view.save_appearance(cx);
                        view.notify_error(
                            tr_format!("无法读取壁纸 - {error:#}", error = error),
                            cx,
                        );
                    }
                }
            });
        });
        state.wallpaper_task = Some(task);
    }

    fn choose_wallpaper(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(path) = Background::custom_path() else {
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
                        let previous = state.wallpaper.replace(CachedWallpaper {
                            pixels: image,
                            rendered: None,
                        });

                        if let Some((_, image)) = previous.and_then(|wallpaper| wallpaper.rendered)
                        {
                            cx.drop_image(image, Some(window));
                        }

                        view.refresh_wallpaper(window, cx);
                        view.save_appearance(cx);
                    }
                    Ok(None) => {}
                    Err(error) => {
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

#[cfg(test)]
mod background_tests {
    use super::Preferences;

    #[test]
    fn retired_wallpaper_preserves_other_preferences() {
        let json = r#"{"background":"builtin","mode":"light","scale":120,"blur":6}"#;
        let prefs: Preferences = serde_json::from_str(json).unwrap();
        let saved = serde_json::to_value(prefs).unwrap();
        assert_eq!(saved["background"], "solid");
        assert_eq!(saved["mode"], "light");
        assert_eq!(saved["scale"], 120);
        assert_eq!(saved["blur"], 6);
    }

    #[test]
    fn custom_wallpaper_round_trips() {
        let prefs: Preferences = serde_json::from_str(r#"{"background":"custom"}"#).unwrap();
        assert_eq!(serde_json::to_value(prefs).unwrap()["background"], "custom");
    }
}

#[cfg(test)]
mod density_tests {
    use super::effective_scale;
    use crate::design_system::tokens::{SHORT_LANDSCAPE_DENSITY, landscape_density};

    #[test]
    fn phone_density_multiplies_the_saved_scale() {
        let phone = landscape_density(773., 360.);
        for preference in [80, 100, 125, 150] {
            let saved = f32::from(preference) / 100.;
            assert_eq!(effective_scale(preference, 1.), saved);
            assert_eq!(
                effective_scale(preference, phone),
                saved * SHORT_LANDSCAPE_DENSITY
            );
        }
        assert_eq!(effective_scale(100, landscape_density(1280., 800.)), 1.);
    }
}
