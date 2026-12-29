use gpui_kit::{
    ClipboardItem, Context, Div, InteractiveElement as _, ParentElement as _, Role, ScrollHandle,
    StatefulInteractiveElement as _, Styled as _, div, prelude::FluentBuilder as _,
};
use uuid::Uuid;

use crate::{
    design_system::{
        Button, ButtonState, ButtonVariant, Continuous, ControlSize, Curve, IconName, StatusTone,
        loading_indicator, palette, scrollable, status, tokens::*,
    },
    minecraft::diagnostics,
};

use super::{
    AppShell, CRASH, Entry, ItemId, LOG_ACTION, Outcome, PageScaffold, Preview, Report, column,
    graphics_detail, muted, reset_scroll, row,
};
use bamboo_ui_widgets::{
    list::ListRow,
    settings::{Section, SettingRow},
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

impl AppShell {
    pub(super) fn clear_history_action(
        &self,
        trigger: Button,
        id: ItemId,
        cx: &Context<Self>,
    ) -> Button {
        trigger
            .variant(ButtonVariant::DangerOutline)
            .state(ButtonState::disabled_if(
                self.instance_busy(id) || self.detail.logs.deleting,
            ))
            .on_click(cx.listener(move |view, _, window, cx| {
                view.confirm_log_removal(id, None, window, cx)
            }))
    }

    pub(super) fn delete_record_action(
        &self,
        instance: ItemId,
        record: Uuid,
        locked: bool,
        cx: &Context<Self>,
    ) -> Button {
        Button::icon_only("delete-launch-record", tr!("删除本次记录"), IconName::Trash)
            .size(ControlSize::Medium)
            .variant(ButtonVariant::DangerOutline)
            .state(ButtonState::disabled_if(locked))
            .on_click(cx.listener(move |view, _, window, cx| {
                view.confirm_log_removal(instance, Some(record), window, cx)
            }))
    }

    pub(in crate::desktop) fn instance_logs(
        &self,
        mut page: PageScaffold,
        id: ItemId,
        width: f32,
        height: f32,
        cx: &Context<Self>,
    ) -> PageScaffold {
        let history = &self.detail.logs;
        let split = width
            >= MEASURE_DETAIL_COLUMN_MIN + logical::SPACE_S4 + MEASURE_DETAIL_PANEL_PREFERRED
            && height >= BREAKPOINT_SHORT_HEIGHT;
        history.split.set(split);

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
        let empty = || self.detail_empty(IconName::ScrollText, tr!("暂无启动记录。"), cx);
        if self
            .library
            .instance(id)
            .is_none_or(|instance| instance.directory.is_none())
        {
            return page.body(with_processes(empty()));
        }
        let entries = match history
            .data
            .as_ref()
            .filter(|_| history.instance == Some(id))
        {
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
            Some(Ok(entries)) if entries.is_empty() => return page.body(with_processes(empty())),
            Some(Ok(entries)) => entries,
        };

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
        if !split
            && let Some(entry) = current.filter(|entry| Some(entry.report.id) == history.selected)
        {
            let parent = if history.preview.is_some() {
                tr!("启动检查")
            } else {
                tr!("启动记录")
            };
            let back = Button::icon_only("history-back", parent, IconName::ArrowLeft)
                .variant(ButtonVariant::Tonal)
                .on_click(cx.listener(|view, _, window, cx| {
                    view.dismiss_history_subview(window, cx);
                }));
            let (label, tone) = record_outcome(entry);
            let title = column()
                .id("page-title")
                .role(Role::Heading)
                .aria_level(1)
                .flex_1()
                .min_w_0()
                .gap_0()
                .child(TEXT_LABEL.apply(div().child(entry.time())))
                .child(TEXT_CAPTION.apply(status(label, tone, cx)));
            let header = row()
                .pt(ui_length(SPACE_S2))
                .gap(ui_length(SPACE_S2))
                .child(back)
                .child(title)
                .child(self.record_actions(id, entry.report.id, locked, true, cx));
            return page
                .headerless()
                .body_header(Some(header))
                .fixed_body()
                .body(self.launch_history_detail(id, entry, locked, cx));
        }

        let stats = history
            .stats
            .as_ref()
            .and_then(|s| s.display(cx))
            .map(|s| s.min_w_0().gap_x(SPACE_S3).gap_y(SPACE_S0));
        let filters = self.record_filters(cx);
        let clear = (!history.failures_only).then(|| {
            let button = if split {
                Button::new("clear-history", tr!("清空历史"))
            } else {
                Button::icon_only("clear-history", tr!("清空历史"), IconName::Trash)
            };
            self.clear_history_action(button, id, cx)
        });
        let toolbar = row()
            .gap(ui_length(SPACE_S2))
            .flex_shrink_0()
            .child(filters)
            .children(clear);
        let records = self.history_list(entries, current, split, cx);
        if !split {
            let count = entries
                .iter()
                .filter(|entry| history.matches(entry))
                .count();
            let title = row()
                .gap(ui_length(SPACE_S2))
                .child(TEXT_H3.apply(div().child(tr!("启动记录"))))
                .child(TEXT_CAPTION.apply(muted(tr_format!("{} 个", count), cx)));
            let header = column()
                .pt(ui_length(SPACE_S2))
                .gap(ui_length(SPACE_S1))
                .child(
                    row()
                        .flex_wrap()
                        .justify_between()
                        .child(title)
                        .child(toolbar),
                )
                .children(stats);
            return page
                .headerless()
                .body_header(Some(header))
                .track_scroll(&history.records_scroll)
                .body(with_processes(records));
        }

        let rail = column()
            .w(ui_length(gpui_kit::px(MEASURE_DETAIL_COLUMN_MIN)))
            .min_h_0()
            .flex_shrink_0()
            .gap(ui_length(SPACE_S3))
            .child(toolbar.justify_between())
            .child(scrollable("log-records", &history.records_scroll, records).flex_1());
        let body = row()
            .items_stretch()
            .min_h_0()
            .flex_1()
            .gap(ui_length(SPACE_S4))
            .child(rail)
            .children(current.map(|entry| self.launch_history_detail(id, entry, locked, cx)));
        page.title_companion(stats)
            .fixed_body()
            .body(with_processes(body).min_h_0().flex_1())
    }

    fn history_list(
        &self,
        entries: &[Entry],
        current: Option<&Entry>,
        split: bool,
        cx: &Context<Self>,
    ) -> Div {
        let Some(current) = current else {
            return self.detail_empty(IconName::ScrollText, tr!("没有失败记录。"), cx);
        };
        let colors = palette(cx);
        let visible = entries
            .iter()
            .filter(|entry| self.detail.logs.matches(entry));
        let buttons = visible.map(|entry| {
            let key = entry.report.id;
            let time = entry.time();
            let (label, tone) = record_outcome(entry);
            let name = format!("{time} - {label}");
            let line = TEXT_SETTINGS_BODY.label(div(), time);
            let outcome = status(label, tone, cx);
            let text = if split {
                ListRow::label_group(Some(line), Some(outcome))
            } else {
                row()
                    .flex_wrap()
                    .justify_between()
                    .gap_y(ui_length(SPACE_S1))
                    .child(line)
                    .child(outcome)
            };
            let active = split && key == current.report.id;
            ListRow::navigation(key.to_string(), name, active, None, text, colors)
                .selected_in_content(active)
                .full_width()
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.open_record(key, window, cx);
                }))
        });
        if split {
            column().gap(ui_length(SPACE_S1)).children(buttons)
        } else {
            ListRow::group(buttons, cx).build()
        }
    }

    fn record_actions(
        &self,
        instance: ItemId,
        id: Uuid,
        locked: bool,
        icon_only: bool,
        cx: &Context<Self>,
    ) -> Div {
        let export = if icon_only {
            Button::icon_only("export-diagnostics", tr!("导出诊断包"), IconName::Download)
        } else {
            Button::labeled_icon("export-diagnostics", tr!("导出诊断包"), IconName::Download)
        }
        .variant(ButtonVariant::Tonal)
        .state(ButtonState::disabled_if(locked))
        .on_click(cx.listener(move |view, _, window, cx| {
            view.move_detail_page(SPACE_S3, window, cx);
            view.prepare_bundle(instance, id, cx);
        }));
        row()
            .flex_shrink_0()
            .gap(ui_length(SPACE_S2))
            .child(export)
            .child(self.delete_record_action(instance, id, locked, cx))
    }

    fn launch_history_detail(
        &self,
        instance: ItemId,
        entry: &Entry,
        locked: bool,
        cx: &Context<Self>,
    ) -> Div {
        let report = &entry.report;
        let id = report.id;
        let preview = self
            .detail
            .logs
            .preview
            .as_ref()
            .filter(|item| entry.contains(&item.path));
        let mut labels = vec![tr!("启动检查")];
        let mut paths = Vec::new();

        for (label, path) in [
            (tr!("崩溃报告"), entry.crash.as_ref()),
            (tr!("启动输出"), entry.output.as_ref()),
            (tr!("游戏日志"), entry.game.as_ref()),
        ] {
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
        let items: Vec<_> = labels.into_iter().map(|label| (None, label)).collect();
        let tabs = crate::design_system::segmented(
            "launch-record-tabs",
            tr!("日志"),
            &items,
            selected,
            choose,
            cx,
        );
        let sections = row()
            .flex_wrap()
            .justify_between()
            .gap(ui_length(SPACE_S2))
            .child(tabs.max_w_full().overflow_x_scroll())
            .when(self.detail.logs.split.get(), |row| {
                row.child(self.record_actions(instance, id, locked, items.len() > 2, cx))
            });
        let detail = column()
            .min_h_0()
            .min_w_0()
            .flex_1()
            .gap(ui_length(SPACE_S3))
            .child(sections.flex_shrink_0());

        if let Some(preview) = preview {
            return detail.child(self.log_preview(preview, cx));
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
                    Some((_, None)) => muted(tr!("未找到明确的故障特征，请核对失败项和日志。"), cx),
                    None => div().child(loading_indicator(
                        "diagnosing",
                        tr!("正在分析启动失败原因"),
                        cx,
                    )),
                };
                panel.child(analysis)
            })
            .child(self.history_checks(report, cx));

        detail.child(scrollable("history-checks", &self.detail.scroll, checks).flex_1())
    }

    fn history_checks(&self, report: &Report, cx: &Context<Self>) -> Div {
        let colors = palette(cx);
        let method = if report.integrity {
            tr!("大小与校验值")
        } else {
            tr!("仅检查文件存在和大小")
        };
        let config = Section::on(colors.inset_surface())
            .child(SettingRow::entry(tr!("JVM 选择"), &report.java, cx))
            .child(
                SettingRow::line()
                    .child(TEXT_BODY.apply(div().child(tr!("检查方式"))))
                    .child(TEXT_LABEL.apply(muted(method, cx))),
            );
        let checks =
            Section::on(colors.inset_surface()).children(report.checks.iter().map(|check| {
                let (label, tone) = check.state.display();
                let title = crate::i18n::text(&check.name).to_owned();
                let text = column()
                    .min_w_0()
                    .flex_1()
                    .gap_0()
                    .py(ui_length(SPACE_S2))
                    .child(TEXT_BODY.apply(div().child(title)))
                    .children(
                        (!check.detail.is_empty())
                            .then(|| TEXT_CAPTION.apply(muted(check.detail.clone(), cx))),
                    );
                SettingRow::line()
                    .child(text)
                    .child(TEXT_CAPTION.apply(status(label, tone, cx)).flex_shrink_0())
            }));

        column()
            .gap(ui_length(SPACE_S3))
            .children(
                report
                    .error
                    .as_ref()
                    .map(|error| status(error.clone(), StatusTone::Danger, cx)),
            )
            .child(config.build())
            .when(!checks.is_empty(), |area| area.child(checks.build()))
            .children(
                (!report.graphics_runtime.is_empty())
                    .then(|| graphics_detail(tr!("游戏实际渲染"), &report.graphics_runtime, cx)),
            )
            .children(
                (!report.graphics.is_empty())
                    .then(|| graphics_detail(tr!("Vulkan 驱动探测"), &report.graphics, cx)),
            )
            .children(
                report
                    .warnings
                    .iter()
                    .filter(|warning| !report.graphics.contains(warning))
                    .map(|warning| status(warning.clone(), StatusTone::Warning, cx)),
            )
    }

    fn log_preview(&self, preview: &Preview, cx: &Context<Self>) -> Div {
        let path = preview.path.clone();
        let compact = self.appearance.compact;
        let tail = match &preview.content {
            Some(Ok(text)) => text.clone(),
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
        let output = self
            .log_viewport("archived-log-preview", &preview.scroll, tail, cx)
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

    pub(super) fn log_text(&self, text: String) -> Div {
        TEXT_MONO
            .apply(div().min_w_0().p(SPACE_S3).child(text))
            .when(self.appearance.compact, |text| {
                text.text_size(ui_length(TEXT_MICRO.size))
                    .line_height(ui_length(TEXT_MICRO.line_height))
            })
    }

    pub(super) fn log_frame(&self, cx: &Context<Self>) -> Div {
        let colors = palette(cx);
        // The phone panel is already a floating surface.
        let fill = if self.appearance.compact {
            colors.control_surface()
        } else {
            colors.inset_surface()
        };

        column()
            .min_h_0()
            .bg(fill)
            .rounded(RADIUS_PANEL)
            .g2(Curve::Panel)
            .overflow_hidden()
    }

    pub(super) fn log_viewport(
        &self,
        id: &'static str,
        scroll: &ScrollHandle,
        text: String,
        cx: &Context<Self>,
    ) -> Div {
        let content = self.log_text(text);
        self.log_frame(cx)
            .child(scrollable(id, scroll, content).role(Role::Log).flex_1())
    }
}
