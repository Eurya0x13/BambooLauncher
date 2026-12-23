mod bundle;
#[cfg(not(target_os = "android"))]
mod live;
use std::{
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    ClipboardItem, Context, Div, InteractiveElement as _, ParentElement as _, Role, ScrollHandle,
    StatefulInteractiveElement as _, Styled as _, Window, div,
};
#[cfg(test)]
use std::fs;
use uuid::Uuid;

use crate::design_system::{
    Button, ButtonState, ButtonVariant, Continuous, ControlSize, Curve, IconName, StatusTone,
    loading_indicator, palette, scrollable, status, tokens::*,
};

use crate::minecraft::diagnostics::{self, Diagnosis};

use super::{PageScaffold, graphics_detail};
use crate::desktop::{
    app_shell::{AppShell, Route},
    instances::DetailTab,
    model::ItemId,
    widgets::{column, configuration_row, muted, reset_scroll, row},
};

pub(in crate::desktop) use bamboo_ui_launch::history::last_failure;
use bamboo_ui_launch::history::*;

struct Preview {
    scroll: ScrollHandle,
    path: PathBuf,
    content: Option<Result<String, String>>,
}

#[derive(Default)]
pub(in crate::desktop) struct HistoryPage {
    pending_output: Option<Uuid>,
    instance: Option<ItemId>,
    data: Option<Result<Vec<Entry>, String>>,
    selected: Option<Uuid>,
    preview: Option<Preview>,
    records_scroll: ScrollHandle,
    refresh: usize,
    visible: usize,
    stats: Option<playtime::Stats>,
    deleting: bool,
    bundle: Option<bundle::PreviewPage>,
    #[cfg(not(target_os = "android"))]
    live: Option<live::Tail>,
    diagnosis: Option<(Uuid, Option<Diagnosis>)>,
}

impl HistoryPage {
    fn pop_subview(&mut self) -> bool {
        self.bundle.take().is_some()
            || self.preview.take().is_some()
            || self.selected.take().is_some()
    }

    pub(in crate::desktop) fn select_record(&mut self, id: Uuid) {
        self.bundle = None;
        self.selected = Some(id);
        self.pending_output = None;
        self.preview = None;
    }

    pub(in crate::desktop) fn select_output(&mut self, id: Uuid) {
        self.select_record(id);
        self.pending_output = Some(id);
    }
}

impl AppShell {
    pub(in crate::desktop) fn load_instance_logs(&mut self, id: ItemId, cx: &mut Context<Self>) {
        let Some(instance) = self
            .library
            .instance(id)
            .and_then(|item| item.directory.clone())
        else {
            return;
        };

        let page = &mut self.detail.logs;
        let refresh = page.refresh.wrapping_add(1);

        if page.instance != Some(id) {
            *page = HistoryPage {
                instance: Some(id),
                visible: RECORD_PAGE_SIZE,
                ..Default::default()
            };
        }

        page.refresh = refresh;
        let load = cx.background_executor().spawn(async move {
            (
                read_history(&instance).map_err(|error| error.to_string()),
                playtime::Stats::read(&instance).ok(),
            )
        });
        cx.spawn(async move |view, cx| {
            let (data, stats) = load.await;
            let _ = view.update(cx, |view, cx| {
                let page = &mut view.detail.logs;
                if page.instance == Some(id) && page.refresh == refresh {
                    if let Some(preview) = &page.preview
                        && !data
                            .as_ref()
                            .is_ok_and(|entries| entries.iter().any(|e| e.contains(&preview.path)))
                    {
                        page.preview = None;
                    }

                    page.data = Some(data);
                    page.stats = stats;
                    let output = page.pending_output.take().and_then(|id| {
                        let entries = page.data.as_ref()?.as_ref().ok()?;
                        let entry = entries.iter().find(|entry| entry.report.id == id)?;
                        let path = entry.output.clone().or_else(|| entry.game.clone())?;
                        Some((id, path))
                    });
                    view.analyze_record(cx);
                    if let Some((id, path)) = output {
                        view.preview_log(id, path, cx);
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(in crate::desktop) fn refresh_logs_if_visible(
        &mut self,
        id: ItemId,
        cx: &mut Context<Self>,
    ) {
        if self.route == Route::Detail(id) && self.detail.tab == DetailTab::Logs {
            self.load_instance_logs(id, cx);
        }
    }

    fn analyze_record(&mut self, cx: &mut Context<Self>) {
        let page = &mut self.detail.logs;
        let Some(Ok(entries)) = &page.data else {
            return;
        };

        let Some(entry) = entries
            .iter()
            .find(|e| Some(e.report.id) == page.selected)
            .or_else(|| entries.first())
        else {
            return;
        };

        let id = entry.report.id;

        if !matches!(entry.report.outcome, Outcome::Failed)
            || page.diagnosis.as_ref().is_some_and(|(key, _)| *key == id)
        {
            return;
        }

        page.diagnosis = None;
        let sources = [
            (CRASH, entry.crash.clone()),
            (GAME_LOG, entry.game.clone()),
            (OUTPUT_LOG, entry.output.clone()),
        ];
        let error = entry.report.error.clone().unwrap_or_default();
        let task = cx.background_executor().spawn(async move {
            let mut excerpts = Vec::new();
            for (name, path) in sources {
                if let Some(path) = path
                    && let Ok(text) = read_excerpt(&path, 256 * 1024, name == CRASH)
                {
                    excerpts.push((name, text));
                }
            }

            excerpts.push((REPORT, error));
            diagnostics::diagnose(excerpts.iter().map(|(name, text)| (*name, text.as_str())))
        });

        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |view, cx| {
                let page = &mut view.detail.logs;
                if let Some(Ok(entries)) = &page.data
                    && page
                        .selected
                        .or_else(|| entries.first().map(|e| e.report.id))
                        == Some(id)
                {
                    page.diagnosis = Some((id, result));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn confirm_log_removal(
        &mut self,
        instance: ItemId,
        selected: Option<Uuid>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let page = &self.detail.logs;
        if self.instance_busy(instance) || page.deleting || page.instance != Some(instance) {
            return;
        }

        let Some(Ok(entries)) = &page.data else {
            return;
        };

        let ids: Vec<_> = entries
            .iter()
            .filter(|e| selected.is_none_or(|id| id == e.report.id))
            .map(|e| e.report.id)
            .collect();

        if ids.is_empty() {
            return;
        }

        let title = if selected.is_some() {
            tr!("删除本次记录")
        } else {
            tr!("清空历史")
        };

        let message = tr_format!(
            "删除 {} 条启动记录及归档日志？游戏目录中的原始日志、崩溃报告和存档会保留。",
            ids.len()
        );
        self.confirm(
            title,
            message,
            vec![],
            tr!("删除"),
            ButtonVariant::Danger,
            window,
            cx,
            move |view, _, cx| {
                if view.instance_busy(instance)
                    || view.detail.logs.instance != Some(instance)
                    || view.detail.logs.deleting
                {
                    return;
                }

                let Some(root) = view
                    .library
                    .instance(instance)
                    .and_then(|i| i.directory.clone())
                else {
                    return;
                };

                view.detail.logs.deleting = true;
                cx.notify();
                let job = cx.background_executor().spawn(async move {
                    ids.into_iter().try_for_each(|id| delete_record(&root, id))
                });
                cx.spawn(async move |view, cx| {
                    let result = job.await;
                    let _ = view.update(cx, |view, cx| {
                        if let Err(error) = result {
                            view.notify_error(tr_format!("删除启动记录失败 - {}", error), cx);
                        } else {
                            view.notify_success(tr!("启动记录已删除"), cx);
                        }

                        if view.detail.logs.instance == Some(instance) {
                            let page = &mut view.detail.logs;
                            page.deleting = false;
                            page.preview = None;
                            page.selected = None;
                            page.diagnosis = None;
                            page.data = None;
                            reset_scroll(&view.detail.scroll);
                            view.load_instance_logs(instance, cx);
                        }

                        cx.notify();
                    });
                })
                .detach();
            },
        );
    }

    fn preview_log(&mut self, record: Uuid, path: PathBuf, cx: &mut Context<Self>) {
        reset_scroll(&self.detail.scroll);
        self.detail.logs.selected = Some(record);
        self.detail.logs.preview = Some(Preview {
            scroll: ScrollHandle::new(),
            path: path.clone(),
            content: None,
        });
        let load = cx.background_executor().spawn({
            let path = path.clone();
            async move {
                if path.ends_with(CRASH) {
                    read_excerpt(&path, PREVIEW_BYTES, true)
                } else {
                    read_tail(&path)
                }
                .map_err(|error| error.to_string())
            }
        });
        cx.spawn(async move |view, cx| {
            let content = load.await;
            let _ = view.update(cx, |view, cx| {
                if let Some(preview) = view
                    .detail
                    .logs
                    .preview
                    .as_mut()
                    .filter(|item| item.path == path)
                {
                    preview.content = Some(content);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub(in crate::desktop) fn instance_logs(
        &self,
        mut page: PageScaffold,
        id: ItemId,
        compact: bool,
        short: bool,
        cx: &Context<Self>,
    ) -> PageScaffold {
        let compact = compact && !self.appearance.staged;
        let history = &self.detail.logs;
        let showing_history = history.instance == Some(id) && history.bundle.is_none();
        let previewing = showing_history && history.preview.is_some();
        #[cfg(not(target_os = "android"))]
        let panel = match self.process_panel(id, cx) {
            Some((active, true)) if !previewing => {
                return page.fixed_body().body(active.flex_1().min_h_0());
            }
            Some((panel, false)) => Some(panel),
            _ => None,
        };
        if history.instance == Some(id) && history.bundle.is_some() {
            page.subpage(
                tr!("诊断包预览"),
                Button::back("bundle-back", tr!("启动记录")).on_click(cx.listener(
                    |view, _, _, cx| {
                        view.dismiss_history_subview(cx);
                    },
                )),
            );
        } else if compact && showing_history && history.selected.is_some() {
            let (title, parent) = if history.preview.is_some() {
                (tr!("日志"), tr!("启动检查"))
            } else {
                (tr!("启动检查"), tr!("启动记录"))
            };
            page.subpage(
                title,
                Button::back("history-back", parent).on_click(cx.listener(|view, _, _, cx| {
                    view.dismiss_history_subview(cx);
                })),
            );
        }
        let mut records = self.log_records(id, compact, cx);

        // Allow wrapped headers to scroll out of the way on small screens.
        let fixed = previewing && !short && !compact;

        if previewing && short && !compact {
            records = records.flex_none().h(gpui_kit::px(360.));
        }

        if showing_history
            && !(compact && history.selected.is_some())
            && let Some(summary) = history.stats.as_ref().and_then(|s| s.display(cx))
        {
            records = column()
                .when(fixed, |body| body.flex_1().min_h_0())
                .child(summary.flex_shrink_0())
                .child(records);
        }

        if previewing {
            let page = if fixed { page.fixed_body() } else { page };
            return page.body(records);
        }

        #[cfg(not(target_os = "android"))]
        if let Some(panel) = panel {
            return page.body(column().gap(SPACE_S3).child(panel).child(records));
        }

        page.body(records)
    }

    fn log_records(&self, id: ItemId, compact: bool, cx: &Context<Self>) -> Div {
        if self
            .library
            .instance(id)
            .is_none_or(|instance| instance.directory.is_none())
        {
            return column()
                .child(self.detail_section(IconName::Clock, tr!("启动记录"), cx))
                .child(self.detail_empty(IconName::ScrollText, tr!("暂无启动记录。"), cx));
        }

        let history = &self.detail.logs;
        let entries = match history
            .data
            .as_ref()
            .filter(|_| history.instance == Some(id))
        {
            None => {
                return div().child(loading_indicator(
                    "launch-history-loading",
                    tr!("正在读取启动记录"),
                    cx,
                ));
            }
            Some(Err(error)) => {
                return column()
                    .child(status(error.clone(), StatusTone::Danger, cx))
                    .child(
                        Button::new("retry-launch-history", tr!("重试"))
                            .tile()
                            .variant(ButtonVariant::Outline)
                            .on_click(
                                cx.listener(move |view, _, _, cx| view.load_instance_logs(id, cx)),
                            ),
                    );
            }
            Some(Ok(entries)) if entries.is_empty() => {
                return column()
                    .child(self.detail_section(IconName::Clock, tr!("启动记录"), cx))
                    .child(self.detail_empty(IconName::ScrollText, tr!("暂无启动记录。"), cx));
            }
            Some(Ok(entries)) => entries,
        };

        if let Some(page) = &history.bundle {
            return self.bundle_page(page, cx);
        }

        let selected = entries
            .iter()
            .find(|e| Some(e.report.id) == history.selected);
        let surface = self.appearance.workspace_surface(cx);
        let locked = self.instance_busy(id) || history.deleting;

        if !compact || selected.is_none() {
            let current = selected.unwrap_or(&entries[0]);
            let history_list = column()
                .when(!compact && !self.appearance.staged, |panel| {
                    panel.w(LAYOUT_DIALOG_WIDTH * 0.60).flex_shrink_0()
                })
                .gap(SPACE_S2)
                .child(
                    self.detail_section(IconName::Clock, tr!("启动记录"), cx)
                        .child(
                            Button::new("clear-history", tr!("清空历史"))
                                .tile()
                                .size(ControlSize::Small)
                                .variant(ButtonVariant::DangerOutline)
                                .state(ButtonState::disabled_if(locked))
                                .on_click(cx.listener(move |view, _, window, cx| {
                                    view.confirm_log_removal(id, None, window, cx)
                                })),
                        ),
                )
                .children(entries.iter().take(history.visible).map(|entry| {
                    let key = entry.report.id;
                    let time = entry.time();
                    let (label, tone) = if entry.crash.is_some() {
                        (tr!("游戏崩溃"), StatusTone::Danger)
                    } else {
                        entry.report.outcome.display()
                    };

                    Button::with_content(
                        key.to_string(),
                        format!("{time} - {label}"),
                        column()
                            .gap_0()
                            .child(TEXT_LABEL.apply(div().child(time)))
                            .child(TEXT_CAPTION.apply(status(label, tone, cx))),
                    )
                    .tile()
                    .full_width()
                    .variant(ButtonVariant::Ghost)
                    .padding(SPACE_S3, SPACE_S2)
                    .surface_opacity(surface.a)
                    .selected_row(!compact && key == current.report.id)
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.detail.logs.select_record(key);
                        view.analyze_record(cx);
                        reset_scroll(&view.detail.scroll);
                        cx.notify();
                    }))
                }))
                .children((history.visible < entries.len()).then(|| {
                    Button::new("reveal-launch-history", tr!("显示更多"))
                        .tile()
                        .variant(ButtonVariant::Outline)
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.detail.logs.visible += RECORD_PAGE_SIZE;
                            cx.notify();
                        }))
                }));

            if compact {
                return history_list;
            }

            let detail = self.launch_history_detail(id, current, compact, locked, cx);
            if self.appearance.staged {
                let height = history.visible.min(entries.len()).min(5) as f32 * 56. + 50.;
                let list = scrollable("log-records", &history.records_scroll, history_list)
                    .h(ui_length(gpui_kit::px(height)))
                    .when(history.preview.is_some(), |list| {
                        list.max_h(gpui_kit::relative(0.38))
                    })
                    .flex_shrink_0();

                return column()
                    .when(history.preview.is_some(), |body| body.flex_1().min_h_0())
                    .gap(SPACE_S3)
                    .child(list)
                    .child(detail);
            }

            if history.preview.is_some() {
                return row()
                    .flex_1()
                    .min_h_0()
                    .items_stretch()
                    .gap(SPACE_S4)
                    .child(
                        scrollable("log-records", &history.records_scroll, history_list)
                            .w(LAYOUT_DIALOG_WIDTH * 0.60)
                            .flex_shrink_0(),
                    )
                    .child(detail);
            }

            return row()
                .items_start()
                .gap(SPACE_S4)
                .child(history_list)
                .child(detail);
        }

        self.launch_history_detail(id, selected.unwrap_or(&entries[0]), compact, locked, cx)
    }

    fn launch_history_detail(
        &self,
        instance: ItemId,
        entry: &Entry,
        compact: bool,
        locked: bool,
        cx: &Context<Self>,
    ) -> Div {
        let report = &entry.report;
        let id = report.id;
        let (label, tone) = report.outcome.display();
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
        let sections = crate::design_system::tabs(
            "launch-record-tabs",
            &labels,
            selected,
            self.appearance.workspace_surface_opacity(),
            cx.listener(move |view, index: &usize, _, cx| {
                if *index == 0 {
                    view.detail.logs.preview = None;
                    reset_scroll(&view.detail.scroll);
                    cx.notify();
                } else if let Some(path) = paths.get(*index - 1) {
                    view.preview_log(id, path.clone(), cx);
                }
            }),
            cx,
        );
        let log_actions = row()
            .flex_wrap()
            .justify_between()
            .gap(SPACE_S2)
            .border_b(STROKE_DIVIDER)
            .border_color(self.appearance.workspace_divider(cx))
            .child(sections)
            .child(
                Button::new("export-diagnostics", tr!("导出诊断包"))
                    .tile()
                    .size(ControlSize::Small)
                    .variant(ButtonVariant::Outline)
                    .state(ButtonState::disabled_if(locked))
                    .on_click(
                        cx.listener(move |view, _, _, cx| view.prepare_bundle(instance, id, cx)),
                    ),
            );
        let detail = column()
            .when(
                !compact && (preview.is_some() || !self.appearance.staged),
                |p| p.flex_1(),
            )
            .min_h_0()
            .child(
                self.detail_section(IconName::ScrollText, entry.time(), cx)
                    .flex_shrink_0()
                    .child(
                        row()
                            .flex_wrap()
                            .gap(SPACE_S2)
                            .child(TEXT_CAPTION.apply(status(label, tone, cx))),
                    )
                    .child(
                        Button::new("delete-launch-record", tr!("删除本次记录"))
                            .tile()
                            .size(ControlSize::Small)
                            .variant(ButtonVariant::DangerOutline)
                            .state(ButtonState::disabled_if(locked))
                            .on_click(cx.listener(move |view, _, window, cx| {
                                view.confirm_log_removal(instance, Some(id), window, cx)
                            })),
                    ),
            )
            .child(log_actions.flex_shrink_0());

        if let Some(preview) = preview {
            return detail.child(self.log_preview(preview, compact, cx));
        }

        detail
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
                                                .size(ControlSize::Small)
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
            .child(self.history_checks(report, cx))
    }

    fn history_checks(&self, report: &Report, cx: &Context<Self>) -> Div {
        let colors = palette(cx);

        column()
            .gap_0()
            .children(
                report
                    .error
                    .as_ref()
                    .map(|error| status(error.clone(), StatusTone::Danger, cx)),
            )
            .child(configuration_row(tr!("JVM 选择"), report.java.clone(), cx))
            .child(configuration_row(
                tr!("检查方式"),
                if report.integrity {
                    tr!("大小与校验值")
                } else {
                    tr!("仅检查文件存在和大小")
                },
                cx,
            ))
            .children(report.checks.iter().enumerate().map(|(index, check)| {
                let (label, tone) = check.state.display();

                row()
                    .justify_between()
                    .py(SPACE_S1)
                    .when(index > 0, |row| {
                        row.border_t(STROKE_DIVIDER).border_color(colors.border)
                    })
                    .child(
                        column()
                            .flex_1()
                            .gap_0()
                            .child(TEXT_LABEL.apply(div().child(check.name.clone())))
                            .children(
                                (!check.detail.is_empty())
                                    .then(|| TEXT_CAPTION.apply(muted(check.detail.clone(), cx))),
                            ),
                    )
                    .child(TEXT_CAPTION.apply(status(label, tone, cx)).flex_shrink_0())
            }))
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

    fn log_preview(&self, preview: &Preview, compact: bool, cx: &Context<Self>) -> Div {
        let path = preview.path.clone();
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
        // A bounded log excerpt shares the page scroll on phones, so swiping over
        // the text can also bring the record controls back into view.
        let output = if compact {
            self.log_frame(cx)
                .child(self.log_text(tail).id("log-excerpt").role(Role::Log))
        } else {
            self.log_viewport("archived-log-preview", &preview.scroll, tail, cx)
                .flex_1()
        };

        column()
            .when(!compact, |log| log.flex_1())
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
                                    .size(ControlSize::Small)
                                    .variant(ButtonVariant::Outline)
                                    .on_click(move |_, _, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            copy.clone(),
                                        ))
                                    }),
                            )
                            .when(!cfg!(target_os = "android"), |row| {
                                row.child(
                                    Button::new("reveal-launch-log", tr!("打开所在目录"))
                                        .tile()
                                        .size(ControlSize::Small)
                                        .variant(ButtonVariant::Outline)
                                        .on_click(move |_, _, cx| cx.reveal_path(&path)),
                                )
                            }),
                    ),
            )
            .child(output)
    }

    fn log_text(&self, text: String) -> Div {
        TEXT_MONO.apply(div().min_w_0().p(SPACE_S3).child(text))
    }

    fn log_frame(&self, cx: &Context<Self>) -> Div {
        let colors = palette(cx);

        column()
            .min_h_0()
            .bg(colors.surface_raised)
            .g2(Curve::Panel)
            .overflow_hidden()
    }

    fn log_viewport(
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

    pub(in crate::desktop) fn dismiss_history_subview(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.detail.logs.pop_subview() {
            return false;
        }
        reset_scroll(&self.detail.scroll);
        cx.notify();
        true
    }
}

#[cfg(test)]
#[path = "../../../../test/ui/desktop/history_page.rs"]
mod tests;
