use gpui_kit::{
    ClipboardItem, Context, Div, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, StatefulInteractiveElement as _, Styled as _, Window, div,
    prelude::FluentBuilder as _,
};
use uuid::Uuid;

use crate::{
    design_system::{
        Button, ButtonState, ButtonVariant, Choice, Continuous, Curve, Divider, IconName,
        StatusTone, loading_indicator, palette, scrollable, status, tokens::*,
    },
    minecraft::diagnostics,
};

use super::{
    AppShell, CRASH, Entry, ItemId, LOG_ACTION, Outcome, PageScaffold, Preview, column, muted,
    reset_scroll, row,
};
use bamboo_ui_widgets::{
    feedback::{EmptyLayout, EmptyState},
    list::ListRow,
    menu,
    staging::{line_width, stage_panel, units},
};

pub(super) fn source_strip(cx: &gpui_kit::App) -> Div {
    let c = palette(cx);
    row()
        .flex_wrap()
        .gap(SPACE_S1)
        .p(ui_length(SPACE_S1))
        .bg(c.inset_surface())
        .rounded(RADIUS_PANEL)
        .g2(Curve::Panel)
}

pub(super) fn record_outcome(entry: &Entry) -> (&'static str, StatusTone) {
    if entry.crash.is_some() {
        (tr!("游戏崩溃"), StatusTone::Danger)
    } else {
        entry.report.outcome.display()
    }
}

/// In a narrow detail pane the source picker may take its own line.
/// There must still be room for two check rows below it.
fn history_rail(width: f32, height: f32) -> Option<f32> {
    let minimum = MEASURE_DETAIL_COLUMN_MIN + logical::SPACE_S4 + MEASURE_DETAIL_PANEL_PREFERRED;
    let controls = BUTTON_LARGE + SPACE_S4 + BUTTON_MEDIUM + SPACE_S2 + METRIC_PANEL_ROW * 2.;
    if width < minimum || height < f32::from(controls) {
        return None;
    }
    Some((width * 0.275).clamp(logical::METRIC_MENU_WIDTH, MEASURE_DETAIL_COLUMN_MAX))
}

fn short_outcome(entry: &Entry) -> &'static str {
    if entry.crash.is_some() {
        return tr!("游戏崩溃");
    }
    match entry.report.outcome {
        Outcome::Preparing => tr!("启动检查"),
        Outcome::Started => tr!("已启动"),
        Outcome::Exited => tr!("正常退出"),
        Outcome::Stopped => tr!("已结束"),
        Outcome::Cancelled => tr!("已取消"),
        Outcome::Failed => tr!("失败"),
    }
}

/// Keep the filter and record count on one line even with longer translations.
fn navigation_title(count: &str, width: f32, scale: f32, window: &Window) -> &'static str {
    let heading = tr!("启动记录");
    let style = title_text_style(window, FontWeight::BOLD);
    let title = line_width(heading, TEXT_SETTINGS_TITLE.size * scale, &style, window);
    let body = window.text_style();
    let filter = [tr!("全部"), tr!("失败")]
        .into_iter()
        .map(|s| line_width(s, TEXT_ACTION.size * scale, &body, window))
        .fold(0., f32::max);
    let number = line_width(count, TEXT_CAPTION.size * scale, &body, window);
    let spacing = SPACE_S3 + SPACE_S2 * 4. + SPACE_S1 + ICON_INLINE + STROKE_CONTROL * 2.;
    if (title + number + filter) / scale + f32::from(spacing) > width {
        tr!("历史记录")
    } else {
        heading
    }
}

impl AppShell {
    pub(in crate::desktop) fn instance_logs(
        &self,
        mut page: PageScaffold,
        id: ItemId,
        width: f32,
        height: f32,
        window: &Window,
        cx: &Context<Self>,
    ) -> PageScaffold {
        let history = &self.detail.logs;
        let rail = history_rail(width, height);
        let split = rail.is_some();
        history.split.set(false);

        #[cfg(not(target_os = "android"))]
        let panel = match self.process_panel(id, cx) {
            Some((active, true)) if history.preview.is_none() && history.bundle.is_none() => {
                return page.fixed_body().body(active.flex_1().min_h_0());
            }
            Some((panel, false)) => Some(panel),
            _ => None,
        };
        #[cfg(target_os = "android")]
        let panel: Option<Div> = None;

        let with_processes = |body: Div| column().gap(SPACE_S3).children(panel).child(body);
        let empty = |message| {
            let layout = if split {
                EmptyLayout::Centered
            } else {
                EmptyLayout::Staged {
                    dense: self.appearance.compact,
                }
            };
            EmptyState::new(IconName::ScrollText, message)
                .render(layout, None, None, cx)
                .min_h_0()
                .flex_1()
        };
        let unavailable = self
            .library
            .instance(id)
            .is_none_or(|instance| instance.directory.is_none());
        let entries: &[Entry] = match history
            .data
            .as_ref()
            .filter(|_| history.instance == Some(id))
        {
            _ if unavailable => &[],
            None => {
                let spinner =
                    loading_indicator("launch-history-loading", tr!("正在读取启动记录"), cx);
                return page.body(with_processes(div().child(spinner)));
            }
            Some(Err(error)) => {
                let retry = Button::new("retry-launch-history", tr!("重试"))
                    .variant(ButtonVariant::Tonal)
                    .on_click(cx.listener(move |view, _, _, cx| view.load_instance_logs(id, cx)));
                let message = status(error.clone(), StatusTone::Danger, cx);
                return page.body(with_processes(column().child(message).child(retry)));
            }
            Some(Ok(entries)) => entries,
        };
        if entries.is_empty() {
            let body = with_processes(empty(tr!("暂无启动记录。")));
            return page.fixed_body().body(body.min_h_0().flex_1());
        }

        if let Some(bundle) = &history.bundle {
            let parent = if history.preview.is_some() {
                tr!("日志")
            } else {
                tr!("启动检查")
            };
            page.subpage(
                tr!("诊断包预览"),
                Button::back("bundle-back", parent).on_click(cx.listener(|view, _, window, cx| {
                    view.dismiss_history_subview(window, cx);
                })),
            );
            return page.body(self.bundle_page(bundle, cx));
        }

        let current = history.current(entries);
        let locked = self.instance_busy(id) || history.deleting;
        let page = page
            .headerless()
            .fixed_body()
            .body_bottom(SPACE_S0)
            .gutter(SPACE_S0);
        if !split && let Some(entry) = current.filter(|e| Some(e.report.id) == history.selected) {
            let detail = self.launch_history_detail(id, entry, width, window, cx);
            return page.body(detail);
        }

        let count = entries
            .iter()
            .filter(|entry| history.matches(entry))
            .count();
        let count = tr_format!("{} 个", count);
        let title = navigation_title(
            &count,
            rail.unwrap_or(width),
            self.appearance.ui_scale(),
            window,
        );
        let heading = row()
            .min_w_0()
            .flex_1()
            .gap(ui_length(SPACE_S2))
            .child(TEXT_SETTINGS_TITLE.apply_title(muted(title, cx).truncate()))
            .child(TEXT_CAPTION.apply(muted(count, cx)).flex_none());
        let header = row()
            .flex_none()
            .min_h(ui_length(BUTTON_LARGE + SPACE_S1))
            .gap(ui_length(SPACE_S1))
            .pl(ui_length(SPACE_S3))
            .child(heading)
            .child(self.record_filters(cx))
            .when(!split && !history.failures_only, |bar| {
                bar.child(
                    Button::icon_only("clear-history", tr!("清空历史"), IconName::Trash)
                        .variant(ButtonVariant::Ghost)
                        .state(ButtonState::disabled_if(locked))
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.confirm_log_removal(id, None, window, cx);
                        })),
                )
            });
        let mut navigation = column().min_h_0().gap_0().child(header);
        if let Some(entry) = current {
            let records = self.history_list(entries, entry, split, cx);
            navigation = navigation.child(
                scrollable("log-records", &history.records_scroll, records)
                    .flex_1()
                    .min_h_0(),
            );
        }
        let body = if let Some(rail) = rail {
            history.split.set(true);
            let detail_width = width - rail - logical::SPACE_S4;
            let content = match current {
                Some(entry) => self.launch_history_detail(id, entry, detail_width, window, cx),
                None => empty(tr!("没有失败记录。")),
            };
            let detail = stage_panel(cx)
                .flex()
                .flex_col()
                .min_w_0()
                .min_h_0()
                .flex_1()
                .overflow_hidden()
                .child(content);
            row()
                .items_stretch()
                .min_h_0()
                .flex_1()
                .gap(ui_length(SPACE_S4))
                .child(navigation.w(units(rail)).flex_none())
                .child(detail)
        } else {
            navigation
                .flex_1()
                .p(ui_length(SPACE_S2))
                .when(current.is_none(), |area| {
                    area.child(empty(tr!("没有失败记录。")))
                })
        };
        page.body(with_processes(body).min_h_0().flex_1())
    }

    fn history_list(
        &self,
        entries: &[Entry],
        current: &Entry,
        split: bool,
        cx: &Context<Self>,
    ) -> Div {
        let colors = palette(cx);
        let history = &self.detail.logs;
        let visible = entries.iter().filter(|entry| history.matches(entry));
        let buttons = visible.map(|entry| {
            let key = entry.report.id;
            let time = entry.time();
            let (label, tone) = record_outcome(entry);
            let name = format!("{time} - {label}");
            let button = if split {
                let active = key == current.report.id;
                let short = time
                    .split_once('-')
                    .map_or(time.as_str(), |(_, short)| short);
                let ink = if active {
                    colors.accent_ink
                } else {
                    colors.text
                };
                let stamp = TEXT_LABEL
                    .apply(div().min_w_0().truncate().child(short.to_owned()))
                    .text_color(ink)
                    .when(active, |stamp| stamp.font_weight(FontWeight::SEMIBOLD));
                let state = TEXT_CAPTION
                    .apply(div().flex_none().child(short_outcome(entry)))
                    .text_color(if active && tone == StatusTone::Neutral {
                        ink
                    } else {
                        tone.color(colors)
                    });
                let line = row()
                    .w_full()
                    .min_w_0()
                    .justify_between()
                    .gap(ui_length(SPACE_S1))
                    .min_h(ui_length(METRIC_PANEL_ROW - STROKE_CONTROL * 2.))
                    .child(stamp)
                    .child(state);
                Button::with_content(key.to_string(), name, line)
                    .tile()
                    .full_width()
                    .variant(ButtonVariant::Ghost)
                    .selected(active)
                    .padding(SPACE_S3, SPACE_S0)
            } else {
                let text = row()
                    .flex_wrap()
                    .justify_between()
                    .gap_y(ui_length(SPACE_S1))
                    .child(TEXT_SETTINGS_BODY.label(div(), time))
                    .child(status(label, tone, cx));
                ListRow::navigation(key.to_string(), name, false, None, text, colors).full_width()
            };
            button.on_click(cx.listener(move |view, _, window, cx| {
                view.open_record(key, window, cx);
            }))
        });
        let records = if split {
            column().gap(ui_length(SPACE_S1)).children(buttons)
        } else {
            ListRow::group(buttons, cx).build()
        };
        let stats = history.stats.as_ref().and_then(|s| s.display(cx));
        records.children(stats.map(|stats| {
            column()
                .px(ui_length(SPACE_S3))
                .py(ui_length(SPACE_S2))
                .gap(ui_length(SPACE_S2))
                .child(Divider::Inline)
                .child(
                    stats
                        .min_w_0()
                        .gap_x(ui_length(SPACE_S3))
                        .gap_y(ui_length(SPACE_S1)),
                )
        }))
    }

    fn record_actions(
        &self,
        instance: ItemId,
        id: Uuid,
        icon_only: bool,
        cx: &Context<Self>,
    ) -> Div {
        let locked = self.instance_busy(instance) || self.detail.logs.deleting;
        let export = if icon_only {
            Button::icon_only("export-diagnostics", tr!("导出诊断包"), IconName::Download)
                .variant(ButtonVariant::Ghost)
        } else {
            Button::labeled_icon("export-diagnostics", tr!("导出诊断包"), IconName::Download)
                .variant(ButtonVariant::Tonal)
        }
        .state(ButtonState::disabled_if(locked))
        .on_click(cx.listener(move |view, _, window, cx| {
            view.move_detail_page(SPACE_S3, window, cx);
            view.prepare_bundle(instance, id, cx);
        }));
        let owner = cx.weak_entity();
        let filtered = self.detail.logs.failures_only;
        let more = menu::dropdown(
            format!("launch-record-actions-{id}"),
            move |open| {
                Button::icon_only("history-more", tr!("更多"), IconName::Ellipsis)
                    .variant(ButtonVariant::Ghost)
                    .selected(open)
                    .state(ButtonState::disabled_if(locked))
            },
            tr!("更多").to_owned(),
            move |popup, cx| {
                let remove = |index, label: &'static str, record| {
                    let owner = owner.clone();
                    let kind = menu::Kind::Action {
                        glyph: IconName::Trash,
                        detail: None,
                        danger: true,
                        divider: index != 0,
                    };
                    menu::item(
                        index,
                        label.into(),
                        kind,
                        popup.clone(),
                        cx,
                        move |window, cx| {
                            let _ = owner.update(cx, |view, cx| {
                                view.confirm_log_removal(instance, record, window, cx);
                            });
                        },
                    )
                };
                let mut items = vec![remove(0, tr!("删除本次记录"), Some(id))];
                if !filtered {
                    items.push(remove(1, tr!("清空历史"), None));
                }
                items
            },
        );
        row()
            .flex_none()
            .gap(ui_length(SPACE_S1))
            .child(export)
            .child(more)
    }

    fn launch_history_detail(
        &self,
        instance: ItemId,
        entry: &Entry,
        width: f32,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let locked = self.instance_busy(instance) || self.detail.logs.deleting;
        let report = &entry.report;
        let id = report.id;
        let preview = self
            .detail
            .logs
            .preview
            .as_ref()
            .filter(|item| entry.contains(&item.path));
        let heading = self.record_heading(instance, entry, width, window, cx);
        let detail = column().min_h_0().min_w_0().flex_1().gap_0().child(heading);
        if let Some(preview) = preview {
            return detail.child(self.log_preview(preview, cx).p(ui_length(SPACE_S4)));
        }

        let checks = column()
            .gap(ui_length(SPACE_S3))
            .when(matches!(report.outcome, Outcome::Failed), |panel| {
                let analysis = match self
                    .detail
                    .logs
                    .diagnosis
                    .as_ref()
                    .filter(|(key, _)| *key == id)
                {
                    Some((_, Some(result))) => {
                        let (reason, advice) = result.cause.guidance();

                        column()
                            .gap(SPACE_S1)
                            .child(status(
                                tr_format!("可能原因 - {}", reason),
                                StatusTone::Warning,
                                cx,
                            ))
                            .child(div().child(advice))
                            .when(
                                matches!(
                                    result.cause,
                                    diagnostics::Cause::Mods | diagnostics::Cause::Mixin
                                ),
                                |area| {
                                    area.child(
                                        row().child(
                                            Button::new("diagnose-mods", tr!("检查依赖"))
                                                .tile()
                                                .size(LOG_ACTION)
                                                .variant(ButtonVariant::Outline)
                                                .state(ButtonState::disabled_if(locked))
                                                .on_click(cx.listener(
                                                    move |view, _, window, cx| {
                                                        view.open_mod_audit(instance, window, cx);
                                                    },
                                                )),
                                        ),
                                    )
                                },
                            )
                            .child(TEXT_CAPTION.apply(muted(
                                format!("{} - {}", result.source, result.evidence),
                                cx,
                            )))
                    }
                    Some((_, None)) if report.error.is_some() => return panel,
                    Some((_, None)) => muted(tr!("未找到明确的故障特征，请核对失败项和日志。"), cx),
                    None => div().child(loading_indicator(
                        "diagnosing",
                        tr!("正在分析启动失败原因"),
                        cx,
                    )),
                };
                panel.child(analysis.px(ui_length(SPACE_S4)).pt(ui_length(SPACE_S3)))
            })
            .child(self.history_checks(report, cx));

        detail.child(scrollable("history-checks", &self.detail.scroll, checks).flex_1())
    }

    fn record_heading(
        &self,
        instance: ItemId,
        entry: &Entry,
        width: f32,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let id = entry.report.id;
        let preview = self
            .detail
            .logs
            .preview
            .as_ref()
            .filter(|item| entry.contains(&item.path));
        let mut labels = vec![tr!("启动检查")];
        let mut paths = Vec::new();

        let files = [
            (tr!("崩溃报告"), entry.crash.as_ref()),
            (tr!("启动输出"), entry.output.as_ref()),
            (tr!("游戏日志"), entry.game.as_ref()),
        ];
        for (label, path) in files {
            if let Some(path) = path {
                labels.push(label);
                paths.push(path.clone());
            }
        }

        let selected = preview
            .and_then(|item| paths.iter().position(|path| *path == item.path))
            .map_or(0, |i| i + 1);
        let choose = cx.listener(move |view, index: &usize, _, cx| {
            if *index == 0 {
                view.detail.logs.preview = None;
                reset_scroll(&view.detail.scroll);
                cx.notify();
            } else if let Some(path) = paths.get(*index - 1) {
                view.preview_log(id, path.clone(), cx);
            }
        });
        let split = self.detail.logs.split_visible();
        let scale = self.appearance.ui_scale();
        let mut style = window.text_style();
        style.font_weight = FontWeight::SEMIBOLD;
        let measure = |label: &str, size| line_width(label, size * scale, &style, window) / scale;
        // Reserve the same export action across records, including those with all three files.
        let longest = |size| {
            files
                .iter()
                .map(|(label, _)| *label)
                .chain([tr!("启动检查")])
                .map(|label| measure(label, size))
                .fold(0., f32::max)
        };
        let segment =
            longest(TEXT_SETTINGS_FOOTNOTE.size) + f32::from((SPACE_S3 + SPACE_MICRO) * 2.);
        let tabs_width = segment * labels.len() as f32 + f32::from(SPACE_MICRO * 2.);
        let (outcome, tone) = record_outcome(entry);
        let timestamp = entry.time();
        let title_width =
            measure(outcome, TEXT_H2.size).max(measure(&timestamp, TEXT_CAPTION.size));
        let controls = BUTTON_MEDIUM * if split { 2. } else { 3. };
        let free = width - title_width - f32::from(controls + SPACE_S4 * 2. + SPACE_S3 * 3.);
        let has_sources = labels.len() > 1;
        let picker_width =
            longest(TEXT_ACTION.size) + f32::from(BUTTON_PADDING * 2. + ICON_INLINE + SPACE_S2);
        let wrap = has_sources && free < picker_width.min(tabs_width);
        let sources = if free >= tabs_width
            || (wrap && width - f32::from(controls + SPACE_S4 * 3.) >= tabs_width)
        {
            let items: Vec<_> = labels.into_iter().map(|label| (None, label)).collect();
            crate::design_system::segmented(
                "launch-record-tabs",
                tr!("日志"),
                &items,
                selected,
                choose,
                cx,
            )
            .into_any_element()
        } else {
            let current = labels[selected];
            let choices: Vec<_> = labels
                .into_iter()
                .enumerate()
                .map(|(index, label)| Choice::new(index, label))
                .collect();
            menu::attach_choices(
                "launch-record-source",
                move |open| {
                    menu::choice_button("log-source", current, open).variant(ButtonVariant::Tonal)
                },
                tr!("日志"),
                choices,
                selected,
                choose,
            )
        };
        let title = column()
            .id("page-title")
            .role(Role::Heading)
            .aria_level(1)
            .min_w_0()
            .flex_1()
            .gap_0()
            .child(
                TEXT_H2
                    .apply_title(div().truncate().child(outcome))
                    .when(tone == StatusTone::Danger, |d| {
                        d.text_color(palette(cx).danger)
                    }),
            )
            .child(TEXT_CAPTION.apply(muted(timestamp, cx).truncate()));
        let reserve = measure(Outcome::Exited.display().0, TEXT_H2.size).max(title_width);
        let icon_only = free + title_width - reserve
            < segment * (files.len() + 1) as f32
                + measure(tr!("导出诊断包"), TEXT_ACTION.size)
                + f32::from(BUTTON_PADDING * 2. + SPACE_MICRO * 2.);
        let actions = row()
            .flex_none()
            .gap(ui_length(SPACE_S2))
            .when(has_sources, |row| row.child(sources))
            .child(self.record_actions(instance, id, icon_only, cx));
        let sections = row()
            .min_w_0()
            .min_h(ui_length(BUTTON_LARGE + SPACE_S4))
            .gap(ui_length(SPACE_S2))
            .when(!split, |row| {
                let parent = if preview.is_some() {
                    tr!("启动检查")
                } else {
                    tr!("启动记录")
                };
                row.child(
                    Button::icon_only("history-back", parent, IconName::ArrowLeft)
                        .variant(ButtonVariant::Ghost)
                        .on_click(cx.listener(|view, _, window, cx| {
                            view.dismiss_history_subview(window, cx);
                        })),
                )
            })
            .child(title);
        let heading = column().flex_none().gap_0().px(ui_length(SPACE_S4));
        let heading = if wrap {
            heading.child(sections).child(
                actions
                    .flex_wrap()
                    .pb(ui_length(SPACE_S2))
                    .justify_between(),
            )
        } else {
            heading.child(sections.child(actions))
        };
        heading.child(Divider::Inline)
    }

    fn log_preview(&self, preview: &Preview, cx: &Context<Self>) -> Div {
        let path = preview.path.clone();
        let compact = self.appearance.compact;
        let tail = match &preview.content {
            Some(Ok(text)) => text,
            Some(Err(error)) => return status(error.clone(), StatusTone::Danger, cx),
            None => {
                return div().child(loading_indicator(
                    "launch-history-preview",
                    tr!("正在读取游戏日志"),
                    cx,
                ));
            }
        };
        let copy = tail.clone();
        let output = preview
            .scroll
            .view("archived-log-preview", tail, compact, cx)
            .flex_1();

        column()
            .flex_1()
            .min_h_0()
            .gap(SPACE_S2)
            .child(
                row()
                    .justify_between()
                    .flex_wrap()
                    .child(TEXT_CAPTION.apply(muted(
                        if path.ends_with(CRASH) {
                            tr!("预览崩溃报告开头")
                        } else {
                            tr!("预览日志末尾 - 完整日志保存在实例目录")
                        },
                        cx,
                    )))
                    .child(
                        row()
                            .gap(SPACE_S2)
                            .child(
                                Button::new("copy-launch-log-preview", tr!("复制"))
                                    .tile()
                                    .size(LOG_ACTION)
                                    .variant(ButtonVariant::Outline)
                                    .on_click(move |_, _, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            copy.clone(),
                                        ))
                                    }),
                            )
                            .when(!compact, |row| {
                                row.child(
                                    Button::new("reveal-launch-log", tr!("打开所在目录"))
                                        .tile()
                                        .size(LOG_ACTION)
                                        .variant(ButtonVariant::Outline)
                                        .on_click(move |_, _, cx| cx.reveal_path(&path)),
                                )
                            }),
                    ),
            )
            .child(output)
    }
}

#[cfg(test)]
mod layout_tests {
    use super::*;

    #[test]
    fn history_requires_room_for_both_panes_and_report_controls() {
        let min = MEASURE_DETAIL_COLUMN_MIN + logical::SPACE_S4 + MEASURE_DETAIL_PANEL_PREFERRED;
        assert_eq!(history_rail(min - 1., 480.), None);
        assert_eq!(history_rail(min, 360.), Some(logical::METRIC_MENU_WIDTH));
        assert!(history_rail(756., 250.).is_some());
        assert_eq!(history_rail(1240., 160.), None);
        assert!(history_rail(1240., 210.).is_some());
        assert_eq!(history_rail(1240., 560.), Some(MEASURE_DETAIL_COLUMN_MAX));
    }
}
