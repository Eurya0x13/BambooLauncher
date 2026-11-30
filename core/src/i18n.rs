use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};

#[macro_export]
macro_rules! tr {
    ($message:expr) => {
        $crate::i18n::text($message)
    };
}

include!(concat!(env!("OUT_DIR"), "/launcher_i18n.rs"));

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
pub enum LanguagePreference {
    #[serde(rename = "zh-CN")]
    Chinese,
    #[serde(rename = "en-US")]
    English,
    #[default]
    #[serde(rename = "auto", other)]
    Auto,
}

impl LanguagePreference {
    pub const OPTIONS: [Self; 3] = [Self::Auto, Self::Chinese, Self::English];

    // The two explicit language choices always use their own language.
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "自动（跟随系统）",
            Self::Chinese => "简体中文",
            Self::English => "English (US)",
        }
    }

    pub fn resolve(self) -> Locale {
        match self {
            Self::Auto => Locale::detect(sys_locale::get_locales()),
            Self::Chinese => Locale::Chinese,
            Self::English => Locale::English,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub enum Locale {
    #[serde(rename = "zh-CN")]
    Chinese,
    #[serde(rename = "en-US")]
    English,
}

static ENGLISH: AtomicBool = AtomicBool::new(false);

impl Locale {
    fn detect(locales: impl IntoIterator<Item = impl AsRef<str>>) -> Self {
        locales
            .into_iter()
            .find_map(|locale| {
                let primary = locale.as_ref().split(['-', '_', '.', '@']).next()?;
                if primary.eq_ignore_ascii_case("zh") {
                    Some(Self::Chinese)
                } else if primary.eq_ignore_ascii_case("en") {
                    Some(Self::English)
                } else {
                    None
                }
            })
            .unwrap_or(Self::English)
    }

    pub fn current() -> Self {
        if ENGLISH.load(Ordering::Relaxed) {
            Self::English
        } else {
            Self::Chinese
        }
    }

    pub fn set_current(self) {
        ENGLISH.store(self == Self::English, Ordering::Relaxed);
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Chinese => "简体中文",
            Self::English => "English (US)",
        }
    }

    pub(crate) fn game_codes(self) -> [&'static str; 2] {
        match self {
            Self::Chinese => ["zh_cn", "zh_CN"],
            Self::English => ["en_us", "en_US"],
        }
    }
}

pub fn translation(source: &str) -> Option<&'static str> {
    (Locale::current() == Locale::English)
        .then(|| english_translation(source))
        .flatten()
}

pub fn text(source: &str) -> &str {
    translation(source).unwrap_or(source)
}

#[cfg(test)]
#[path = "../../test/core/i18n.rs"]
mod tests;
