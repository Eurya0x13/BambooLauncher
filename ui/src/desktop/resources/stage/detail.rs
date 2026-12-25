//! A row expands into quick picks or a two-column browser for every release.
use super::super::install::InstallIssue;
use super::*;
use crate::design_system::{PickerBar, list_scrollbar};
use crate::desktop::staging::line_width;
use gpui_kit::{ScrollStrategy, UniformListScrollHandle, uniform_list};

struct Group<'a> {
    game: &'a str,
    files: Vec<usize>,
    preferred: usize,
}

/// Both feeds already put compatible, stable builds first. Preserve their order within each group.
fn groups<'a>(lines: &[Line<'a>], curse: bool, filter: Option<&str>) -> Vec<Group<'a>> {
    let mut result = Vec::<Group>::new();
    let mut positions = std::collections::HashMap::new();
    for (index, line) in lines.iter().enumerate() {
        let games = line
            .games
            .iter()
            .map(String::as_str)
            .filter(|game| !game.is_empty() && (!curse || is_game(game)))
            .filter(|game| filter.is_none_or(|selected| selected == *game));
        let mut add = |game| {
            let pos = *positions.entry(game).or_insert_with(|| {
                result.push(Group {
                    game,
                    files: Vec::new(),
                    preferred: index,
                });
                result.len() - 1
            });
            let group = &mut result[pos];
            if group.files.last() != Some(&index) {
                group.files.push(index);
            }
            if line.usable && !lines[group.preferred].usable {
                group.preferred = index;
            }
        };
        let mut games = games.peekable();
        if games.peek().is_none() {
            add("");
        } else {
            games.for_each(add);
        }
    }
    result.sort_by_cached_key(|g| std::cmp::Reverse(version_order(g.game)));
    result
}

/// Only the shortcuts prioritize stable builds. Keep the full browser in Minecraft order.
fn prioritize_picks(groups: &mut [Group], lines: &[Line]) {
    let first = lines.iter().position(|line| line.usable);
    groups.sort_by_key(|group| {
        let line = &lines[group.preferred];
        (
            !line.usable,
            line.channel.is_some(),
            Some(group.preferred) != first,
        )
    });
}

/// Browsing a different group must not silently change the file that will be installed.
fn active_group(
    groups: &[Group],
    current: Option<usize>,
    game: Option<&str>,
    expanded: bool,
) -> usize {
    let contains = |g: &Group| current.is_some_and(|i| g.files.contains(&i));
    groups
        .iter()
        .position(|g| game == Some(g.game) && (expanded || contains(g)))
        .or_else(|| groups.iter().position(contains))
        .unwrap_or(0)
}

#[derive(Clone, Copy)]
struct Metrics {
    width: f32,
    picker: f32,
    gap: f32,
    action: f32,
    extra: f32,
}

fn disclosure_height() -> f32 {
    let gap = f32::from(SPACE_S1);
    f32::from(BUTTON_SMALL) + gap
}
const STACK_ACTION_BELOW: f32 = BREAKPOINT_STACK_ACTION;
const RELEASE_CURVE: Curve = Curve::Panel;

fn release_columns(width: f32) -> usize {
    let minimum = ((width + 8.) / 128.).floor().clamp(1., 3.);
    (width / 168.).floor().clamp(minimum, 5.) as usize
}

impl Metrics {
    fn height(self) -> f32 {
        disclosure_height() + self.picker + self.gap + self.action + self.extra
    }

    fn columns(self) -> usize {
        release_columns(self.width)
    }

    fn card_width(self) -> f32 {
        let n = self.columns() as f32;
        (self.width - 8. * (n - 1.)) / n
    }

    fn inset(self) -> f32 {
        if self.width < 800. { 10. } else { 14. }
    }

    fn loading(self, cx: &App) -> Div {
        let colors = palette(cx);
        let fit = |width: f32, fraction| width.min(self.width * fraction);
        let bar = |width, height| {
            div()
                .w(units(width))
                .h(units(height))
                .bg(colors.text.opacity(0.115))
                .g2(Curve::Chip)
        };
        let cards = row()
            .w_full()
            .gap(ui_length(SPACE_S2))
            .h(units(self.picker))
            .children((0..self.columns()).map(|i| {
                let width = self.card_width();
                let title = [0.31, 0.4, 0.34, 0.38, 0.33][i];
                column()
                    .w(units(width))
                    .h_full()
                    .px(units(self.inset()))
                    .gap(ui_length(SPACE_TIGHT))
                    .justify_center()
                    .bg(colors.surface)
                    .g2(RELEASE_CURVE)
                    .child(bar(width * title, 14.))
                    .child(bar(width * 0.6, 10.))
                    .child(bar(68., 10.))
            }));
        let content = column()
            .w_full()
            .gap_0()
            .child(
                row()
                    .w_full()
                    .h(units(disclosure_height() - 8.))
                    .mb(ui_length(SPACE_S2))
                    .justify_between()
                    .child(bar(fit(178., 0.56), 14.))
                    .child(bar(fit(104., 0.4), 12.)),
            )
            .child(cards)
            .children((self.extra > 0.).then(|| {
                row()
                    .h(units(self.extra))
                    .child(bar(self.width * 0.54, 12.))
            }))
            .child(
                row()
                    .w_full()
                    .mt(units(self.gap))
                    .h(units(self.action))
                    .justify_between()
                    .child(
                        column()
                            .gap(ui_length(SPACE_S2))
                            .child(bar(fit(184., 0.47), 13.))
                            .child(bar(self.width.min(700.) * 0.47, 10.)),
                    )
                    .child(
                        div()
                            .w(units(fit(159., 0.45)))
                            .h_full()
                            .bg(colors.accent.opacity(0.13))
                            .g2(Curve::Control),
                    ),
            );
        div().w_full().h(units(self.height())).child(
            div()
                .id("release-loading")
                .role(Role::Status)
                .aria_label(tr!("正在读取可用版本…"))
                .child(skeleton::pulse("release-picker-pulse", content, cx)),
        )
    }
}

// Keep a single picker rhythm across input devices. The whole row is a touch target.
fn option_metrics() -> (Pixels, Pixels, Pixels) {
    (PickerBar::height(), BUTTON_MEDIUM, SPACE_S1)
}

// Leave part of the outer results reachable even when both columns own their wheel input.
fn expanded_height(viewport: f32, narrow: bool) -> f32 {
    let rows = if narrow { 4. } else { 5. };
    let available = if viewport > 0. {
        viewport - 80.
    } else {
        f32::MAX
    };
    let (step, _, inset) = option_metrics();
    let step = f32::from(step);
    let padding = 2. * f32::from(inset);
    let count = ((available - padding) / step).floor().clamp(2., rows);
    count * step + padding
}

impl AppShell {
    fn release_metrics(&self, layout: ListLayout) -> Metrics {
        let width = layout.inner;
        let small = width < 800.;
        let expanded = self.resources.picker.expanded;
        let picker = match (small, expanded) {
            (true, false) => 70.,
            (false, false) => 78.,
            (_, true) => expanded_height(layout.viewport, small),
        };
        Metrics {
            width,
            picker,
            gap: if small { 12. } else { 16. },
            action: if width < STACK_ACTION_BELOW {
                88.
            } else if small {
                44.
            } else {
                48.
            },
            extra: match self.resources.kind {
                ResourceKind::Data => 76.,
                ResourceKind::Shader => 24.,
                _ => 0.,
            },
        }
    }

    pub(in crate::desktop::resources) fn resource_detail_height(&self, layout: ListLayout) -> f32 {
        let state = &self.resources;
        fn reserve_cards<T>(releases: &Remote<Vec<T>>) -> bool {
            releases.pending() || matches!(releases,Remote::Ready(list) if !list.is_empty())
        }

        let reserve = match state.source() {
            ResourceSource::Modrinth => reserve_cards(&state.remote.versions),
            ResourceSource::CurseForge => reserve_cards(&state.curseforge.versions),
        };
        if reserve {
            self.release_metrics(layout).height()
        } else {
            64.
        }
    }

    pub(in crate::desktop::resources) fn resource_detail_panel(
        &self,
        layout: ListLayout,
        cx: &Context<Self>,
    ) -> Div {
        let state = &self.resources;
        let c = palette(cx);
        let metrics = self.release_metrics(layout);
        let Some(sheet) = self.resource_sheet(cx) else {
            return metrics.loading(cx);
        };
        let label = state.kind.label();
        let lines = match &sheet.releases {
            Remote::Loading | Remote::Idle => return metrics.loading(cx),
            Remote::Failed(error) => {
                let message = tr_format!("读取{label}版本失败", label = label);
                let retry = Button::new("retry-resource-versions", tr!("重试")).tile();

                return row()
                    .w_full()
                    .h(ui_length(METRIC_RESOURCE_ROW))
                    .child(
                        column()
                            .flex_1()
                            .gap_0()
                            .child(status(message, StatusTone::Danger, cx))
                            .child(caption(
                                "release-error",
                                error.clone(),
                                StatusTone::Neutral,
                                cx,
                            )),
                    )
                    .child(retry.on_click(cx.listener(|view, _, window, cx| {
                        view.retry_resource_versions(window, cx)
                    })));
            }
            Remote::Ready(lines) if lines.is_empty() => {
                let text = tr_format!("这个{label}没有匹配当前筛选的可安装版本。", label = label);
                return row()
                    .w_full()
                    .h(ui_length(METRIC_RESOURCE_ROW))
                    .child(muted(text, cx));
            }
            Remote::Ready(lines) => lines,
        };
        let filter = state.search_game(&self.library, cx);
        let mut groups = groups(
            lines,
            state.source() == ResourceSource::CurseForge,
            filter.as_deref(),
        );
        let current = sheet
            .picked
            .as_ref()
            .and_then(|p| lines.iter().position(|l| l.id == p.id));
        let expanded = state.picker.expanded;
        let remembered = state.picker.game.as_deref();
        let full_active = active_group(&groups, current, remembered, expanded);
        let active = if expanded {
            full_active
        } else {
            prioritize_picks(&mut groups, lines);
            active_group(&groups, current, remembered, false)
        };
        let group = &groups[active];
        let by_game = groups.len() > 1;
        let game = group.game.to_owned();
        let title = if expanded || group.game.is_empty() && !by_game {
            tr!("全部版本").to_owned()
        } else if by_game {
            tr!("想在哪个 Minecraft 版本玩？").to_owned()
        } else {
            tr_format!("适合 Minecraft {game} 的版本", game = group.game)
        };
        let toggle = if expanded {
            tr!("收起").to_owned()
        } else {
            tr_format!("全部 {count} 个版本", count = lines.len())
        };
        let file = current
            .and_then(|i| group.files.iter().position(|&j| i == j))
            .unwrap_or(0);
        let heading_height = BUTTON_SMALL;
        let button = Button::animated("all-releases", toggle.clone(), 160, move |f| {
            row()
                .flex_none()
                .whitespace_nowrap()
                .gap(ui_length(SPACE_S1))
                .h(ui_length(heading_height))
                .px(ui_length(SPACE_S2))
                .bg(stage_hover(c, f.hover.max(f.tint)))
                .g2(Curve::Control)
                .text_size(ui_length(TEXT_BODY.size))
                .text_color(c.accent)
                .child(toggle)
                .child(crate::desktop::widgets::menu::Arrow {
                    id: "release-disclosure-arrow",
                    open: expanded,
                    size: ICON_INLINE,
                    scale: f.icon_scale(),
                })
        })
        .size(ControlSize::Small)
        .focus_curve(Curve::Control)
        .on_click(cx.listener(move |view, _, _, cx| {
            let picker = &mut view.resources.picker;
            picker.expanded = !expanded;
            if !expanded {
                picker.game = Some(game.clone());
                picker
                    .games_scroll
                    .scroll_to_item(full_active, ScrollStrategy::Center);
                picker
                    .files_scroll
                    .scroll_to_item(file, ScrollStrategy::Center);
            }
            cx.notify();
        }));
        let choices = if expanded {
            self.full_releases(lines, &groups, active, current, metrics, cx)
        } else {
            self.quick_releases(lines, &groups, active, current, metrics, cx)
        };
        let follow = |key: &'static str, row: Div| {
            if layout.viewport < layout.height() {
                return super::compact::ReleaseRow {
                    key,
                    row,
                    scroll: state.results_scroll.clone(),
                }
                .into_any_element();
            }
            row.into_any_element()
        };

        column()
            .w_full()
            .gap_0()
            .h(units(metrics.height()))
            .child(follow(
                "release-disclosure-row",
                row()
                    .w_full()
                    .h(ui_length(heading_height))
                    .mb(ui_length(SPACE_S1))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(ui_length(TEXT_BODY.size))
                            .child(title),
                    )
                    .child(button),
            ))
            .child(follow("release-picker-row", choices))
            .children((state.kind == ResourceKind::Data).then(|| {
                let field = select_field_on(
                    "resource-world",
                    tr!("目标存档"),
                    tr!("选择存档"),
                    &state.world,
                    c.surface_raised,
                    cx,
                );
                follow(
                    "release-world-row",
                    div()
                        .h(units(metrics.extra))
                        .pt(ui_length(SPACE_TIGHT))
                        .child(field),
                )
            }))
            .children((state.kind == ResourceKind::Shader).then(|| {
                let mut info = Vec::new();
                if let Some(p) = &sheet.picked {
                    if let Some(shader) = &p.shader {
                        info.push(shader.as_str());
                    }
                    if let Some(hint) = p.hint {
                        info.push(hint);
                    }
                }
                div()
                    .h(units(metrics.extra))
                    .pt(ui_length(SPACE_S1))
                    .child(caption(
                        "shader-details",
                        info.join(" - "),
                        StatusTone::Neutral,
                        cx,
                    ))
            }))
            .children(current.is_none().then(|| {
                row()
                    .h(units(metrics.action))
                    .mt(units(metrics.gap))
                    .child(muted(tr!("请选择版本"), cx))
            }))
            .children(current.and_then(|i| {
                sheet.picked.as_ref().map(|picked| {
                    follow(
                        "release-action-row",
                        self.release_footer(&sheet, picked, &lines[i], metrics, cx),
                    )
                })
            }))
    }

    fn quick_releases(
        &self,
        lines: &[Line],
        groups: &[Group],
        active: usize,
        current: Option<usize>,
        m: Metrics,
        cx: &Context<Self>,
    ) -> Div {
        let columns = m.columns();
        let width = m.card_width();
        let by_game = groups.len() > 1;
        let group = &groups[active];
        let count = if by_game {
            groups.len()
        } else {
            group.files.len()
        };
        let selected = if by_game {
            current.map(|_| active)
        } else {
            current.and_then(|i| group.files.iter().position(|&j| j == i))
        };
        let c = palette(cx);
        let label = self.resources.kind.label();
        row()
            .gap(ui_length(SPACE_S2))
            .w_full()
            .h(units(m.picker))
            .children(quick_slots(count, columns, selected).map(|slot| {
                let g = if by_game { &groups[slot] } else { group };
                let on = selected == Some(slot);
                let index = if !by_game {
                    g.files[slot]
                } else if on {
                    current.unwrap_or(g.preferred)
                } else {
                    g.preferred
                };
                let line = &lines[index];
                let game = game_label(g.game);
                let (title, subtitle) = if by_game {
                    (game.to_owned(), format!("{label} {}", line.name))
                } else {
                    (line.name.to_owned(), format!("Minecraft {game}"))
                };
                let channel = line.channel;
                let date = day(line.date);
                let description = match channel {
                    Some(tag) => format!("{title} - {tag} - {subtitle} - {date}"),
                    None => format!("{title} - {subtitle} - {date}"),
                };
                let id = format!("release-card-{}-{}", g.game, line.id);
                let game = g.game.to_owned();
                let value = line.id.to_string();
                let card = Button::animated(id, description.clone(), 220, move |f| {
                    let strength = if on { 0.5 } else { 1. };
                    let fill = c.surface.blend(c.surface_hover.opacity(f.tint * strength));
                    let ink = if on {
                        c.accent
                    } else {
                        c.text.blend(c.accent.opacity(f.hover))
                    };
                    column()
                        .relative()
                        .top(units(f.depth))
                        .w_full()
                        .h(units(m.picker))
                        .gap_0()
                        .justify_center()
                        .px(units(m.inset()))
                        .bg(fill)
                        .g2(RELEASE_CURVE)
                        .text_color(c.text_muted)
                        .text_size(ui_length(TEXT_CAPTION.size))
                        .line_height(ui_length(TEXT_CAPTION.line_height))
                        .child(
                            row()
                                .gap(ui_length(SPACE_S1))
                                .h(ui_length(TEXT_H3.line_height))
                                .min_w_0()
                                .child(
                                    div()
                                        .truncate()
                                        .min_w_0()
                                        .text_color(ink)
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_size(ui_length(TEXT_CARD_TITLE.size))
                                        .line_height(ui_length(TEXT_H3.line_height))
                                        .child(title),
                                )
                                .children(channel.map(|tag| {
                                    div()
                                        .flex_shrink_0()
                                        .px(ui_length(SPACE_S1))
                                        .text_color(c.warning)
                                        .bg(c.warning.opacity(0.12))
                                        .g2(Curve::Chip)
                                        .text_size(ui_length(TEXT_MICRO.size))
                                        .line_height(ui_length(TEXT_CAPTION.line_height))
                                        .child(tag)
                                }))
                                .children(on.then(|| div().flex_1()))
                                .children(on.then(|| {
                                    div()
                                        .size(ui_length(ICON_INLINE))
                                        .flex_shrink_0()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .bg(c.accent)
                                        .g2(Curve::Thumb)
                                        .text_color(c.on_accent)
                                        .child(sized_icon(IconName::Check, ICON_COMPACT))
                                })),
                        )
                        .child(div().truncate().child(subtitle))
                        .child(div().truncate().child(date))
                })
                .full_width()
                .focus_inside(RELEASE_CURVE)
                .selected_in_content(on)
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.choose_resource_version(&game, &value, window, cx)
                }));
                div()
                    .id(("release-tile", slot))
                    .w(units(width))
                    .min_w_0()
                    .tooltip(move |w, cx| Tooltip::new(description.clone()).build(w, cx))
                    .child(card)
            }))
    }

    fn full_releases(
        &self,
        lines: &[Line],
        groups: &[Group],
        active: usize,
        current: Option<usize>,
        m: Metrics,
        cx: &Context<Self>,
    ) -> Div {
        let picker = &self.resources.picker;
        let c = palette(cx);
        let games = groups
            .iter()
            .enumerate()
            .map(|(i, g)| OptionRow {
                game: g.game.to_owned(),
                id: None,
                title: game_label(g.game).to_owned(),
                meta: tr_format!("{count} 个", count = g.files.len()),
                selected: i == active,
            })
            .collect();
        let group = &groups[active];
        let builds = group
            .files
            .iter()
            .map(|&i| {
                let line = &lines[i];
                let title = match line.channel {
                    Some(tag)
                        if !line
                            .name
                            .to_ascii_lowercase()
                            .contains(&tag.to_ascii_lowercase()) =>
                    {
                        format!("{tag} - {}", line.name)
                    }
                    _ => line.name.to_owned(),
                };
                OptionRow {
                    game: group.game.to_owned(),
                    id: Some(line.id.to_string()),
                    title,
                    meta: day(line.date),
                    selected: current == Some(i),
                }
            })
            .collect();
        row()
            .gap_0()
            .w_full()
            .h(units(m.picker))
            .bg(c.surface)
            .g2(Curve::Panel)
            .overflow_hidden()
            .child(
                option_list(
                    "game-groups",
                    None,
                    games,
                    &picker.games_scroll,
                    &self.resources,
                    cx,
                )
                .w(units((m.width * 0.4).clamp(92., 164.)))
                .border_r(STROKE_DIVIDER)
                .border_color(c.border),
            )
            .child(
                option_list(
                    "game-files",
                    Some(active),
                    builds,
                    &picker.files_scroll,
                    &self.resources,
                    cx,
                )
                .flex_1(),
            )
    }

    fn choose_resource_version(
        &mut self,
        game: &str,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.resources.picker.game = Some(game.to_owned());
        self.resources.release.update(cx, |field, cx| {
            field.set_selected_value(&Some(id.to_owned()), window, cx);
        });
        cx.notify();
    }

    fn release_footer(
        &self,
        sheet: &Sheet,
        picked: &Picked,
        line: &Line,
        m: Metrics,
        cx: &Context<Self>,
    ) -> Div {
        let c = palette(cx);
        let issue = picked.issue.as_ref();
        let installed = matches!(issue, Some(InstallIssue::ProjectInstalled));
        let job = picked.job.or_else(|| {
            matches!(issue, Some(InstallIssue::Busy))
                .then(|| self.resources.target_id(cx))
                .flatten()
        });
        let feedback = job.and_then(|id| self.download_feedback(id).map(|f| (id, f)));
        let heading = format!("{} · {}", line.name, picked.compatibility);
        let mut meta = Vec::new();
        if !sheet.author.is_empty() {
            meta.push(tr_format!("来自 {author}", author = sheet.author));
        }
        if !sheet.tags.is_empty() {
            meta.push(sheet.tags.join(tr!("、")));
        }
        meta.push(day(line.date));
        if let Some(size) = picked.size {
            meta.push(format!("{:.1} MiB", size as f64 / 1_048_576.));
        }
        meta.push(sheet.source.to_owned());
        let (message, tone, button) = if let Some((id, (text, tone, fraction))) = feedback {
            let label = if matches!(tone, StatusTone::Danger) {
                tr!("查看错误")
            } else {
                tr!("查看进度")
            };
            let text = match fraction {
                Some(f) => format!("{text} - {:.0}%", f * 100.),
                None => text,
            };
            let button = Button::new("resource-download-status", label)
                .tile()
                .variant(ButtonVariant::Primary);
            let button = button.on_click(
                cx.listener(move |view, _, window, cx| view.open_download(id, window, cx)),
            );
            (text, tone, button)
        } else {
            let download =
                self.resources.kind == ResourceKind::Data && self.resources.world_id(cx).is_none();
            let label = match (installed, download) {
                (true, true) => tr!("已下载"),
                (true, false) => tr!("已安装"),
                (false, true) => tr!("下载到实例"),
                (false, false) => self.resources.kind.install_action(),
            };
            let (text, tone) = match issue {
                Some(i) if installed => (i.message(), StatusTone::Success),
                Some(i) => (i.message(), StatusTone::Warning),
                None => (meta.join(" · "), StatusTone::Neutral),
            };
            let ready = issue.is_none();
            let glyph = if installed {
                IconName::Check
            } else {
                IconName::Plus
            };
            // The stacked footer includes the summary in m.action. Only size the button itself.
            let height = px(m.action.min(48.));
            let curve = Curve::Control;
            let duration = 260;
            let button = Button::animated("resource-install", label, duration, move |f| {
                let (fill, ink) = if ready {
                    (
                        c.accent
                            .blend(c.accent_hover.opacity(f.hover))
                            .blend(c.accent_pressed.opacity(f.depth.clamp(0., 1.))),
                        c.on_accent,
                    )
                } else {
                    (c.surface_disabled, c.text_disabled)
                };
                row()
                    .relative()
                    .top(units(f.depth))
                    .gap(ui_length(SPACE_S2))
                    .justify_center()
                    .px(ui_length(SPACE_S4))
                    .h(ui_length(height))
                    .bg(fill)
                    .g2(curve)
                    .text_size(ui_length(TEXT_H3.size))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(ink)
                    .child(sized_icon(glyph, ICON_INLINE))
                    .child(label)
            })
            .focus_curve(curve)
            .state(ButtonState::disabled_if(!ready));
            let button =
                button.on_click(
                    cx.listener(|view, _, window, cx| match view.resources.source() {
                        ResourceSource::Modrinth => view.install_modrinth_selection(window, cx),
                        ResourceSource::CurseForge => view.install_curseforge_selection(window, cx),
                    }),
                );
            (text, tone, button)
        };
        let stacked = m.width < STACK_ACTION_BELOW;
        row()
            .w_full()
            .mt(units(m.gap))
            .h(units(m.action))
            .gap(ui_length(if stacked { SPACE_S1 } else { SPACE_S4 }))
            .when(stacked, |el| el.flex_col().items_start())
            .child(
                column()
                    .flex_1()
                    .when(stacked, |el| el.w_full())
                    .min_w_0()
                    .gap(ui_length(SPACE_MICRO))
                    .child(
                        div()
                            .id("release-summary")
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(ui_length(TEXT_ACTION.size))
                            .line_height(ui_length(TEXT_BODY.line_height))
                            .child(heading.clone())
                            .tooltip(move |w, cx| Tooltip::new(heading.clone()).build(w, cx)),
                    )
                    .child(caption("release-info", message, tone, cx)),
            )
            .child(div().flex_shrink_0().child(button))
    }

    fn retry_resource_versions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.resources.source() == ResourceSource::CurseForge {
            if let Some(id) = self.resources.curseforge.project {
                self.select_curseforge_project(id, true, window, cx);
            }
        } else if let Some(id) = self.resources.remote.project.clone() {
            self.select_modrinth_project(id, true, window, cx);
        }
    }
}

fn caption(id: &'static str, text: String, tone: StatusTone, cx: &App) -> impl IntoElement {
    div()
        .id(id)
        .truncate()
        .text_size(ui_length(TEXT_CAPTION.size))
        .line_height(ui_length(TEXT_CAPTION.line_height))
        .text_color(tone.color(palette(cx)))
        .child(text.clone())
        .tooltip(move |w, cx| Tooltip::new(text.clone()).build(w, cx))
}

fn game_label(game: &str) -> &str {
    if game.is_empty() {
        tr!("未知版本")
    } else {
        game
    }
}

fn quick_slots(
    count: usize,
    columns: usize,
    selected: Option<usize>,
) -> impl Iterator<Item = usize> {
    (0..count.min(columns)).map(move |slot| {
        if slot + 1 == columns {
            selected
                .filter(|&i| i >= columns && i < count)
                .unwrap_or(slot)
        } else {
            slot
        }
    })
}

struct OptionRow {
    game: String,
    id: Option<String>,
    title: String,
    meta: String,
    selected: bool,
}

// Animate the visible files together. Scrolling a new row into view must not restart the slide.
fn file_offset(group: usize, window: &mut Window, cx: &mut App) -> f32 {
    use crate::design_system::Slide;
    use std::cell::Cell;

    let state = window.use_keyed_state("release-file-slide", cx, |_, _| {
        Cell::new((group, None::<Slide>))
    });
    let state = state.read(cx);
    let (previous, mut slide) = state.get();
    let now = Instant::now();
    if cx.reduce_motion() {
        slide = None;
    } else if previous != group {
        let offset = if group > previous { 8. } else { -8. };
        slide = Some(Slide::start(slide, px(offset), now));
    }

    state.set((group, slide));
    if let Some(offset) = slide.and_then(|s| s.sample(now)) {
        window.request_animation_frame();
        return offset.into();
    }

    0.
}

fn option_list(
    id: &'static str,
    group: Option<usize>,
    rows: Vec<OptionRow>,
    scroll: &UniformListScrollHandle,
    resources: &ResourceBrowser,
    cx: &Context<AppShell>,
) -> gpui_kit::Stateful<Div> {
    let owner = cx.weak_entity();
    let c = palette(cx);
    let viewport = scroll.0.borrow().base_handle.clone();
    let bounds = viewport.clone();
    let outer_wheel = resources.wheel.clone();
    let track = Scrollbar::width();
    let (step, face, inset) = option_metrics();
    let title_size = f32::from(TEXT_ACTION.size);
    let list = uniform_list(id, rows.len(), move |range, window, cx| {
        let offset = group.map_or(0., |g| file_offset(g, window, cx));
        let width = bounds.bounds().size.width - track;
        let rem = window.rem_size();
        let scale = |v| units(v).to_pixels(rem);

        range
            .map(|i| {
                let item = &rows[i];
                let game = item.game.clone();
                let value = item.id.clone();
                let selected = item.selected;
                let title = item.title.clone();
                let meta = item.meta.clone();
                let action = owner.clone();
                let label = format!("{title} - {meta}");
                let mut style = window.text_style();
                if selected {
                    style.font_weight = FontWeight::SEMIBOLD;
                }
                // Padding, two gaps and the permanent check slot stay fixed during changes.
                let content = line_width(&title, scale(title_size), &style, window)
                    + line_width(&meta, scale(12.), &style, window);
                let truncated =
                    width > px(0.) && px(content) + scale(12. + 10. + 12. + 14.) > width;
                let stacked = truncated && width < scale(240.);

                let key = format!("{id}-{game}-{}", value.as_deref().unwrap_or_default());
                let key = gpui_kit::ElementId::from(key);
                let amount =
                    crate::design_system::selection_amount(key.clone(), selected, window, cx);
                let button = Button::animated(key, label.clone(), 160, move |f| {
                    let hover = stage_hover(c, f.hover * (1. - amount));
                    let fill = c
                        .surface
                        .blend(hover)
                        .blend(c.accent.opacity(0.16 * amount));
                    let ink = c.text.blend(c.accent.opacity(amount));
                    let check = div()
                        .size(ui_length(ICON_COMPACT))
                        .flex_shrink_0()
                        .children((amount > 0.).then(|| {
                            div()
                                .overflow_hidden()
                                .w(ui_length(ICON_COMPACT * amount))
                                .h(ui_length(ICON_COMPACT))
                                .child(
                                    div()
                                        .size(ui_length(ICON_COMPACT))
                                        .child(sized_icon(IconName::Check, ICON_COMPACT)),
                                )
                        }));

                    div()
                        .w_full()
                        .h(ui_length(face))
                        .bg(fill)
                        .g2(Curve::Control)
                        .child(
                            row()
                                .relative()
                                .top(units(offset))
                                .opacity((1. - offset.abs() * 0.05).clamp(0.5, 1.))
                                .h_full()
                                .pl(ui_length(if stacked { SPACE_S1 } else { SPACE_S3 }))
                                .pr(ui_length(if stacked { SPACE_S1 } else { SPACE_COMPACT }))
                                .w_full()
                                .gap(ui_length(SPACE_TIGHT))
                                .text_color(ink)
                                .when(selected, |r| r.font_weight(FontWeight::SEMIBOLD))
                                .child(if stacked {
                                    column()
                                        .min_w_0()
                                        .flex_1()
                                        .gap_0()
                                        .text_size(ui_length(TEXT_LABEL.size))
                                        .line_height(ui_length(TEXT_CAPTION.line_height))
                                        .child(div().truncate().child(title))
                                        .child(
                                            div()
                                                .truncate()
                                                .text_size(ui_length(TEXT_MICRO.size))
                                                .line_height(ui_length(TEXT_MICRO.line_height))
                                                .text_color(c.text_muted)
                                                .child(meta.clone()),
                                        )
                                } else {
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(units(title_size))
                                        .child(title)
                                })
                                .child(check)
                                .children((!stacked).then(|| {
                                    div()
                                        .flex_shrink_0()
                                        .text_size(ui_length(TEXT_CAPTION.size))
                                        .text_color(c.text_muted)
                                        .child(meta)
                                })),
                        )
                });
                let button = PickerBar::item(button)
                    .selected_in_content(selected)
                    .on_click(move |_, window, cx| {
                        let _ = action.update(cx, |v, cx| {
                            if let Some(value) = &value {
                                v.choose_resource_version(&game, value, window, cx);
                            } else if !selected {
                                let picker = &mut v.resources.picker;
                                picker.game = Some(game.clone());
                                picker.files_scroll.scroll_to_item(0, ScrollStrategy::Top);
                                cx.notify();
                            }
                        });
                    });
                div()
                    .id((id, i))
                    .h(ui_length(step))
                    .pr(track)
                    .child(button)
                    .when(truncated, |row| {
                        row.tooltip(move |w, cx| Tooltip::new(label.clone()).build(w, cx))
                    })
            })
            .collect()
    })
    .flex_1()
    .min_h_0();

    // Scope scrollbar state to this column. Rows reserve its full track even while hidden.
    list_scrollbar(list, scroll)
        .id(id)
        .h_full()
        .px(ui_length(SPACE_S2))
        .py(ui_length(inset))
        // After the list scrolls, shield the whole column including its gutters and
        // both scroll limits. A column that fits still lets the results scroll.
        .on_scroll(move |_, _, cx| {
            if viewport.max_offset().y > px(0.) {
                outer_wheel.set(None);
                cx.stop_propagation();
            }
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcuts_keep_the_selected_release_and_fit_the_available_width() {
        for width in 180..=1240 {
            let columns = release_columns(width as f32);
            assert!((1..=5).contains(&columns));
            assert!(width >= columns * 120 + (columns - 1) * 8);
            assert!(quick_slots(20, columns, Some(13)).any(|slot| slot == 13));
        }
        assert_eq!(release_columns(220.), 1);
        assert_eq!(release_columns(280.), 2);
        assert_eq!(release_columns(430.), 3);
        assert_eq!(release_columns(700.), 4);
        assert_eq!(release_columns(900.), 5);
    }

    #[test]
    fn short_viewports_leave_space_to_scroll_the_outer_results() {
        let (step, padding) = (46., 8.);
        assert_eq!(expanded_height(0., false), 5. * step + padding);
        assert_eq!(expanded_height(600., true), 4. * step + padding);
        for height in 184..430 {
            let panel = expanded_height(height as f32, false);
            assert!(panel + 80. <= height as f32);
            assert!(panel >= 2. * step + padding);
            assert_eq!((panel - padding) % step, 0.);
        }
    }

    fn line(games: &[String], usable: bool) -> Line<'_> {
        Line {
            id: "file".into(),
            name: "v1",
            games,
            date: "",
            channel: None,
            usable,
        }
    }

    #[test]
    fn multi_game_files_are_reachable_once_per_group_and_keep_the_first_usable_build() {
        let a = ["1.9", "1.21", "1.9", "Forge"].map(String::from);
        let b = ["1.21", "1.20.1", "Client"].map(String::from);
        let unknown = ["NeoForge", "Server"].map(String::from);
        let files = [
            line(&a, false),
            line(&b, true),
            line(&b, true),
            line(&unknown, true),
        ];
        let choices = groups(&files, true, None);
        assert_eq!(
            choices.iter().map(|g| g.game).collect::<Vec<_>>(),
            ["1.21", "1.20.1", "1.9", ""]
        );
        assert_eq!(choices[0].files, [0, 1, 2]);
        assert_eq!(choices[0].preferred, 1);
        assert_eq!(choices[2].files, [0]);
        assert_eq!(choices[3].files, [3]);
    }

    #[test]
    fn a_game_filter_shows_builds_and_browsing_does_not_change_the_installed_file() {
        let a = ["1.20.1", "1.21"].map(String::from);
        let b = ["1.21"].map(String::from);
        let files = [line(&a, true), line(&b, true)];
        let filtered = groups(&files, false, Some("1.21"));
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].files, [0, 1]);
        let choices = groups(&files, false, None);
        assert_eq!(active_group(&choices, Some(1), Some("1.20.1"), true), 1);
        assert_eq!(active_group(&choices, Some(1), Some("1.20.1"), false), 0);
        assert_eq!(active_group(&choices, Some(0), Some("1.20.1"), false), 1);
    }

    #[test]
    fn shortcuts_prioritize_stable_files_without_hiding_newer_previews() {
        let games = ["26.4.1", "26.3", "26.2", "26.4"].map(|game| [game.to_owned()]);
        let mut files = games.each_ref().map(|tags| line(tags, true));
        files[0].channel = Some("Alpha");
        files[3].channel = Some("Beta");
        let mut choices = groups(&files, false, None);
        assert_eq!(choices[0].game, "26.4.1");
        prioritize_picks(&mut choices, &files);
        assert_eq!(
            choices.iter().map(|g| g.game).collect::<Vec<_>>(),
            ["26.3", "26.2", "26.4.1", "26.4"]
        );
    }

    #[test]
    fn quick_picks_keep_a_selected_older_build_visible_at_every_width() {
        for columns in 1..=5 {
            for len in 1..=32 {
                for selected in 0..len {
                    let slots: Vec<_> = quick_slots(len, columns, Some(selected)).collect();
                    assert_eq!(slots.len(), len.min(columns));
                    assert!(slots.contains(&selected));
                    assert!(slots.windows(2).all(|pair| pair[0] < pair[1]));
                }
            }
        }
    }
}
