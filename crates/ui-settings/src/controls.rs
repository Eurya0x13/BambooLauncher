use bamboo_i18n::i18n::Locale;
use std::path::PathBuf;

pub fn current_language() -> &'static str {
    match Locale::current() {
        Locale::Chinese => "zh-CN",
        Locale::English => "en-US",
    }
}

pub fn controls_file_path() -> Option<PathBuf> {
    #[cfg(target_os = "android")]
    {
        bamboo_platform::android::touch_controls_path()
    }
    #[cfg(not(target_os = "android"))]
    {
        Some(
            dirs::config_dir()?
                .join("BambooLauncher")
                .join("touch-controls.json"),
        )
    }
}

pub fn show_controls_tab() -> bool {
    cfg!(target_os = "android") || std::env::var_os("BAMBOO_SHOW_TOUCH_SETTINGS").is_some()
}
