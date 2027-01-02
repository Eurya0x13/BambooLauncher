use std::rc::Rc;

use gpui_kit::component::{WindowExt as _, input::AnyInputState};
use gpui_kit::{
    App, AppContext as _, Application, FocusId, Global, Window, WindowOptions, open_window, px,
};

use crate::{
    design_system::init_android_theme,
    desktop::{AppShell, LauncherAssets},
};

mod editor;
pub mod game;

pub use crate::android_insets::update_cutout;
pub use editor::{
    EditorHost, editor_back, editor_export, editor_finish, editor_import, editor_imported,
    editor_share, layout_saved, run_editor,
};

pub(crate) use crate::android_insets::KeyboardReveal;
pub use bamboo_design::android::{Haptic, Navigation, StartupAppearance, set_can_handle_back};
pub use bamboo_ui_home::stage::island::{bind_island_motion, island_pose};

use std::sync::atomic::{AtomicI32, Ordering};

// Matches `DownloadService.ACTION_PAUSE` / `ACTION_RESUME` in Java.
const DOWNLOAD_ACTION_PAUSE: i32 = 1;
const DOWNLOAD_ACTION_RESUME: i32 = 2;

// Notification callbacks run on Android's main thread. Only the GPUI thread
// may change the persisted queue, using the same operations as the task page.
static DOWNLOAD_ACTION: AtomicI32 = AtomicI32::new(0);

pub fn download_action(action: i32) {
    DOWNLOAD_ACTION.store(action, Ordering::Release);
}

pub(crate) fn take_download_action() -> Option<bool> {
    match DOWNLOAD_ACTION.swap(0, Ordering::AcqRel) {
        DOWNLOAD_ACTION_PAUSE => Some(true),
        DOWNLOAD_ACTION_RESUME => Some(false),
        _ => None,
    }
}

// Coalesce pressure callbacks until the GPUI thread can release its assets.
static MEMORY: std::sync::LazyLock<(async_channel::Sender<()>, async_channel::Receiver<()>)> =
    std::sync::LazyLock::new(|| async_channel::bounded(1));

pub fn trim_memory() {
    let _ = MEMORY.0.try_send(());
}

pub(crate) fn memory_requests() -> async_channel::Receiver<()> {
    MEMORY.1.clone()
}

struct DownloadStatus {
    counts: (i32, i32),
    publish: fn(i32, i32),
}
impl Global for DownloadStatus {}

pub(crate) fn downloads(cx: &mut App, active: i32, paused: i32) {
    let status = cx.global_mut::<DownloadStatus>();
    if status.counts != (active, paused) {
        status.counts = (active, paused);
        (status.publish)(active, paused);
    }
}

pub type InstallUpdate = fn(&bamboo_core::update::AndroidPackage) -> Result<(), String>;
pub struct Installer(pub Option<InstallUpdate>);
impl Global for Installer {}

struct Shortcuts {
    pin: fn(&str, &str) -> Result<(), String>,
    resolve: fn(i64) -> String,
}
impl Global for Shortcuts {}
static PINS: std::sync::LazyLock<(async_channel::Sender<i64>, async_channel::Receiver<i64>)> =
    std::sync::LazyLock::new(|| async_channel::bounded(1));

pub fn shortcut(token: i64) {
    let _ = PINS.0.try_send(token);
}

pub(crate) fn pin(key: &str, title: &str, cx: &App) -> Result<(), String> {
    (cx.global::<Shortcuts>().pin)(key, title)
}

pub(crate) fn pending_shortcuts(cx: &App) -> (async_channel::Receiver<i64>, fn(i64) -> String) {
    (PINS.1.clone(), cx.global::<Shortcuts>().resolve)
}

pub(crate) enum BackInput {
    Invoke,
    Gesture {
        event: gpui_kit::BackGestureEvent,
        from_right: bool,
    },
}

// Progress arrives at most once per display frame. A bounded try_send could
// lose a cancellation or commit while the render thread is busy.
static BACK: std::sync::LazyLock<(
    async_channel::Sender<BackInput>,
    async_channel::Receiver<BackInput>,
)> = std::sync::LazyLock::new(async_channel::unbounded);

pub fn back() {
    let _ = BACK.0.try_send(BackInput::Invoke);
}

pub fn back_gesture(phase: i32, x: f32, y: f32, progress: f32, from_right: bool) {
    use gpui_kit::{BackGestureEvent, BackGesturePhase, point};

    let phase = match phase {
        0 => BackGesturePhase::Started,
        1 => BackGesturePhase::Progressed,
        2 => BackGesturePhase::Committed,
        3 => BackGesturePhase::Cancelled,
        _ => return,
    };
    let event = BackGestureEvent {
        phase,
        start_position: point(px(x), px(y)),
        progress: if progress.is_finite() {
            progress.clamp(0., 1.)
        } else {
            0.
        },
    };
    let _ = BACK.0.try_send(BackInput::Gesture { event, from_right });
}

pub(crate) fn pending_back() -> async_channel::Receiver<BackInput> {
    BACK.1.clone()
}

type MaskedInputProvider = Rc<dyn Fn(FocusId) -> bool>;

struct TrimAtlas(fn());
impl Global for TrimAtlas {}

pub(crate) fn trim_atlas(cx: &App) {
    if let Some(trim) = cx.try_global::<TrimAtlas>() {
        (trim.0)();
    }
}

pub struct Host {
    pub system_reduce_motion: bool,
    pub publish_downloads: fn(i32, i32),
    pub installer: Installer,
    pub pin_shortcut: fn(&str, &str) -> Result<(), String>,
    pub resolve_shortcut: fn(i64) -> String,
    pub native_appearance: fn(StartupAppearance),
    pub navigation: Navigation,
    pub set_masked_input_provider: fn(MaskedInputProvider),
    pub trim_atlas: fn(),
}

pub fn run(platform: Rc<dyn gpui_kit::Platform>, host: Host) {
    let fonts = platform.text_system();
    let application = Application::with_platform(platform);
    application.with_assets(LauncherAssets).run(move |cx| {
        bamboo_gpui_effects::install(cx, fonts);
        let Host {
            system_reduce_motion,
            publish_downloads,
            installer,
            pin_shortcut,
            resolve_shortcut,
            native_appearance,
            navigation,
            set_masked_input_provider,
            trim_atlas,
        } = host;
        cx.set_global(TrimAtlas(trim_atlas));
        cx.set_global(installer);
        cx.set_global(Shortcuts {
            pin: pin_shortcut,
            resolve: resolve_shortcut,
        });
        cx.set_global(DownloadStatus {
            counts: (-1, -1),
            publish: publish_downloads,
        });
        bamboo_design::android::register(cx, navigation, native_appearance);
        init_android_theme(cx);
        cx.set_reduce_motion(system_reduce_motion);
        let opening = open_window(WindowOptions::default(), cx, move |window, cx| {
            install_input(window, cx, set_masked_input_provider);
            let shell = cx.new(|cx| AppShell::new(window, cx));
            editor::observe_saves(&shell, window, cx);
            AppShell::mount(shell, cx)
        });
        cx.spawn(async move |_| {
            opening.await.expect("open Android launcher window");
            log::info!("Launcher window opened");
        })
        .detach();
    });
}

fn install_input(
    window: &Window,
    cx: &mut App,
    set_masked_input_provider: fn(MaskedInputProvider),
) {
    let window_context = window.to_async(cx);
    set_masked_input_provider(Rc::new(move |focus| {
        window_context
            .clone()
            .update(|window, cx| {
                if !focus.is_focused(window) {
                    return false;
                }
                match window.focused_input(cx) {
                    Some(AnyInputState::Input(s)) => s.read(cx).presentation().is_masked(),
                    Some(AnyInputState::Textarea(s)) => s.read(cx).presentation().is_masked(),
                    Some(AnyInputState::Editor(s)) => s.read(cx).presentation().is_masked(),
                    Some(AnyInputState::Otp(_)) => true,
                    None => false,
                }
            })
            .unwrap_or(true)
    }));
}
