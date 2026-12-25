use std::path::PathBuf;

use gpui_kit::{Context, Pixels, Window, WindowAppearance};
use serde::{Deserialize, Serialize};

use crate::design_system::{Appearance, tokens::*};

use super::{
    app_shell::{AppShell, Route},
    page_scaffold::{PageActivity, PageMotion, PageScaffold},
    widgets::reset_scroll,
};

pub(super) mod appearance;
pub(super) mod controls;
mod directories;
pub(super) mod game;
mod menus;
mod stage;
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

    pub(super) fn settings_page(&self, width: Pixels, cx: &Context<Self>) -> PageScaffold {
        let mut tabs_vec = vec![
            (SettingsTab::General, tr!("常规")),
            (SettingsTab::Performance, tr!("性能")),
            (SettingsTab::Directories, tr!("存储")),
        ];

        if controls::show_controls_tab() {
            tabs_vec.push((SettingsTab::Controls, tr!("操作与布局")));
        }

        tabs_vec.push((SettingsTab::Java, tr!("Java")));
        tabs_vec.push((SettingsTab::Appearance, tr!("外观")));
        tabs_vec.push((SettingsTab::About, tr!("关于")));
        let active = tabs_vec
            .iter()
            .position(|(tab, _)| *tab == self.settings_tab)
            .unwrap_or(0);
        let tab_labels: Vec<_> = tabs_vec.iter().map(|(_, label)| *label).collect();
        let tab_keys: Vec<_> = tabs_vec.iter().map(|(tab, _)| *tab).collect();
        let mut page = PageScaffold::new("settings-page", tr!("设置"), DESKTOP_MAIN_PADDING)
            .separated()
            .toolbar(crate::design_system::tabs(
                "settings-tabs",
                &tab_labels,
                active,
                self.appearance.workspace_surface_opacity(),
                cx.listener(move |view, tab: &usize, window, cx| {
                    if let Some(&target) = tab_keys.get(*tab)
                        && view.settings_tab != target
                    {
                        reset_scroll(&view.settings_scroll);
                        view.select_settings_tab(target, window, cx);
                    }
                }),
                cx,
            ));

        if self.settings_tab == SettingsTab::General {
            return self.general_settings_page(page.track_scroll(&self.settings_scroll), cx);
        }

        if self.settings_tab == SettingsTab::Performance {
            return self.performance_settings_page(page.track_scroll(&self.settings_scroll), cx);
        }

        if self.settings_tab == SettingsTab::Directories {
            return self.directories_page(page.track_scroll(&self.settings_scroll), cx);
        }

        if self.settings_tab == SettingsTab::Controls && controls::show_controls_tab() {
            return page
                .actions(self.controls_actions(cx))
                .track_scroll(&self.settings_scroll)
                .body(self.controls_page(width, cx));
        }

        if self.settings_tab == SettingsTab::Java {
            if let Some(activity) = self.java_settings.activity() {
                page.add_activity(PageActivity::new("java-work", activity));
            }

            return page
                .actions(self.java_actions(cx))
                .track_scroll(&self.java_settings.scroll)
                .body(self.java_panel(cx));
        }

        let mut page = page.track_scroll(&self.settings_scroll);
        if self.settings_tab == SettingsTab::About {
            if matches!(self.updates, update::State::Checking) {
                page.add_activity(PageActivity::new(
                    "launcher-update-check",
                    tr!("正在检查启动器更新"),
                ));
            }

            #[cfg(any(windows, target_os = "linux"))]
            return page.body(self.settings_columns(
                width,
                self.update_panel(cx),
                self.file_association_panel(cx),
            ));
            #[cfg(not(any(windows, target_os = "linux")))]
            return page.body(self.update_panel(cx));
        }

        page.body(self.appearance_page(width, cx))
    }
}
