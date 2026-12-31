mod accounts;
mod app_shell;
mod archive;
use bamboo_ui_assets as assets;
use bamboo_ui_model::catalog;
mod create;
mod downloads;
mod home;
mod instance_icons;
mod instances;
#[cfg(any(windows, target_os = "linux"))]
mod integration;
mod java_runtime;
mod launch;
use bamboo_ui_model::model;
mod multiplayer;
mod overlay;
mod pack_update;
use bamboo_design::page_scaffold;
mod resources;
mod settings;
use bamboo_ui_store::store;
use bamboo_ui_widgets::staging;
#[cfg(any(windows, target_os = "linux"))]
mod tray;
mod widgets;
#[cfg(target_os = "linux")]
pub(crate) mod x11;

pub(crate) use app_shell::AppShell;
pub(crate) use assets::LauncherAssets;

#[cfg(target_os = "android")]
pub(crate) use settings::appearance::editor_appearance;
