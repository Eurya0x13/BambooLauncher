use std::{
    path::{Path, PathBuf},
    sync::OnceLock,
};

use android_activity::AndroidApp;
use anyhow::{Context as _, Result};

type RoomCommand = fn(&str, &str, &str) -> Result<String>;
type StartGame = fn(i64, &str, &str, &str, &crate::minecraft::settings::GameOptions) -> Result<()>;
type ProcessorExecutable = fn() -> Result<PathBuf>;
type PublishPackExport = fn(&Path) -> Result<String>;
type ShareProfile = fn(&str, &str) -> Result<()>;
type OpenLayoutEditor = fn(&Path, &str) -> Result<()>;

struct Host {
    app: AndroidApp,
    start_game: StartGame,
    processor_executable: ProcessorExecutable,
    publish_pack_export: PublishPackExport,
    room_command: RoomCommand,
    open_layout_editor: OpenLayoutEditor,
    share_profile: ShareProfile,
}

static HOST: OnceLock<Host> = OnceLock::new();
pub(crate) static PRIVATE_FILES: OnceLock<PathBuf> = OnceLock::new();
pub(crate) static EXTERNAL_FILES: OnceLock<PathBuf> = OnceLock::new();

pub fn init(
    app: &AndroidApp,
    start_game: StartGame,
    processor_executable: ProcessorExecutable,
    publish_pack_export: PublishPackExport,
    room_command: RoomCommand,
    open_layout_editor: OpenLayoutEditor,
    share_profile: ShareProfile,
) {
    if let Some(path) = app.internal_data_path().filter(|path| path.is_absolute()) {
        PRIVATE_FILES.get_or_init(|| path);
    }

    if let Some(path) = app.external_data_path().filter(|path| path.is_absolute()) {
        EXTERNAL_FILES.get_or_init(|| path);
    }

    HOST.get_or_init(|| Host {
        app: app.clone(),
        start_game,
        processor_executable,
        publish_pack_export,
        room_command,
        open_layout_editor,
        share_profile,
    });
}

fn host() -> Result<&'static Host> {
    HOST.get().context(tr!("Android 游戏宿主不可用。"))
}

pub(crate) fn app() -> Result<&'static AndroidApp> {
    Ok(&host()?.app)
}

pub fn touch_layout_path() -> Option<PathBuf> {
    EXTERNAL_FILES.get().map(|dir| dir.join("touch-layout.lua"))
}

pub fn touch_controls_path() -> Option<PathBuf> {
    EXTERNAL_FILES
        .get()
        .or_else(|| PRIVATE_FILES.get())
        .map(|dir| dir.join("touch-controls.json"))
}

pub fn share_profile(json: &str, name: &str) -> Result<()> {
    (host()?.share_profile)(json, name)
}

pub fn open_layout_editor(path: &Path, language: &str) -> Result<()> {
    (host()?.open_layout_editor)(path, language)
}

pub(crate) fn start_game(
    id: i64,
    path: &str,
    ready: &str,
    directory: &str,
    options: &crate::minecraft::settings::GameOptions,
) -> Result<()> {
    (host()?.start_game)(id, path, ready, directory, options)
}

pub(crate) fn processor_executable() -> Result<PathBuf> {
    (host()?.processor_executable)()
}

pub fn publish_pack_export(path: &Path) -> Result<String> {
    (host()?.publish_pack_export)(path)
}

pub fn game_result(id: i64, code: i32) {
    crate::minecraft::launch::android_game_result(id, code);
}

pub(crate) fn room_command(operation: &str, code: &str, player: &str) -> Result<String> {
    (host()?.room_command)(operation, code, player)
}
