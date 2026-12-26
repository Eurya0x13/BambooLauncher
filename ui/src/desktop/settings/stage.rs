//! The same settings workspace is used with and without the island.
use bamboo_ui_home::layout::Layout;
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::{
    Context, Div, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Window, div, prelude::FluentBuilder as _, px,
};

use super::{
    SettingsTab,
    cards::{self, Group, Groups},
    controls,
};
#[cfg(not(target_os = "android"))]
use crate::design_system::loading_indicator;
use crate::design_system::{Continuous as _, Curve, palette, tokens::*};
use crate::desktop::{
    app_shell::AppShell,
    home::Wings,
    page_scaffold::PageTurn,
    staging::{TOP, scrollbar_lane, stage_title, units},
    widgets::{column, muted, row},
};

impl AppShell {
    #[cfg(target_os = "android")]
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
        let wings = Wings::settings(chrome.width, scale);
        let height = (chrome.height - chrome.header) / scale;
        let short = height < 540.;
        let top = if short { 6. } else { TOP };
        let gap = if short { 8. } else { 16. };
        // The page already ends above the home indicator on a phone.
        let bottom = if cfg!(target_os = "android") {
            logical::SPACE_S1
        } else {
            logical::SPACE_S3
        };
        let room = height - top - bottom;
        let extra = if controls::show_controls_tab() {
            42.
        } else {
            0.
        };
        #[cfg(not(target_os = "android"))]
        let compact = wings.left / scale < 150. || room < 372. + extra;
        #[cfg(target_os = "android")]
        let compact = !self.mobile_stage_fits(window);
        let width = if compact {
            chrome.width - wings.inset * 2.
        } else {
            wings.right
        };
        let mut view = div().relative().size_full();

        if !compact {
            let title_height = if self.bar_names_page() {
                0.
            } else {
                f32::from(TEXT_HERO.line_height) + gap
            };
            let nav = self.settings_nav_card(
                wings.left / scale,
                room - title_height - gap - f32::from(TOOLBAR_FIELD_HEIGHT),
                cfg!(target_os = "android") || room >= 504. + extra && wings.left / scale >= 224.,
                window,
                cx,
            );
            let left = column()
                .gap(units(gap))
                .absolute()
                .left(px(wings.inset))
                .top(units(top))
                .w(px(wings.left))
                .when(cfg!(target_os = "android"), |el| {
                    el.h(units(room)).occlude()
                })
                // Search then shares its row with the section heading on the right.
                .children((!self.bar_names_page()).then(|| {
                    div()
                        .when(self.appearance.has_backdrop(), |el| {
                            el.bg(palette(cx).surface)
                                .px(ui_length(SPACE_S3))
                                .g2(Curve::Control)
                        })
                        .child(stage_title(tr!("设置"), cx))
                }))
                .child(self.settings_nav.search.field(
                    window,
                    !cfg!(target_os = "android") && wings.left / scale < 210.,
                    self.appearance.workspace_surface_opacity(),
                    cx,
                ))
                .child(if cfg!(target_os = "android") {
                    let bleed = ui_length(SPACE_S1);
                    div()
                        .id("settings-rail-scroll")
                        .flex_1()
                        .min_h_0()
                        .m(-bleed)
                        .p(bleed)
                        .overflow_y_scroll()
                        .child(nav)
                        .into_any_element()
                } else {
                    nav.into_any_element()
                });
            view = view.child(self.enter_from(left, -1., cx));
        }
        let right = self
            .settings_stage_panel(width / scale, compact, window, cx)
            .gap(units(gap))
            .absolute()
            .right(px(wings.inset))
            .top(units(top))
            .w(px(width))
            .h(units(room))
            .when(cfg!(target_os = "android"), |el| el.occlude());

        view.child(self.enter_from(right, 1., cx))
    }

    fn settings_stage_panel(
        &mut self,
        width: f32,
        compact: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let searching = self.settings_nav.search.active(cx);
        let (lift, fade) = PageTurn::section(
            "settings-section",
            if searching {
                8
            } else {
                self.settings_tab as usize
            },
            window,
            cx,
        );
        let c = palette(cx);
        let trailing = if searching {
            div().into_any_element()
        } else {
            match self.settings_tab {
                SettingsTab::General | SettingsTab::Performance | SettingsTab::Appearance => {
                    div().into_any_element()
                }
                SettingsTab::Directories => self.directories_scan_actions(cx).into_any_element(),
                #[cfg(target_os = "android")]
                SettingsTab::Controls => div().into_any_element(),
                #[cfg(not(target_os = "android"))]
                SettingsTab::Controls => self.controls_actions(cx).into_any_element(),
                #[cfg(target_os = "android")]
                SettingsTab::Java => self.java_actions(cx).into_any_element(),
                #[cfg(not(target_os = "android"))]
                SettingsTab::Java => {
                    let mut actions = row().gap(SPACE_S2);
                    if !compact && let Some(activity) = self.java_settings.activity() {
                        actions = actions.child(loading_indicator("stage-java-work", activity, cx));
                    }

                    let actions = actions.child(self.java_scan_action(compact, cx));

                    actions.into_any_element()
                }
                SettingsTab::About => div().into_any_element(),
            }
        };

        let phone = cfg!(target_os = "android");
        let stacked_actions = compact
            && phone
            && !searching
            && matches!(
                self.settings_tab,
                SettingsTab::Directories | SettingsTab::Java
            );
        // The rail already names the section. Only rows with actions keep a title.
        let titled = !phone
            || compact
            || searching
            || matches!(
                self.settings_tab,
                SettingsTab::Directories | SettingsTab::Java
            );
        let title = if phone { TEXT_H3 } else { TEXT_H1 };
        let mut actions = Some(trailing);
        let header = row()
            .flex_none()
            .w_full()
            .justify_between()
            .gap(ui_length(if phone { SPACE_TIGHT } else { SPACE_S3 }))
            .h(ui_length(if phone {
                METRIC_SECTION_HEADER
            } else {
                BUTTON_LARGE
            }))
            .when(self.appearance.has_backdrop(), |el| {
                el.bg(c
                    .surface
                    .opacity(self.appearance.workspace_surface_opacity()))
                    .g2(Curve::Control)
                    .px(ui_length(SPACE_COMPACT))
            })
            .when_else(
                compact,
                |el| {
                    let picker = if phone {
                        (width * 0.48).min(158.)
                    } else if self.settings_tab == SettingsTab::Controls {
                        188.
                    } else {
                        146.
                    };
                    el.child(div().w(units(picker)).child(self.settings_picker(cx)))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(self.settings_nav.search.field(
                                    window,
                                    width < 580.,
                                    self.appearance.workspace_surface_opacity(),
                                    cx,
                                )),
                        )
                },
                |el| {
                    el.child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(ui_length(title.size))
                            .line_height(ui_length(title.line_height))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(c.text)
                            .child(if searching {
                                tr!("搜索结果")
                            } else if phone && self.settings_tab == SettingsTab::Java {
                                tr!("Java 运行时")
                            } else {
                                self.settings_tab.title()
                            }),
                    )
                },
            )
            .when(!stacked_actions, |el| el.children(actions.take()));
        #[cfg(target_os = "android")]
        let selector = (!searching && self.settings_tab == SettingsTab::Controls)
            .then(|| self.controls_toolbar(width, cx));
        #[cfg(target_os = "android")]
        let (body_lift, body_fade) = if selector.is_some() {
            let tab = self.controls.section();
            let (slide, alpha) = PageTurn::section("touch-controls-section", tab, window, cx);
            (lift + slide, fade.max(alpha))
        } else {
            (lift, fade)
        };

        #[cfg(not(target_os = "android"))]
        let (body_lift, body_fade) = (lift, fade);
        let mut sections = Vec::new();
        let scroll = if searching {
            sections = self.settings_nav.search.results(cx);
            &self.settings_nav.search.scroll
        } else {
            let groups = self.settings_groups(width, window, cx);
            let scroll = if self.settings_tab == SettingsTab::Java {
                &self.java_settings.scroll
            } else {
                &self.settings_scroll
            };

            if let Some(group) = self.settings_nav.target(window, cx)
                && let Some(index) = groups.iter().position(|(key, _)| *key == group)
            {
                scroll.scroll_to_top_of_item(index);
            }
            sections.extend(groups.into_iter().map(|(_, section)| section));
            scroll
        };
        let lane = scrollbar_lane(
            Scrollbar::vertical(scroll).id("settings-scrollbar"),
            self.appearance.ui_scale(),
        );
        let content = column()
            .id("settings-stage-body")
            .when_else(
                phone,
                |body| {
                    // Scroll clips shadows too. Keep the original card and hit bounds.
                    let bleed = ui_length(SPACE_S1);
                    body.absolute()
                        .top(-bleed)
                        .bottom(-bleed)
                        .left(-bleed)
                        .right(-bleed)
                        .p(bleed)
                },
                |body| body.size_full(),
            )
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(scroll)
            .gap(ui_length(if searching {
                SPACE_TIGHT
            } else if phone {
                SPACE_S2
            } else {
                SPACE_S4
            }))
            .pb(ui_length(SPACE_COMPACT))
            .children(sections.into_iter().map(|section| section.flex_none()));
        let viewport = div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .when(body_lift != 0. || body_fade > 0., |el| {
                el.top(units(14. * body_lift))
                    .opacity(1. - 0.32 * body_fade)
            })
            .child(content)
            .child(lane.right(units(-16.)));

        let panel = column()
            .children(titled.then(|| {
                header.when(lift != 0. || fade > 0., |el| {
                    el.relative().top(units(5. * lift)).opacity(1. - 0.2 * fade)
                })
            }))
            .children(actions.map(|actions| row().justify_end().flex_none().child(actions)));
        #[cfg(target_os = "android")]
        let panel = panel.children(selector);
        panel.child(viewport)
    }

    fn settings_groups(&self, width: f32, window: &mut Window, cx: &Context<Self>) -> Groups {
        let pending = |group| {
            vec![(
                group,
                cards::panel(cx).child(muted(tr!("正在加载设置…"), cx)),
            )]
        };
        match self.settings_tab {
            SettingsTab::General => self
                .general_settings_rows(width, cx)
                .unwrap_or_else(|| pending(Group::Language)),
            SettingsTab::Performance => self
                .performance_settings_rows(width, cx)
                .unwrap_or_else(|| pending(Group::Memory)),
            SettingsTab::Directories => {
                vec![(Group::Storage, self.directories_stage_body(width, cx))]
            }
            SettingsTab::Controls => {
                let size = px(width * self.appearance.ui_scale());
                let control = self.controls_page(size, cx);
                vec![(Group::Controls, div().w_full().child(control))]
            }
            #[cfg(target_os = "android")]
            SettingsTab::Java => vec![(
                Group::Java,
                cards::panel(cx).child(self.java_stage_panel(cx)),
            )],
            #[cfg(not(target_os = "android"))]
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
