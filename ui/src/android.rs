use std::rc::Rc;

use gpui_kit::component::{WindowExt as _, input::AnyInputState};
use gpui_kit::{
    App, AppContext as _, Application, FocusId, Global, SharedString, WindowOptions, init,
    open_window,
};

use crate::{
    design_system::{Appearance, register_fonts},
    desktop::{AppShell, LauncherAssets},
};

pub use crate::android_insets::update_cutout;

pub struct StartupAppearance {
    pub colors: [i32; 13],
    pub page_padding_dp: f32,
    pub track_height_dp: f32,
    pub reduce_motion: bool,
}

use std::sync::atomic::{AtomicI32, Ordering};

// Notification callbacks run on Android's main thread. Only the GPUI thread
// may change the persisted queue, using the same operations as the task page.
static DOWNLOAD_ACTION: AtomicI32 = AtomicI32::new(0);

pub fn download_action(action: i32) {
    DOWNLOAD_ACTION.store(action, Ordering::Release);
}

pub(crate) fn take_download_action() -> Option<bool> {
    match DOWNLOAD_ACTION.swap(0, Ordering::AcqRel) {
        1 => Some(true),
        2 => Some(false),
        _ => None,
    }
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

static BACK: std::sync::LazyLock<(async_channel::Sender<()>, async_channel::Receiver<()>)> =
    std::sync::LazyLock::new(|| async_channel::bounded(4));

pub fn back() {
    let _ = BACK.0.try_send(());
}

pub(crate) fn pending_back() -> async_channel::Receiver<()> {
    BACK.1.clone()
}

pub struct Navigation {
    pub publish_back: fn(bool),
    pub long_press: fn(),
}

struct BackHandler {
    enabled: Option<bool>,
    navigation: Navigation,
}
impl Global for BackHandler {}

pub(crate) fn set_can_handle_back(cx: &mut App, enabled: bool) {
    let state = cx.global_mut::<BackHandler>();
    if state.enabled != Some(enabled) {
        state.enabled = Some(enabled);
        (state.navigation.publish_back)(enabled);
    }
}

pub(crate) fn long_press_feedback(cx: &App) {
    (cx.global::<BackHandler>().navigation.long_press)();
}

struct NativeAppearance(fn([i32; 4], StartupAppearance));

impl Global for NativeAppearance {}

type NativeEditorHintProvider = Rc<dyn Fn(FocusId) -> Option<SharedString>>;

pub fn run(
    application: Application,
    system_reduce_motion: bool,
    publish_downloads: fn(i32, i32),
    installer: Installer,
    pin: fn(&str, &str) -> Result<(), String>,
    resolve: fn(i64) -> String,
    native_appearance: fn([i32; 4], StartupAppearance),
    navigation: Navigation,
    set_native_editor_hint_provider: fn(NativeEditorHintProvider),
) {
    application.with_assets(LauncherAssets).run(move |cx| {
        cx.set_global(installer);
        cx.set_global(Shortcuts { pin, resolve });
        cx.set_global(DownloadStatus {
            counts: (-1, -1),
            publish: publish_downloads,
        });
        cx.set_global(BackHandler {
            enabled: None,
            navigation,
        });
        cx.set_global(NativeAppearance(native_appearance));
        init(cx);
        cx.set_reduce_motion(system_reduce_motion);
        register_fonts(cx);
        Appearance::Dark.apply(cx);
        open_window(WindowOptions::default(), cx, |window, cx| {
            let window_context = window.to_async(cx);
            set_native_editor_hint_provider(Rc::new(move |focus| {
                window_context
                    .clone()
                    .update(|window, cx| {
                        if !focus.is_focused(window) {
                            return None;
                        }

                        let presentation = match window.focused_input(cx)? {
                            AnyInputState::Input(state) => state.read(cx).presentation(),
                            AnyInputState::Textarea(state) => state.read(cx).presentation(),
                            AnyInputState::Editor(state) => state.read(cx).presentation(),
                            AnyInputState::Otp(_) => return None,
                        };

                        // The GPUI host carries only an edit hint across JNI.
                        // Reserve a non-printing prefix for masked native inputs.
                        if presentation.is_masked() {
                            Some(format!("\u{1}{}", presentation.placeholder()).into())
                        } else {
                            Some(presentation.placeholder().clone())
                        }
                    })
                    .ok()
                    .flatten()
            }));
            cx.new(|cx| AppShell::new(window, cx))
        })
        .expect("open Android launcher window");
        log::info!("Launcher window opened");
    });
}

pub(crate) fn set_native_appearance(cx: &App, editor: [i32; 4], startup: StartupAppearance) {
    (cx.global::<NativeAppearance>().0)(editor, startup);
}
