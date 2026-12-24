//! Settings on a scene: compact navigation card on the left, floating settings
//! panel on the right, framing the cabin close-up between them.
use bamboo_core::update;
use bamboo_ui_home::layout::Layout;
use gpui_kit::{
    Context, Div, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use crate::design_system::{
    Button, Continuous as _, Curve, IconName, loading_indicator, palette, sized_icon, tokens::*,
};
use crate::desktop::{
    app_shell::AppShell,
    home::Wings,
    instances::storage::size,
    staging::{BOTTOM, TOP, stage_panel, stage_title, units},
    widgets::{column, muted, reset_scroll, row},
};
use crate::minecraft::settings::{GameDownloadSource, JavaChoice, MemoryMode, Priority};

use super::{SettingsTab, controls, update as updater};

const PANEL_PAD: f32 = 24.;

impl AppShell {
    pub(in crate::desktop) fn settings_stage(
        &self,
        wings: Wings,
        chrome: Layout,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let scale = wings.scale;
        let room = (chrome.height - chrome.header) / scale - TOP - BOTTOM;
        let nav = self.settings_nav_card(room, window, cx);
        let left = div().absolute().inset_0().child(
            column()
                .gap(units(16.))
                .absolute()
                .left(px(wings.inset))
                .top(units(TOP))
                .w(px(wings.left))
                .child(stage_title(tr!("设置"), cx))
                .child(nav),
        );
        let right = div().absolute().inset_0().child(
            self.settings_stage_panel(window, cx)
                .absolute()
                .right(px(wings.inset))
                .top(units(TOP))
                .w(px(wings.right))
                .h(units(room)),
        );

        div()
            .relative()
            .size_full()
            .child(self.enter_from(left, -1., cx))
            .child(self.enter_from(right, 1., cx))
    }

    fn settings_nav_card(&self, room: f32, window: &Window, cx: &Context<Self>) -> Div {
        let c = palette(cx);
        let mut items = vec![
            (
                SettingsTab::General,
                IconName::SlidersHorizontal,
                tr!("常规"),
                self.general_summary(),
            ),
            (
                SettingsTab::Performance,
                IconName::Gauge,
                tr!("性能"),
                self.performance_summary(),
            ),
            (
                SettingsTab::Directories,
                IconName::HardDrive,
                tr!("存储"),
                self.directories_summary(),
            ),
        ];

        if controls::show_controls_tab() {
            items.push((
                SettingsTab::Controls,
                IconName::Hand,
                tr!("操作与布局"),
                tr!("触控布局与手势").to_owned(),
            ));
        }

        items.push((
            SettingsTab::Java,
            IconName::Coffee,
            tr!("Java"),
            self.java_summary(),
        ));
        items.push((
            SettingsTab::Appearance,
            IconName::Palette,
            tr!("外观"),
            self.appearance.theme_summary(),
        ));
        items.push((
            SettingsTab::About,
            IconName::Info,
            tr!("关于"),
            self.about_summary(),
        ));

        const PAD: f32 = 10.;
        const HEIGHT: f32 = 56.;
        const GAP: f32 = 4.;
        let top = |index: usize| PAD + index as f32 * (HEIGHT + GAP);
        let goal = items
            .iter()
            .position(|item| item.0 == self.settings_tab)
            .map(|index| [top(index), HEIGHT]);
        let inset = units(PAD).to_pixels(window.rem_size());
        let frame = self.settings_marker.frame(goal, inset, window, cx);
        let marker = div()
            .absolute()
            .left(units(PAD))
            .right(units(PAD))
            .top(units(frame.left))
            .h(units(frame.width))
            .bg(c.text)
            .g2(Curve::Control);

        let max_height = (room - 60.).max(200.);
        let active_icon_tint = if c.canvas.l < 0.5 { c.accent } else { c.canvas };

        stage_panel(cx)
            .w_full()
            .max_h(units(max_height))
            .overflow_hidden()
            .child(
                column()
                    .id("settings-stage-nav")
                    .overflow_y_scroll()
                    .w_full()
                    .relative()
                    .p(units(PAD))
                    .gap(units(GAP))
                    .child(marker)
                    .children(items.into_iter().enumerate().map(
                        |(index, (tab, glyph, title, subtitle))| {
                            let active = self.settings_tab == tab;
                            let start = (frame.left - top(index)).clamp(0., HEIGHT);
                            let end = (frame.left + frame.width - top(index)).clamp(0., HEIGHT);
                            let aria = format!("{title}，{subtitle}");

                            Button::animated(("settings-nav-item", index), aria, 200, move |f| {
                                let hover = if end > start { 0. } else { f.hover };
                                let content = |covered: bool| {
                                    let icon_color = if covered {
                                        active_icon_tint
                                    } else {
                                        c.text_muted.blend(c.text.opacity(hover))
                                    };
                                    let title_color = if covered { c.canvas } else { c.text };
                                    let sub_color = if covered {
                                        c.canvas.opacity(0.68)
                                    } else {
                                        c.text_muted
                                    };

                                    row()
                                        .relative()
                                        .top(px(f.depth))
                                        .w_full()
                                        .h(units(HEIGHT))
                                        .flex_none()
                                        .px(units(14.))
                                        .py(units(9.))
                                        .gap(units(14.))
                                        .bg(c.surface_hover.opacity(hover))
                                        .g2(Curve::Control)
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .text_color(icon_color)
                                                .child(sized_icon(glyph.clone(), ICON_SMALL)),
                                        )
                                        .child(
                                            column()
                                                .flex_1()
                                                .min_w_0()
                                                .gap(units(2.))
                                                .child(
                                                    div()
                                                        .truncate()
                                                        .text_size(units(15.))
                                                        .line_height(units(20.))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(title_color)
                                                        .child(title),
                                                )
                                                .child(
                                                    div()
                                                        .truncate()
                                                        .text_size(units(12.))
                                                        .line_height(units(16.))
                                                        .text_color(sub_color)
                                                        .child(subtitle.clone()),
                                                ),
                                        )
                                };

                                if start == end || end - start == HEIGHT {
                                    return content(start != end);
                                }

                                // Clip both inks at the moving edge, including between text lines.
                                let slice = |from: f32, to: f32, covered| {
                                    div()
                                        .absolute()
                                        .top(units(from))
                                        .w_full()
                                        .h(units(to - from))
                                        .overflow_hidden()
                                        .child(
                                            div()
                                                .absolute()
                                                .top(units(-from))
                                                .w_full()
                                                .child(content(covered)),
                                        )
                                };
                                div()
                                    .relative()
                                    .w_full()
                                    .h(units(HEIGHT))
                                    .child(slice(start, end, true))
                                    .children((start > 0.).then(|| slice(0., start, false)))
                                    .children((end < HEIGHT).then(|| slice(end, HEIGHT, false)))
                            })
                            .full_width()
                            .selected_in_content(active)
                            .on_click(cx.listener(
                                move |view, _, window, cx| {
                                    if view.settings_tab != tab {
                                        reset_scroll(&view.settings_scroll);
                                        view.select_settings_tab(tab, window, cx);
                                    }
                                },
                            ))
                        },
                    )),
            )
    }

    fn settings_stage_panel(&self, window: &Window, cx: &Context<Self>) -> Div {
        let c = palette(cx);
        let title = match self.settings_tab {
            SettingsTab::General => tr!("常规"),
            SettingsTab::Performance => tr!("性能"),
            SettingsTab::Directories => tr!("存储"),
            SettingsTab::Controls => tr!("操作与布局"),
            SettingsTab::Java => tr!("Java"),
            SettingsTab::Appearance => tr!("外观"),
            SettingsTab::About => tr!("关于"),
        };

        let trailing = match self.settings_tab {
            SettingsTab::General | SettingsTab::Performance | SettingsTab::Appearance => div()
                .text_size(units(13.))
                .text_color(c.text_muted)
                .child(tr!("改动立即生效"))
                .into_any_element(),
            SettingsTab::Directories => self.directories_scan_actions(cx).into_any_element(),
            SettingsTab::Controls => self.controls_actions(cx).into_any_element(),
            SettingsTab::Java => {
                let mut actions = row().gap(SPACE_S2);
                if let Some(activity) = self.java_settings.activity() {
                    actions = actions.child(loading_indicator("stage-java-work", activity, cx));
                }

                actions.child(self.java_actions(cx)).into_any_element()
            }
            SettingsTab::About => {
                let mut right = row().gap(SPACE_S2);
                if matches!(self.updates, updater::State::Checking) {
                    right = right.child(loading_indicator(
                        "stage-update-check",
                        tr!("正在检查启动器更新"),
                        cx,
                    ));
                }

                right
                    .child(
                        div()
                            .text_size(units(13.))
                            .text_color(c.text_muted)
                            .child(format!("v{}", update::current_version())),
                    )
                    .into_any_element()
            }
        };

        let header = row()
            .flex_shrink_0()
            .w_full()
            .justify_between()
            .gap(units(12.))
            .px(units(PANEL_PAD))
            .pt(units(20.))
            .pb(units(14.))
            .child(
                div()
                    .text_size(units(20.))
                    .line_height(units(26.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c.text)
                    .child(title),
            )
            .child(trailing);

        let body = match self.settings_tab {
            SettingsTab::General => self
                .general_settings_rows(cx)
                .unwrap_or_else(|| column().child(muted(tr!("正在加载设置…"), cx)))
                .into_any_element(),
            SettingsTab::Performance => self
                .performance_settings_rows(cx)
                .unwrap_or_else(|| column().child(muted(tr!("正在加载设置…"), cx)))
                .into_any_element(),
            SettingsTab::Directories => self.directories_stage_body(cx).into_any_element(),
            SettingsTab::Controls => self.controls_page(px(560.), cx).into_any_element(),
            SettingsTab::Java => self.java_stage_panel(cx).into_any_element(),
            SettingsTab::Appearance => self.appearance_stage_body(window, cx).into_any_element(),
            SettingsTab::About => self.about_stage_body(cx).into_any_element(),
        };

        let scroll = if self.settings_tab == SettingsTab::Java {
            &self.java_settings.scroll
        } else {
            &self.settings_scroll
        };

        stage_panel(cx)
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(header)
            .child(
                div()
                    .id("settings-stage-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(scroll)
                    .px(units(PANEL_PAD))
                    .pb(units(20.))
                    .child(body),
            )
    }

    fn about_stage_body(&self, cx: &Context<Self>) -> Div {
        let body = column()
            .w_full()
            .gap(SPACE_S4)
            .child(self.update_stage_body(cx));

        #[cfg(any(windows, target_os = "linux"))]
        {
            body.child(
                div()
                    .w_full()
                    .pt(SPACE_S4)
                    .relative()
                    .child(crate::design_system::Divider::Top)
                    .child(self.file_association_stage_body(cx)),
            )
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        {
            body
        }
    }

    fn general_summary(&self) -> String {
        let saved = &self.game_settings.saved;
        let language = match saved.language {
            crate::i18n::LanguagePreference::Auto => tr!("自动"),
            crate::i18n::LanguagePreference::Chinese => "简体中文",
            crate::i18n::LanguagePreference::English => "English",
        };
        let source = GameDownloadSource::OPTIONS
            .into_iter()
            .find(|(option, _)| *option == saved.download_source)
            .map(|(_, label)| tr!(label))
            .unwrap_or_else(|| tr!("官方源"));

        format!("{language} · {source}")
    }

    fn performance_summary(&self) -> String {
        let game = &self.game_settings.saved.game;
        let memory = match game.memory.mode {
            MemoryMode::Auto => tr!("自动内存").to_owned(),
            MemoryMode::Manual => format_memory_mib(game.memory.limit_mib),
        };
        let priority = Priority::OPTIONS
            .into_iter()
            .find(|(option, _)| *option == game.priority)
            .map(|(_, label)| tr!(label))
            .unwrap_or_else(|| tr!("正常"));

        format!("{memory} · {}{priority}", tr!("优先级"))
    }

    fn directories_summary(&self) -> String {
        let state = &self.game_settings.directories;
        if state.working {
            return tr!("正在检查…").to_owned();
        }

        if let Some(summary) = &state.result {
            let total: u64 = summary.reports.iter().map(|(_, r)| r.usage.bytes).sum();
            return tr_format!("占用 {}", size(total));
        }

        tr!("游戏目录与缓存").to_owned()
    }

    fn java_summary(&self) -> String {
        if self.java_settings.activity().is_some() {
            return tr!("正在检查…").to_owned();
        }

        let available = self.java_settings.available_count();
        let mode = match &self.game_settings.saved.game.java {
            JavaChoice::Auto => tr!("自动选择"),
            JavaChoice::Major(_) | JavaChoice::Runtime(_) => tr!("指定版本"),
        };

        if available > 0 {
            tr_format!("{count} 个 · {mode}", count = available, mode = mode)
        } else {
            mode.to_owned()
        }
    }

    fn about_summary(&self) -> String {
        match &self.updates {
            updater::State::Checking => tr!("正在检查更新…").to_owned(),
            updater::State::Current => tr!("已是最新版本").to_owned(),
            updater::State::Available(release) => {
                tr_format!("发现新版本 {}", release.version)
            }
            updater::State::Failed(_) => tr!("检查更新失败").to_owned(),
            _ => format!("v{}", update::current_version()),
        }
    }
}

fn format_memory_mib(mib: u32) -> String {
    if mib >= 1024 && mib % 1024 == 0 {
        format!("{} GiB", mib / 1024)
    } else if mib >= 1024 {
        format!("{:.1} GiB", f64::from(mib) / 1024.0)
    } else {
        format!("{mib} MiB")
    }
}
