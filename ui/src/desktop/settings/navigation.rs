//! A responsive table of contents. The same tabs also populate the narrow-window menu.
use std::time::Instant;

use bamboo_core::update;
use gpui_kit::{
    Context, Div, FontWeight, IntoElement, ParentElement as _, Styled as _, Window, div, px,
};

use super::{SettingsTab, cards::Group, controls, search::Search, update as updater};
use crate::design_system::{
    Button, Continuous as _, Curve, IconName, NavigationMarker, palette, sized_icon, tokens::*,
};
use crate::desktop::{
    app_shell::AppShell,
    instances::storage::size,
    staging::{field_face, line_width, stage_panel, subtle_material, units},
    widgets::{column, menu, row},
};
use crate::minecraft::settings::{GameDownloadSource, JavaChoice, MemoryMode, Priority};

fn touch_row_height(room: f32, count: usize, scale: f32) -> f32 {
    // The outline is in pixels, while the padding and rows follow the UI scale.
    let inset = logical::SPACE_S1 + f32::from(STROKE_DIVIDER) / scale;
    ((room - 2. * inset) / count.max(1) as f32)
        .clamp(f32::from(BUTTON_MEDIUM), logical::METRIC_SETTINGS_NAV_MAX)
}

pub(in crate::desktop) struct SettingsNav {
    marker: NavigationMarker,
    pub(in crate::desktop) search: Search,
    target: Option<(Group, Instant)>,
    pub(super) field: Option<&'static str>,
}

impl SettingsNav {
    pub(in crate::desktop) fn new(window: &mut Window, cx: &mut Context<AppShell>) -> Self {
        Self {
            marker: NavigationMarker::default(),
            search: Search::new(window, cx),
            target: None,
            field: None,
        }
    }

    pub(in crate::desktop) fn reveal(&mut self, group: Group) {
        self.target = Some((group, Instant::now()));
        self.field = None;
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

impl SettingsTab {
    pub(super) fn visible() -> impl Iterator<Item = Self> {
        [
            Self::General,
            Self::Performance,
            Self::Directories,
            Self::Controls,
            Self::Java,
            Self::Appearance,
            Self::About,
        ]
        .into_iter()
        .filter(|tab| *tab != Self::Controls || controls::show_controls_tab())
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
    fn settings_summary(&self, tab: SettingsTab) -> String {
        match tab {
            SettingsTab::General => self.general_summary(),
            SettingsTab::Performance => self.performance_summary(),
            SettingsTab::Directories => self.directories_summary(),
            #[cfg(target_os = "android")]
            SettingsTab::Controls => self.controls.layout_name().to_owned(),
            #[cfg(not(target_os = "android"))]
            SettingsTab::Controls => tr!("触控布局与手势").to_owned(),
            SettingsTab::Java => self.java_summary(),
            SettingsTab::Appearance => self.appearance.theme_summary(),
            SettingsTab::About => self.about_summary(),
        }
    }

    pub(super) fn settings_picker(&self, cx: &Context<Self>) -> impl IntoElement {
        let selected = self.settings_tab;
        let face = field_face("settings-category", selected.title(), false, false, cx);
        let owner = cx.weak_entity();

        menu::dropdown(
            "settings-categories",
            face,
            tr!("设置").to_owned(),
            move |popup, cx| {
                SettingsTab::visible()
                    .enumerate()
                    .map(|(index, tab)| {
                        let view = owner.clone();
                        menu::option(
                            index,
                            tab.title(),
                            tab == selected,
                            popup.clone(),
                            cx,
                            move |w, cx| {
                                let _ = view.update(cx, |view, cx| {
                                    view.clear_settings_search(w, cx);
                                    if view.settings_tab != tab {
                                        view.select_settings_tab(tab, w, cx);
                                    }
                                });
                            },
                        )
                    })
                    .collect()
            },
        )
    }

    pub(super) fn settings_nav_card(
        &self,
        width: f32,
        room: f32,
        roomy: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let c = palette(cx);
        let phone = cfg!(target_os = "android");
        let (pad, height, gap, margin, indent) = if phone {
            // Every category stays in view. A summary joins it when the rail is tall enough.
            let count = SettingsTab::visible().count();
            let pad = logical::SPACE_S1;
            let height = touch_row_height(room, count, self.appearance.ui_scale());
            if width < 156. {
                (pad, height, 0., 7., 6.)
            } else {
                (pad, height, 0., 10., 8.)
            }
        } else if roomy {
            (9., 56., 4., 14., 12.)
        } else {
            (6., 38., 4., 14., 12.)
        };
        let roomy = roomy && (!phone || height >= f32::from(BUTTON_LARGE));
        let step = height + gap;
        let top = |i: usize| pad + i as f32 * step;
        let goal = SettingsTab::visible()
            .position(|tab| tab == self.settings_tab)
            .map(|index| [top(index), height]);
        let inset = units(pad).to_pixels(window.rem_size());
        let frame = self.settings_nav.marker.frame(goal, inset, window, cx);
        let marker = div()
            .absolute()
            .left(units(pad))
            .right(units(pad))
            .top(units(frame.left))
            .h(units(frame.width))
            .bg(c.text)
            .g2(Curve::Control);

        let icon_size = if phone { px(15.) } else { ICON_SMALL };
        let label_width = width - 2. * (pad + margin) - indent - f32::from(icon_size);
        let items = SettingsTab::visible().enumerate().map(|(index, tab)| {
            let active = self.settings_tab == tab;
            let start = (frame.left - top(index)).clamp(0., height);
            let end = (frame.left + frame.width - top(index)).clamp(0., height);
            let title = tab.title();
            let title_size = f32::from(TEXT_ACTION.size);
            let title_size = if phone {
                let measured = line_width(title, TEXT_ACTION.size, &window.text_style(), window);
                title_size * (label_width / measured.max(1.)).clamp(0.86, 1.)
            } else {
                title_size
            };
            let summary = (roomy || phone).then(|| self.settings_summary(tab));
            let subtitle = summary.as_deref().filter(|_| roomy).map(|label| {
                if line_width(label, TEXT_CAPTION.size, &window.text_style(), window) > label_width
                    && let Some((first, _)) = label.split_once(" · ")
                {
                    return first.to_owned();
                }
                label.to_owned()
            });
            let aria = summary
                .as_ref()
                .map_or_else(|| title.to_owned(), |detail| format!("{title} · {detail}"));

            Button::animated(("settings-nav-item", index), aria, 180, move |f| {
                let content = |covered: bool| {
                    let hover = if end > start { 0. } else { f.hover };
                    let ink = if covered { c.canvas } else { c.text };
                    let muted = if covered {
                        ink.opacity(0.78)
                    } else {
                        c.text_muted
                    };
                    let captions = column()
                        .flex_1()
                        .min_w_0()
                        .gap(ui_length(SPACE_MICRO))
                        .child(
                            div()
                                .truncate()
                                .text_size(units(title_size))
                                .line_height(ui_length(TEXT_ACTION.line_height))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(ink)
                                .child(title),
                        )
                        .children(subtitle.as_ref().map(|label| {
                            div()
                                .truncate()
                                .text_size(ui_length(TEXT_CAPTION.size))
                                .line_height(ui_length(TEXT_CAPTION.line_height))
                                .text_color(muted)
                                .child(label.clone())
                        }));

                    row()
                        .relative()
                        .top(px(f.depth))
                        .w_full()
                        .h(units(height))
                        .flex_none()
                        .px(units(margin))
                        .gap(units(indent))
                        .bg(c.surface_hover.opacity(hover))
                        .g2(Curve::Control)
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_color(ink)
                                .child(sized_icon(tab.icon(), icon_size)),
                        )
                        .child(captions)
                };
                if start == end || end - start == height {
                    return content(start != end);
                }

                // Keep the two text colors clipped to the moving selection.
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
                    .h(units(height))
                    .child(slice(start, end, true))
                    .children((start > 0.).then(|| slice(0., start, false)))
                    .children((end < height).then(|| slice(end, height, false)))
            })
            .full_width()
            .selected_in_content(active)
            .on_click(cx.listener(move |view, _, window, cx| {
                view.clear_settings_search(window, cx);
                if view.settings_tab != tab {
                    view.select_settings_tab(tab, window, cx);
                }
            }))
        });

        // An occluding card would hide the phone's scroll view from touches on it.
        // The rail around both already blocks the scene behind.
        let fill = c
            .surface
            .opacity(self.appearance.workspace_surface_opacity());
        let card = if phone {
            subtle_material(div().flex_none(), fill, 1., c)
        } else {
            stage_panel(cx).bg(fill)
        };

        card.w_full()
            .relative()
            .flex()
            .flex_col()
            .p(units(pad))
            .gap(units(gap))
            .child(marker)
            .children(items)
    }

    fn general_summary(&self) -> String {
        let saved = &self.game_settings.saved;
        let language = match saved.language {
            crate::i18n::LanguagePreference::Auto => tr!("跟随系统"),
            crate::i18n::LanguagePreference::Chinese => "简体中文",
            crate::i18n::LanguagePreference::English => "English",
        };
        let source = GameDownloadSource::OPTIONS
            .into_iter()
            .find(|(option, _)| *option == saved.download_source)
            .map(|(_, label)| tr!(label))
            .unwrap_or_else(|| tr!("官方源"));

        if cfg!(target_os = "android") {
            return format!("{language} · {source}");
        }

        tr_format!(
            "{language} · 下载源 {source}",
            language = language,
            source = source
        )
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

        tr_format!(
            "{memory} · 优先级{priority}",
            memory = memory,
            priority = priority
        )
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
    if mib >= 1024 {
        super::game::gib(mib)
    } else {
        format!("{mib} MiB")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seven_touch_rows_fit_inside_the_rail_including_both_strokes() {
        for scale in [0.8, SHORT_LANDSCAPE_DENSITY, 1., 1.25] {
            let room = 300.;
            let height = touch_row_height(room, 7, scale);
            let body = (7. * height + 2. * logical::SPACE_S1) * scale;
            let total = body + 2. * f32::from(STROKE_DIVIDER);
            assert!((room * scale - total).abs() < 0.01);
            assert!(height >= f32::from(BUTTON_MEDIUM));
        }
    }
}
