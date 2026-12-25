use std::path::PathBuf;

use gpui_kit::{Context, Window, WindowAppearance};
use serde::{Deserialize, Serialize};

use crate::design_system::Appearance;

use super::{
    app_shell::{AppShell, Route},
    page_scaffold::PageMotion,
};
pub(super) mod appearance;
pub(in crate::desktop) mod cards;
pub(super) mod controls;
mod directories;
pub(super) mod game;
mod menus;
mod navigation;
mod search;
mod stage;
pub(super) use navigation::SettingsNav;
pub(super) mod update;
use bamboo_ui_wallpaper as wallpaper;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum SettingsTab {
    #[default]
    General,
    Performance,
    Directories,
    Controls,
    Java,
    Appearance,
    About,
}

#[derive(Clone, Copy, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(super) enum ThemePreference {
    #[default]
    Dark,
    Light,
    System,
}

impl ThemePreference {
    pub(super) const ALL: [(Self, &'static str, &'static str); 3] = [
        (Self::Dark, "dark", "深色"),
        (Self::Light, "light", "浅色"),
        (Self::System, "system", "跟随系统"),
    ];

    pub(super) fn parse(saved: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .find(|(_, key, _)| *key == saved)
            .map(|(theme, _, _)| *theme)
    }

    pub(super) fn resolve(self, window: &Window) -> Appearance {
        match self {
            Self::Dark => Appearance::Dark,
            Self::Light => Appearance::Light,
            Self::System => match window.appearance() {
                WindowAppearance::Dark | WindowAppearance::VibrantDark => Appearance::Dark,
                WindowAppearance::Light | WindowAppearance::VibrantLight => Appearance::Light,
            },
        }
    }
}

#[cfg(target_os = "android")]
pub(super) fn preference_path() -> Option<PathBuf> {
    Some(
        crate::minecraft::private_data_dir()
            .ok()?
            .join("appearance"),
    )
}

#[cfg(not(target_os = "android"))]
pub(super) fn preference_path() -> Option<PathBuf> {
    if std::env::var_os("BAMBOO_CURSEFORGE_PREVIEW").is_some() {
        return Some(crate::minecraft::data_dir().ok()?.join("appearance"));
    }

    Some(
        dirs::config_dir()?
            .join("BambooLauncher")
            .join("appearance"),
    )
}

impl AppShell {
    pub(super) fn select_settings_tab(
        &mut self,
        tab: SettingsTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let previous = self.settings_tab;
        self.clear_settings_search(window, cx);
        if previous != tab {
            super::widgets::reset_scroll(&self.settings_scroll);
            super::widgets::reset_scroll(&self.java_settings.scroll);
        }
        self.settings_tab = tab;
        self.open_settings_tab(window, cx);

        if previous != tab && self.route == Route::Settings {
            self.page_motion = Some(PageMotion::between_tabs(previous as usize, tab as usize));
        }

        cx.notify();
    }

    pub(super) fn open_settings_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Keep summaries fresh for the staged navigation rail while staying lightweight.
        self.prepare_game_settings(window, cx);

        match self.settings_tab {
            SettingsTab::General | SettingsTab::Performance => {}
            SettingsTab::Directories => self.scan_directories(None, cx),
            SettingsTab::Controls => self.reload_touch_controls(window, cx),
            SettingsTab::Java => self.refresh_java(window, cx),
            SettingsTab::Appearance | SettingsTab::About => {}
        }
    }
}
