use std::path::PathBuf;

use gpui_kit::{Context, Pixels, Window, WindowAppearance};
use serde::{Deserialize, Serialize};

use crate::design_system::{Appearance, tokens::*};

use super::{
    app_shell::{AppShell, Route},
    page_scaffold::{PageMotion, PageScaffold},
    widgets::reset_scroll,
};

pub(super) mod appearance;
pub(super) mod game;
pub(super) mod update;
mod wallpaper;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum SettingsTab {
    #[default]
    Game,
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
        self.settings_tab = tab;
        self.open_settings_tab(window, cx);
        if previous != tab && self.route == Route::Settings {
            self.page_motion = Some(PageMotion::between_tabs(previous as usize, tab as usize));
        }
        cx.notify();
    }

    pub(super) fn open_settings_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.settings_tab {
            SettingsTab::Game => self.prepare_game_settings(window, cx),
            SettingsTab::Java => self.refresh_java(window, cx),
            _ => {}
        }
    }

    pub(super) fn settings_page(&self, width: Pixels, cx: &Context<Self>) -> PageScaffold {
        let tabs = [
            (SettingsTab::Game, tr!("游戏管理")),
            (SettingsTab::Java, tr!("Java 运行时")),
            (SettingsTab::Appearance, tr!("外观")),
            (SettingsTab::About, tr!("关于")),
        ];
        let active = tabs
            .iter()
            .position(|(tab, _)| *tab == self.settings_tab)
            .unwrap_or(0);
        let page = PageScaffold::new("settings-page", tr!("设置"), DESKTOP_MAIN_PADDING)
            .separated()
            .toolbar(crate::design_system::tabs(
                "settings-tabs",
                &tabs.map(|(_, label)| label),
                active,
                self.appearance.workspace_surface_opacity(),
                cx.listener(move |view, tab: &usize, window, cx| {
                    if view.settings_tab != tabs[*tab].0 {
                        reset_scroll(&view.settings_scroll);
                        view.select_settings_tab(tabs[*tab].0, window, cx);
                    }
                }),
                cx,
            ));
        if self.settings_tab == SettingsTab::Game {
            return self.game_settings_page(page.track_scroll(&self.settings_scroll), cx);
        }
        if self.settings_tab == SettingsTab::Java {
            return page
                .actions(self.java_actions(cx))
                .track_scroll(&self.java_settings.scroll)
                .body(self.java_panel(cx));
        }

        let page = page.track_scroll(&self.settings_scroll);
        if self.settings_tab == SettingsTab::About {
            return page.body(self.update_panel(cx));
        }
        page.body(self.appearance_page(width, cx))
    }
}
