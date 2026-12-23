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
#[cfg_attr(target_os = "android", path = "java_runtime/android.rs")]
mod java_runtime;
mod launch;
use bamboo_ui_model::model;
mod multiplayer;
mod overlay;
mod pack_update;
use bamboo_design::page_scaffold;
mod resources;
mod settings;
mod staging;
use bamboo_ui_store::store;
#[cfg(any(windows, target_os = "linux"))]
mod tray;
mod widgets;

pub(crate) use app_shell::AppShell;
pub(crate) use assets::LauncherAssets;
