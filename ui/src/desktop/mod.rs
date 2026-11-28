mod accounts;
mod app_shell;
mod assets;
mod catalog;
mod create;
mod downloads;
mod home;
mod instance_icons;
mod instances;
#[cfg_attr(target_os = "android", path = "java_runtime/android.rs")]
mod java_runtime;
mod launch;
mod model;
mod overlay;
mod pack_update;
mod page_scaffold;
mod preview;
mod resources;
mod settings;
mod store;
mod widgets;

pub(crate) use app_shell::AppShell;
pub(crate) use assets::LauncherAssets;
