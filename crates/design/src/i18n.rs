pub use bamboo_i18n::i18n::{LanguagePreference, Locale, text, translation};
use gpui_kit::{App, Global};

pub struct LanguageChanged;

impl Global for LanguageChanged {}

pub fn apply(locale: Locale, cx: &mut App) {
    locale.set_current();
    gpui_kit::component::set_locale(match locale {
        Locale::Chinese => "zh-CN",
        Locale::English => "en",
    });
    cx.set_global(LanguageChanged);
    cx.refresh_windows();
}
