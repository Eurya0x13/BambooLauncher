use std::{
    path::{Path, PathBuf},
    sync::OnceLock,
};

use android_activity::AndroidApp;
use anyhow::{Context as _, Result};

type RoomCommand = fn(&str, &str, &str) -> Result<String>;
type StartGame = fn(i64, &str, &str, &str, &bamboo_instance::settings::GameOptions) -> Result<()>;
type ProcessorExecutable = fn() -> Result<PathBuf>;
type PublishPackExport = fn(&Path) -> Result<String>;
type ShareProfile = fn(&str, &str) -> Result<()>;
type OpenLayoutEditor = fn(&Path, &str) -> Result<()>;
pub type LanScanReply = Box<dyn FnOnce(Result<Option<String>>) + Send>;

pub struct HostHooks {
    pub start_game: StartGame,
    pub processor_executable: ProcessorExecutable,
    pub publish_pack_export: PublishPackExport,
    pub room_command: RoomCommand,
    pub open_layout_editor: OpenLayoutEditor,
    pub scan_lan: fn(LanScanReply) -> Result<()>,
    pub share_profile: ShareProfile,
}

struct Host {
    app: AndroidApp,
    hooks: HostHooks,
}

static HOST: OnceLock<Host> = OnceLock::new();
pub(crate) static PRIVATE_FILES: OnceLock<PathBuf> = OnceLock::new();
pub(crate) static EXTERNAL_FILES: OnceLock<PathBuf> = OnceLock::new();

/// Host-driven overlays have an Activity but no android-activity AndroidApp.
pub fn init_host_files(private: PathBuf) {
    if private.is_absolute() {
        PRIVATE_FILES.get_or_init(|| private);
    }
}

pub fn init(app: &AndroidApp, hooks: HostHooks) {
    if let Some(path) = app.internal_data_path().filter(|path| path.is_absolute()) {
        PRIVATE_FILES.get_or_init(|| path);
    }

    if let Some(path) = app.external_data_path().filter(|path| path.is_absolute()) {
        EXTERNAL_FILES.get_or_init(|| path);
    }

    HOST.get_or_init(|| Host {
        app: app.clone(),
        hooks,
    });
}

fn host() -> Result<&'static Host> {
    HOST.get().context(tr!("Android 游戏宿主不可用。"))
}

pub fn app() -> Result<&'static AndroidApp> {
    Ok(&host()?.app)
}

pub fn touch_controls_path() -> Option<PathBuf> {
    EXTERNAL_FILES
        .get()
        .or_else(|| PRIVATE_FILES.get())
        .map(|dir| dir.join("touch-controls.json"))
}

pub fn share_profile(json: &str, name: &str) -> Result<()> {
    (host()?.hooks.share_profile)(json, name)
}

pub fn open_layout_editor(path: &Path, language: &str) -> Result<()> {
    (host()?.hooks.open_layout_editor)(path, language)
}

pub fn scan_lan(reply: LanScanReply) -> Result<()> {
    (host()?.hooks.scan_lan)(reply)
}

pub fn start_game(
    id: i64,
    path: &str,
    ready: &str,
    directory: &str,
    options: &bamboo_instance::settings::GameOptions,
) -> Result<()> {
    (host()?.hooks.start_game)(id, path, ready, directory, options)
}

pub fn processor_executable() -> Result<PathBuf> {
    (host()?.hooks.processor_executable)()
}

pub fn publish_pack_export(path: &Path) -> Result<String> {
    (host()?.hooks.publish_pack_export)(path)
}

pub fn room_command(operation: &str, code: &str, player: &str) -> Result<String> {
    (host()?.hooks.room_command)(operation, code, player)
}
