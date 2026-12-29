//! Tabs and search stand above the groups. Wide pages show the groups in two columns.
use bamboo_ui_home::layout::Layout;
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::{
    Context, Div, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, Window, div, prelude::FluentBuilder as _,
};

use super::{
    SettingsTab,
    cards::{Group, Groups},
};
use crate::design_system::{
    Button, ButtonState, ButtonVariant, IconName, elastic_scroll, loading_indicator, tokens::*,
};
use crate::desktop::{
    app_shell::AppShell,
    page_scaffold::{PageTransition, scroll_edge},
    staging::{TITLE_GAP, measured_stage_title, scrollbar_lane, stage_top, units},
    widgets::{column, muted, row},
};

impl AppShell {
    pub(in crate::desktop) fn settings_activity(
        &self,
    ) -> Option<crate::desktop::page_scaffold::PageActivity> {
        use crate::desktop::page_scaffold::PageActivity;

        match self.settings_tab {
            SettingsTab::Java => self
                .java_settings
                .activity()
                .map(|message| PageActivity::new("java-work", message)),
            SettingsTab::About if matches!(self.updates, super::update::State::Checking) => Some(
                PageActivity::new("launcher-update-check", tr!("正在检查启动器更新")),
            ),
            _ => None,
        }
    }

    pub(in crate::desktop) fn settings_stage(
        &mut self,
        chrome: Layout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let scale = self.appearance.ui_scale();
        let height = (chrome.height - chrome.header) / scale;
        let short = height < 540.;
        let compact = chrome.compact;
        let top = stage_top(compact);
        let gap = if short {
            logical::SPACE_S2
        } else {
            logical::SPACE_S3
        };
        let bottom = if compact {
            logical::SPACE_S1
        } else {
            logical::SPACE_S3
        };
        let page = chrome.width / scale;
        let inset = chrome.inset / scale;
        let panel = self
            .settings_stage_panel(page - inset * 2., gap, window, cx)
            .gap(units(gap))
            .absolute()
            .left(units(inset))
            .right(units(inset))
            .top(units(top))
            .h(units(height - top - bottom))
            .when(compact, |el| el.occlude());

        div().relative().size_full().child(panel)
    }

    fn settings_stage_panel(
        &mut self,
        width: f32,
        gap: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let page = (!self.settings_nav.search.active(cx)).then_some(self.settings_tab);
        let narrow = self.appearance.compact;
        let current = self.settings_body(page, width, gap, window, cx);
        let (title, head) = if self.rail_names_page() {
            (None, 0.)
        } else {
            let (title, width) = measured_stage_title(tr!("设置"), window, cx);
            let title = title.mr(ui_length(TITLE_GAP - SPACE_S4));
            (Some(title), width + f32::from(TITLE_GAP))
        };
        let field = if narrow {
            METRIC_SETTINGS_SEARCH_COMPACT
        } else {
            METRIC_SETTINGS_SEARCH
        };
        let strip = (width - head - f32::from(field + SPACE_S4)).max(1.);
        let tabs = self
            .settings_tabs(strip, window, cx)
            .id("settings-tabs")
            .role(Role::TabList)
            .aria_label(tr!("设置"));
        let search = self.settings_nav.search.field(
            window,
            true,
            self.appearance.workspace_surface_opacity(),
            cx,
        );
        let header = row()
            .flex_none()
            .w_full()
            .h(ui_length(BUTTON_LARGE))
            .gap(ui_length(SPACE_S4))
            .children(title)
            .child(
                div()
                    .id("settings-tab-scroll")
                    .flex_1()
                    .min_w_0()
                    .overflow_x_scroll()
                    .track_scroll(self.settings_nav.tabs.handle())
                    .on_scroll(cx.listener(|view, _, _, _| view.settings_nav.tabs.stop()))
                    .child(tabs),
            )
            .child(div().flex_none().w(ui_length(field)).child(search));
        column().child(header).child(current.flex_1())
    }

    fn settings_body(
        &mut self,
        page: Option<SettingsTab>,
        width: f32,
        gap: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let searching = page.is_none();
        let tab = page.unwrap_or(self.settings_tab);
        let narrow = self.appearance.compact;
        let trailing = if searching {
            div().into_any_element()
        } else {
            match tab {
                SettingsTab::General | SettingsTab::Performance | SettingsTab::Appearance => {
                    div().into_any_element()
                }
                SettingsTab::Directories => self.directories_scan_actions(cx).into_any_element(),
                SettingsTab::Controls => div().into_any_element(),
                SettingsTab::Java => {
                    let activity = self.java_settings.activity();
                    let mut actions = row().gap(ui_length(SPACE_S2));
                    if !self.appearance.compact
                        && let Some(activity) = activity
                    {
                        actions = actions.child(loading_indicator("stage-java-work", activity, cx));
                    }

                    let state = ButtonState::disabled_if(activity.is_some());
                    let check = Button::labeled_icon(
                        "check-local-java",
                        tr!("重新检查"),
                        IconName::RefreshCcw,
                    )
                    .tile()
                    .variant(ButtonVariant::Outline)
                    .state(state)
                    .on_click(cx.listener(|view, _, window, cx| view.refresh_java(window, cx)));

                    actions.child(check).into_any_element()
                }
                SettingsTab::About => div().into_any_element(),
            }
        };

        // Only sections with actions of their own repeat their name above the groups.
        let named = !searching && matches!(tab, SettingsTab::Directories | SettingsTab::Java);
        let heading = (searching || named).then(|| {
            let name = if searching {
                tr!("搜索结果")
            } else if tab == SettingsTab::Java {
                tr!("Java 运行时")
            } else {
                tab.title()
            };

            row()
                .flex_none()
                .w_full()
                .justify_between()
                .gap(ui_length(SPACE_S3))
                .child(
                    TEXT_NAV_TITLE
                        .apply_title(div())
                        .min_w_0()
                        .truncate()
                        .child(name),
                )
                .child(trailing)
        });
        let selector =
            (!searching && tab == SettingsTab::Controls).then(|| self.controls_toolbar(cx));
        let body_turn = if selector.is_some() {
            let tab = self.controls.section();
            PageTransition::section("touch-controls-section", tab, window, cx)
        } else {
            PageTransition::default()
        };

        let mut sections = Vec::new();
        let scroll = if searching {
            sections = self
                .settings_nav
                .search
                .results(self.appearance.compact, cx);
            &self.settings_nav.search.scroll
        } else {
            // Short groups stand side by side. Lists and editors keep the full width.
            let pair = !narrow
                && width >= BREAKPOINT_SETTINGS_COLUMNS
                && matches!(
                    tab,
                    SettingsTab::General | SettingsTab::Performance | SettingsTab::Appearance
                );
            let span = if pair {
                (width - logical::SPACE_S4) * 0.5
            } else {
                width
            };
            let groups = self.settings_groups(tab, span, window, cx);
            let scroll = if tab == SettingsTab::Java {
                &self.java_settings.scroll
            } else {
                &self.settings_scroll
            };
            self.settings_nav
                .scroll_to_top(scroll, window, cx.reduce_motion());

            if let Some(group) = self.settings_nav.target(window, cx)
                && !pair
                && let Some(index) = groups.iter().position(|(key, _)| *key == group)
            {
                scroll.scroll_to_top_of_item(index);
            }
            let groups = groups.into_iter().map(|(_, section)| section.flex_none());
            if pair {
                let mut left: Vec<_> = groups.collect();
                let right = left.split_off(left.len().div_ceil(2));
                let side = |groups: Vec<Div>| {
                    column()
                        .flex_1()
                        .min_w_0()
                        .gap(ui_length(SPACE_S7))
                        .children(groups)
                };
                let columns = row()
                    .w_full()
                    .items_start()
                    .gap(ui_length(SPACE_S4))
                    .child(side(left))
                    .child(side(right));
                sections.push(columns);
            } else {
                sections.extend(groups);
            }
            scroll
        };
        let lane = scrollbar_lane(
            Scrollbar::vertical(scroll).id("settings-scrollbar"),
            self.appearance.ui_scale(),
        );
        let content = column()
            .id("settings-stage-body")
            .size_full()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(scroll)
            .on_scroll(cx.listener(|view, _, _, _| view.settings_nav.return_to_top = None))
            .gap(ui_length(if searching { SPACE_TIGHT } else { SPACE_S7 }))
            .pb(ui_length(SPACE_COMPACT))
            .children(sections.into_iter().map(|section| section.flex_none()));
        let distance = -scroll.offset().y;
        let viewport = div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(elastic_scroll(scroll, content))
            .children(scroll_edge(
                distance,
                crate::design_system::palette(cx).canvas,
            ))
            .child(lane.right(units(-16.)));

        column()
            .size_full()
            .min_h_0()
            .gap(units(gap))
            .children(heading)
            .children(selector)
            .child(body_turn.apply(viewport))
    }

    fn settings_groups(
        &self,
        tab: SettingsTab,
        width: f32,
        window: &mut Window,
        cx: &Context<Self>,
    ) -> Groups {
        let pending = |group| {
            vec![(
                group,
                self.settings_panel(cx)
                    .child(muted(tr!("正在加载设置…"), cx)),
            )]
        };
        match tab {
            SettingsTab::General => self
                .general_settings_rows(width, cx)
                .unwrap_or_else(|| pending(Group::Language)),
            SettingsTab::Performance => self
                .performance_settings_rows(width, cx)
                .unwrap_or_else(|| pending(Group::Memory)),
            SettingsTab::Directories => {
                vec![(Group::Storage, self.directories_stage_body(cx))]
            }
            SettingsTab::Controls => {
                let control = self.controls_page(width, cx);
                vec![(Group::Controls, div().w_full().child(control))]
            }
            SettingsTab::Java => vec![(Group::Java, self.java_stage_panel(width, cx))],
            SettingsTab::Appearance => self.appearance_stage_body(width, window, cx),
            SettingsTab::About => self.about_stage_body(cx),
        }
    }

    fn about_stage_body(&self, cx: &Context<Self>) -> Groups {
        vec![
            (Group::Updates, self.update_panel(cx)),
            #[cfg(any(windows, target_os = "linux"))]
            (Group::Associations, self.file_association_panel(cx)),
        ]
    }
}
