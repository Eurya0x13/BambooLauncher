#[macro_use]
extern crate bamboo_i18n;

use std::path::PathBuf;

#[cfg(not(target_os = "android"))]
use anyhow::ensure;
use anyhow::{Context as _, Result};

#[cfg(target_os = "android")]
pub mod android;

#[cfg(target_os = "android")]
pub fn data_dir() -> Result<PathBuf> {
    crate::android::EXTERNAL_FILES
        .get()
        .cloned()
        .context(tr!("Android 应用专属存储不可用，请检查设备存储后重试"))
}

#[cfg(target_os = "android")]
pub fn private_data_dir() -> Result<PathBuf> {
    crate::android::PRIVATE_FILES
        .get()
        .cloned()
        .context(tr!("找不到 Android 内部应用数据目录"))
}

#[cfg(not(target_os = "android"))]
pub use data_dir as private_data_dir;

#[cfg(not(target_os = "android"))]
pub fn data_dir() -> Result<PathBuf> {
    let preview = std::env::var_os("BAMBOO_CURSEFORGE_PREVIEW").is_some();
    if preview {
        if let Some(path) = std::env::var_os("BAMBOO_CURSEFORGE_PREVIEW_DATA") {
            let path = PathBuf::from(path);
            ensure!(
                path.is_absolute(),
                tr!("CurseForge 预览数据目录需使用绝对路径")
            );
            return Ok(path);
        }
    }

    let directory = if preview {
        "BambooLauncherPreview"
    } else {
        "BambooLauncher"
    };

    dirs::data_local_dir()
        .map(|path| path.join(directory))
        .context(tr!("找不到启动器数据目录"))
}
