//! The settings sections. One strip of tabs stands above every layout.
use std::time::Instant;

use bamboo_ui_widgets::settings::Destination;
use gpui_kit::{Context, Div, ScrollHandle, Window, px};

use super::{SettingsTab, cards::Group, search::Search};
use crate::design_system::{
    IconName, Spring,
    tokens::{MOTION_NORMAL, MOTION_SETTLE},
};
use crate::desktop::{app_shell::AppShell, staging::TabViewport};

pub(in crate::desktop) struct SettingsNav {
    pub(super) tabs: TabViewport,
    pub(super) return_to_top: Option<Spring>,
    pub(in crate::desktop) search: Search,
    target: Option<(Group, Instant)>,
    pub(super) field: Option<&'static str>,
}

impl SettingsNav {
    pub(in crate::desktop) fn new(window: &mut Window, cx: &mut Context<AppShell>) -> Self {
        Self {
            tabs: TabViewport::default(),
            return_to_top: None,
            search: Search::new(window, cx),
            target: None,
            field: None,
        }
    }

    pub(in crate::desktop) fn reveal(&mut self, group: Group) {
        self.target = Some((group, Instant::now()));
        self.field = None;
        self.return_to_top = None;
    }

    /// Disclosures measure their expanded height during prepaint. Follow them
    /// through their first full-height frame, including a slow initial frame.
    pub(super) fn target(&mut self, window: &Window, cx: &Context<AppShell>) -> Option<Group> {
        let (group, start) = self.target?;
        let fold = matches!(group, Group::Jvm | Group::Graphics);
        #[cfg(not(target_os = "android"))]
        let fold = fold || group == Group::Commands;

        if fold && !cx.reduce_motion() && start.elapsed() < MOTION_NORMAL {
            window.request_animation_frame();
        } else {
            self.target = None;
            self.field = None;
        }
        Some(group)
    }
}

fn advance(track: &mut Option<Spring>, window: &Window, reduced: bool) -> Option<f32> {
    let spring = (*track)?;
    let now = Instant::now();
    if reduced || !spring.moving(now) {
        *track = None;
        Some(spring.target())
    } else {
        window.request_animation_frame();
        Some(spring.position(now))
    }
}

impl SettingsNav {
    pub(super) fn scroll_to_top(&mut self, scroll: &ScrollHandle, window: &Window, reduced: bool) {
        if let Some(y) = advance(&mut self.return_to_top, window, reduced) {
            let mut offset = scroll.offset();
            offset.y = px(y);
            scroll.set_offset(offset);
        }
    }
}

impl SettingsTab {
    const ALL: [Self; 7] = [
        Self::General,
        Self::Performance,
        Self::Directories,
        Self::Controls,
        Self::Java,
        Self::Appearance,
        Self::About,
    ];
    /// Hosts without touch controls leave their section out.
    const DESKTOP: [Self; 6] = [
        Self::General,
        Self::Performance,
        Self::Directories,
        Self::Java,
        Self::Appearance,
        Self::About,
    ];

    #[cfg(test)]
    fn visible(controls: bool) -> impl Iterator<Item = Self> + Clone {
        Self::ALL
            .into_iter()
            .filter(move |tab| *tab != Self::Controls || controls)
    }

    pub(super) fn destination(self) -> Destination {
        Destination {
            title: self.title(),
            icon: self.icon(),
        }
    }

    pub(super) fn title(self) -> &'static str {
        match self {
            Self::General => tr!("常规"),
            Self::Performance => tr!("性能"),
            Self::Directories => tr!("存储"),
            Self::Controls => tr!("操作与布局"),
            Self::Java => tr!("Java"),
            Self::Appearance => tr!("外观"),
            Self::About => tr!("关于"),
        }
    }

    pub(super) fn icon(self) -> IconName {
        match self {
            Self::General => IconName::SlidersHorizontal,
            Self::Performance => IconName::Gauge,
            Self::Directories => IconName::HardDrive,
            Self::Controls => IconName::Hand,
            Self::Java => IconName::Coffee,
            Self::Appearance => IconName::Palette,
            Self::About => IconName::Info,
        }
    }
}

impl AppShell {
    pub(super) fn settings_tabs(&mut self, width: f32, window: &Window, cx: &Context<Self>) -> Div {
        let controls = self.controls.available;
        let current = self.settings_tab;
        let bind = cx.listener(|view, tab: &SettingsTab, window, cx| {
            let tab = *tab;
            if view.settings_tab != tab {
                view.select_settings_tab(tab, window, cx);
            } else {
                view.clear_settings_search(window, cx);
                let scroll = if tab == SettingsTab::Java {
                    &view.java_settings.scroll
                } else {
                    &view.settings_scroll
                };
                let now = Instant::now();
                let top = Spring::rest(scroll.offset().y.into(), now);
                view.settings_nav.return_to_top = Some(top.aim(0., now, MOTION_SETTLE));
                view.settings_nav.tabs.recenter();
                cx.notify();
            }
        });
        let item = |tab: SettingsTab| (tab, tab.title().into());
        let tabs = &self.settings_nav.tabs;
        let id = "settings-category";

        if controls {
            return tabs.render(
                id,
                SettingsTab::ALL.map(item),
                current,
                width,
                window,
                cx,
                bind,
            );
        }
        tabs.render(
            id,
            SettingsTab::DESKTOP.map(item),
            current,
            width,
            window,
            cx,
            bind,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controls_visibility_depends_on_host_capability() {
        for available in [false, true] {
            let tabs = SettingsTab::visible(available);
            let controls = tabs.filter(|tab| *tab == SettingsTab::Controls).count();
            assert_eq!(controls, usize::from(available));
        }
    }
}
