use std::{
    fs, io,
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result};
use gpui_kit::{
    Context, IntoElement, ParentElement as _, PathPromptOptions, Styled as _, Window,
    WindowAppearance, div,
};

use crate::design_system::{
    Appearance, Button, ButtonState, ButtonVariant, CustomTheme, ThemeDefinition, tokens::*,
};

use super::{
    app_shell::{AppShell, Route},
    page_scaffold::PageScaffold,
    store,
    widgets::{column, muted, reset_scroll, row},
};

pub(super) mod game;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum SettingsTab {
    #[default]
    Game,
    Java,
    Appearance,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum ThemePreference {
    #[default]
    Dark,
    Light,
    System,
}

impl ThemePreference {
    const ALL: [(Self, &'static str, &'static str); 3] = [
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

pub(super) fn custom_theme_path() -> Option<PathBuf> {
    preference_path().map(|path| path.with_file_name("custom-theme.json"))
}

fn import_theme(source: &Path, destination: &Path) -> Result<CustomTheme> {
    let definition = ThemeDefinition::import(source)?;
    let theme = definition.resolve()?;
    fs::create_dir_all(destination.parent().context(tr!("保存目录无效"))?)?;
    store::write(destination, &definition)?;
    Ok(theme)
}

impl AppShell {
    pub(super) fn apply_theme(&self, window: &Window, cx: &mut Context<Self>) {
        self.preference
            .resolve(window)
            .apply_custom(self.custom_theme.as_ref(), cx);
    }

    pub(super) fn set_theme(
        &mut self,
        preference: ThemePreference,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.preference = preference;
        self.apply_theme(window, cx);
        if let Some(path) = preference_path() {
            let (_, key, _) = ThemePreference::ALL
                .into_iter()
                .find(|(theme, _, _)| *theme == preference)
                .unwrap();
            if let Some(parent) = path.parent() {
                if std::fs::create_dir_all(parent)
                    .and_then(|()| std::fs::write(&path, key))
                    .is_err()
                {
                    self.notify_message(tr!("未能保存外观偏好"), cx);
                }
            }
        }
        cx.notify();
    }

    fn choose_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.importing_theme {
            return;
        }
        let Some(destination) = custom_theme_path() else {
            self.notify_message(tr!("未能保存外观偏好"), cx);
            return;
        };
        self.importing_theme = true;
        let selection = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(tr!("选择 Lua 主题文件").into()),
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = match selection.await {
                Ok(Ok(paths)) => match paths.and_then(|mut paths| paths.pop()) {
                    Some(path) => {
                        cx.background_executor()
                            .spawn(async move { import_theme(&path, &destination).map(Some) })
                            .await
                    }
                    None => Ok(None),
                },
                _ => Err(anyhow::anyhow!(tr!("未能打开文件选择器。"))),
            };
            let _ = view.update_in(cx, |view, window, cx| {
                view.importing_theme = false;
                match result {
                    Ok(Some(theme)) => {
                        view.custom_theme = Some(theme);
                        view.apply_theme(window, cx);
                    }
                    Ok(None) => {}
                    Err(error) => view
                        .notify_message(tr_format!("导入主题失败 - {error:#}", error = error), cx),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn reset_theme(&mut self, window: &Window, cx: &mut Context<Self>) {
        if let Some(path) = custom_theme_path()
            && let Err(error) = fs::remove_file(path)
            && error.kind() != io::ErrorKind::NotFound
        {
            self.notify_message(tr_format!("恢复主题失败 - {error:#}", error = error), cx);
            return;
        }
        self.custom_theme = None;
        self.apply_theme(window, cx);
        cx.notify();
    }

    pub(super) fn select_settings_tab(
        &mut self,
        tab: SettingsTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings_tab = tab;
        self.open_settings_tab(window, cx);
        cx.notify();
    }

    pub(super) fn open_settings_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.settings_tab {
            SettingsTab::Game => self.prepare_game_settings(window, cx),
            SettingsTab::Java => self.refresh_java(window, cx),
            _ => {}
        }
    }

    pub(super) fn settings_page(&self, cx: &Context<Self>) -> PageScaffold {
        let tabs = [
            (SettingsTab::Game, tr!("游戏管理")),
            (SettingsTab::Java, tr!("Java 运行时")),
            (SettingsTab::Appearance, tr!("外观")),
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

        page.track_scroll(&self.settings_scroll).body(
            column()
                .items_start()
                .child(TEXT_H2.apply(div().child(tr!("外观"))))
                .child(
                    row().children(ThemePreference::ALL.map(|(theme, key, label)| {
                        Button::new(key, tr!(label))
                            .tile()
                            .variant(ButtonVariant::Outline)
                            .selected(self.preference == theme)
                            .on_click(cx.listener(move |view, _, window, cx| {
                                view.set_theme(theme, window, cx)
                            }))
                    })),
                )
                .child(self.custom_theme_controls(cx))
                .child(self.preview_entry(cx)),
        )
    }

    fn custom_theme_controls(&self, cx: &Context<Self>) -> impl IntoElement {
        let active = self
            .custom_theme
            .as_ref()
            .map_or(tr!("竹色"), |theme| theme.name.as_str());
        column()
            .items_start()
            .gap(SPACE_S2)
            .child(TEXT_H3.apply(div().child(tr!("主题配色"))))
            .child(muted(active.to_owned(), cx))
            .child(
                row().flex_wrap().children([
                    Button::new("import-lua-theme", tr!("导入 Lua 主题"))
                        .tile()
                        .variant(ButtonVariant::Outline)
                        .state(if self.importing_theme {
                            ButtonState::Loading
                        } else {
                            ButtonState::Ready
                        })
                        .on_click(cx.listener(|view, _, window, cx| view.choose_theme(window, cx))),
                    Button::new("reset-lua-theme", tr!("恢复竹色主题"))
                        .tile()
                        .variant(ButtonVariant::Outline)
                        .state(ButtonState::disabled_if(self.importing_theme))
                        .on_click(cx.listener(|view, _, window, cx| view.reset_theme(window, cx))),
                ]),
            )
    }

    fn preview_entry(&self, cx: &Context<Self>) -> impl IntoElement {
        Button::new("component-preview-entry", tr!("组件预览"))
            .tile()
            .variant(ButtonVariant::Ghost)
            .on_click(cx.listener(|view, _, window, cx| view.navigate(Route::Preview, window, cx)))
    }
}
