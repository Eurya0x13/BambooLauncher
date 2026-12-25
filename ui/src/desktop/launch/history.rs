mod bundle;
#[cfg(not(target_os = "android"))]
mod live;
#[cfg(not(target_os = "android"))]
mod records;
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
    Button, ButtonState, ButtonVariant, Continuous, ControlSize, Curve, IconName, PickerBar,
    StatusTone, loading_indicator, palette, scrollable, status, tokens::*,
};

use crate::minecraft::diagnostics::{self, Diagnosis};

use super::{PageScaffold, graphics_detail};
use crate::desktop::{
    app_shell::{AppShell, Route},
    instances::{DetailTab, detail_shadow},
    model::ItemId,
    widgets::{column, configuration_row, muted, reset_scroll, row},
};

pub(in crate::desktop) use bamboo_ui_launch::history::last_failure;
use bamboo_ui_launch::history::*;

const LOG_ACTION: ControlSize = if cfg!(target_os = "android") {
    ControlSize::Small
} else {
    ControlSize::Medium
};

fn source_strip(cx: &gpui_kit::App) -> Div {
    let c = palette(cx);
    row()
        .flex_wrap()
        .gap(SPACE_S1)
        .p(ui_length(SPACE_S1))
        .bg(if cfg!(target_os = "android") {
            c.control_surface()
        } else {
            c.floating_surface()
        })
        .when(!cfg!(target_os = "android"), |strip| {
            strip.rounded(RADIUS_PANEL).shadow(detail_shadow(c))
        })
        .g2(Curve::Panel)
}

fn record_outcome(entry: &Entry) -> (&'static str, StatusTone) {
    if entry.crash.is_some() {
        (tr!("游戏崩溃"), StatusTone::Danger)
    } else {
        entry.report.outcome.display()
    }
}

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
    archive_ids: Vec<Uuid>,
    selected: Option<Uuid>,
    preview: Option<Preview>,
    records_scroll: ScrollHandle,
    refresh: usize,
    #[cfg(not(target_os = "android"))]
    failures_only: bool,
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
        #[cfg(not(target_os = "android"))]
        {
            self.failures_only = false;
        }
        self.pick(id);
    }

    fn current<'a>(&self, entries: &'a [Entry]) -> Option<&'a Entry> {
        #[cfg(target_os = "android")]
        let mut visible = entries.iter();
        #[cfg(not(target_os = "android"))]
        let mut visible = entries.iter().filter(|entry| self.matches(entry));
        let first = visible.next()?;
        if let Some(id) = self.selected
            && first.report.id != id
        {
            return visible.find(|entry| entry.report.id == id).or(Some(first));
        }
        Some(first)
    }

    fn pick(&mut self, id: Uuid) {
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
                ..Default::default()
            };
        }

        page.refresh = refresh;
        let load = cx.background_executor().spawn(async move {
            (
                read_history_snapshot(&instance).map_err(|error| error.to_string()),
                playtime::Stats::read(&instance).ok(),
            )
        });
        cx.spawn(async move |view, cx| {
            let (data, stats) = load.await;
            let _ = view.update(cx, |view, cx| {
                let page = &mut view.detail.logs;
                if page.instance == Some(id) && page.refresh == refresh {
                    let data = data.map(|(entries, ids)| {
                        page.archive_ids = ids;
                        entries
                    });
                    if let Some(preview) = &page.preview
                        && !data
                            .as_ref()
                            .is_ok_and(|entries| entries.iter().any(|e| e.contains(&preview.path)))
                    {
                        page.preview = None;
                    }

                    if let Some(id) = page.selected
                        && let Ok(entries) = &data
                        && !entries.iter().any(|entry| entry.report.id == id)
                    {
                        page.selected = None;
                        page.bundle = None;
                        page.diagnosis = None;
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

        let Some(entry) = page.current(entries) else {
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
                        .current(entries)
                        .is_some_and(|entry| entry.report.id == id)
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

        let ids = match selected {
            Some(id) if entries.iter().any(|e| e.report.id == id) => vec![id],
            Some(_) => return,
            None => page.archive_ids.clone(),
        };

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

    #[cfg(target_os = "android")]
    fn clear_history_action(&self, trigger: Button, id: ItemId, cx: &Context<Self>) -> Button {
        trigger
            .variant(ButtonVariant::DangerOutline)
            .state(ButtonState::disabled_if(
                self.instance_busy(id) || self.detail.logs.deleting,
            ))
            .on_click(cx.listener(move |view, _, window, cx| {
                view.confirm_log_removal(id, None, window, cx)
            }))
    }

    fn delete_record_action(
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

    fn open_record(
        &mut self,
        record: Uuid,
        subpage: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if subpage {
            self.move_detail_page(SPACE_S3, window, cx);
        }
        self.detail.logs.pick(record);
        self.analyze_record(cx);
        reset_scroll(&self.detail.scroll);
        cx.notify();
    }

    /// Logs in the phone panel beside the scene. Records and bundles keep their
    /// back action above the scrolling body.
    #[cfg(target_os = "android")]
    fn stage_logs(&self, page: PageScaffold, id: ItemId, cx: &Context<Self>) -> PageScaffold {
        let history = &self.detail.logs;
        let records = self.log_records(id, true, cx);
        let entries = match &history.data {
            Some(Ok(entries)) if history.instance == Some(id) => entries.as_slice(),
            _ => &[],
        };
        let entry = history
            .current(entries)
            .filter(|entry| Some(entry.report.id) == history.selected);

        let heading = if history.instance == Some(id) && history.bundle.is_some() {
            let parent = if history.preview.is_some() {
                tr!("日志")
            } else {
                tr!("启动检查")
            };
            let title = TEXT_LABEL.apply(div().child(tr!("诊断包预览")));
            Some(self.stage_log_heading("bundle-back", parent, title, cx))
        } else {
            entry.map(|entry| {
                let parent = if history.preview.is_some() {
                    tr!("启动检查")
                } else {
                    tr!("启动记录")
                };
                let (label, tone) = record_outcome(entry);
                let title = column()
                    .gap_0()
                    .child(TEXT_LABEL.apply(div().child(entry.time())))
                    .child(TEXT_CAPTION.apply(status(label, tone, cx)));
                let locked = self.instance_busy(id) || history.deleting;

                self.stage_log_heading("history-back", parent, title, cx)
                    .child(self.delete_record_action(id, entry.report.id, locked, cx))
            })
        };
        if heading.is_some() {
            // The top padding leaves room for the focus ring of the first control.
            return page
                .body_header(heading)
                .body(div().pt(ui_length(SPACE_S1)).child(records));
        }

        let summary = self.stage_history_summary(id, entries.len(), cx);
        let line = palette(cx).divider();
        let records = div()
            .when(summary.is_some(), |list| {
                list.border_t(STROKE_DIVIDER).border_color(line)
            })
            .child(records);
        page.track_scroll(&history.records_scroll).body(
            column()
                .gap(ui_length(SPACE_S2))
                .pt(ui_length(SPACE_S2))
                .children(summary)
                .child(records),
        )
    }

    #[cfg(target_os = "android")]
    fn stage_log_heading(
        &self,
        id: &'static str,
        parent: &'static str,
        title: Div,
        cx: &Context<Self>,
    ) -> Div {
        let back = Button::icon_only(id, parent, IconName::ArrowLeft)
            .variant(ButtonVariant::Ghost)
            .on_click(cx.listener(|view, _, window, cx| {
                view.dismiss_history_subview(window, cx);
            }));

        row()
            .pt(ui_length(SPACE_TIGHT))
            .gap(SPACE_S1)
            .child(div().flex_shrink_0().child(back))
            .child(
                div()
                    .id("page-title")
                    .role(Role::Heading)
                    .aria_level(1)
                    .flex_1()
                    .min_w_0()
                    .child(title),
            )
    }

    /// The record count and play time, with the clear action beside them.
    #[cfg(target_os = "android")]
    fn stage_history_summary(&self, id: ItemId, count: usize, cx: &Context<Self>) -> Option<Div> {
        let history = &self.detail.logs;
        let stats = history
            .stats
            .as_ref()
            .filter(|_| history.instance == Some(id))
            .and_then(|stats| stats.display(cx));
        if count == 0 && stats.is_none() {
            return None;
        }

        let clear = (count > 0).then(|| {
            let trigger = Button::icon_only("clear-history", tr!("清空历史"), IconName::Trash);
            div()
                .flex_shrink_0()
                .child(self.clear_history_action(trigger, id, cx))
        });
        let total = (count > 0).then(|| TEXT_CAPTION.apply(muted(tr_format!("{} 个", count), cx)));
        let title = row()
            .gap(SPACE_S2)
            .child(TEXT_LABEL.apply(div().child(tr!("启动记录"))))
            .children(total);
        // Three figures do not fit on one line here. Wrap whole figures, not their text.
        let stats = stats.map(|stats| stats.flex_wrap().gap_x(SPACE_S3).gap_y(SPACE_S0));

        Some(
            row()
                .gap(SPACE_S2)
                .child(
                    column()
                        .flex_1()
                        .min_w_0()
                        .gap(ui_length(SPACE_MICRO))
                        .child(title)
                        .children(stats),
                )
                .children(clear),
        )
    }

    /// The time and the outcome share a row on PC. In the phone panel they stack.
    #[cfg(target_os = "android")]
    fn stage_records(&self, entries: &[Entry], cx: &Context<Self>) -> Div {
        let c = palette(cx);
        let rows = entries.iter().map(|entry| {
            let key = entry.report.id;
            let time = entry.time();
            let (label, tone) = record_outcome(entry);
            let name = format!("{time} - {label}");
            let text = column()
                .gap_0()
                .child(TEXT_LABEL.apply(div().child(time)))
                .child(TEXT_CAPTION.apply(status(label, tone, cx)));

            Button::animated(key.to_string(), name, 180, move |f| {
                Self::stage_row(c, f, false, None, text, IconName::ChevronRight)
            })
            .full_width()
            .focus_inside(Curve::Control)
            .on_click(cx.listener(move |view, _, window, cx| {
                view.open_record(key, true, window, cx);
            }))
        });

        self.stage_rows(rows, cx)
    }

    pub(in crate::desktop) fn instance_logs(
        &self,
        mut page: PageScaffold,
        id: ItemId,
        compact: bool,
        short: bool,
        cx: &Context<Self>,
    ) -> PageScaffold {
        // A phone presents one scrollable list or one record, never nested scroll regions.
        let compact = compact && (cfg!(target_os = "android") || !self.appearance.staged);
        #[cfg(target_os = "android")]
        if self.appearance.staged && compact {
            return self.stage_logs(page, id, cx);
        }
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
            let parent = if history.preview.is_some() {
                tr!("日志")
            } else if compact {
                tr!("启动检查")
            } else {
                tr!("启动记录")
            };
            page.subpage(
                tr!("诊断包预览"),
                Button::back("bundle-back", parent).on_click(cx.listener(|view, _, window, cx| {
                    view.dismiss_history_subview(window, cx);
                })),
            );
        } else if !compact && self.appearance.staged && previewing {
            page.subpage(
                tr!("日志"),
                Button::back("history-back", tr!("启动记录")).on_click(cx.listener(
                    |view, _, window, cx| {
                        view.dismiss_history_subview(window, cx);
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
                Button::back("history-back", parent).on_click(cx.listener(
                    |view, _, window, cx| {
                        view.dismiss_history_subview(window, cx);
                    },
                )),
            );
        }
        let mut records = self.log_records(id, compact, cx);

        // Allow wrapped headers to scroll out of the way on small screens.
        let fixed = previewing && !short && !compact;

        if previewing && short && !compact {
            records = records.flex_none().h(METRIC_HISTORY_LIMIT);
        }

        if showing_history
            && !(self.appearance.staged && previewing)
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
        let empty = || {
            let message = self.detail_empty(IconName::ScrollText, tr!("暂无启动记录。"), cx);
            if cfg!(target_os = "android") && !self.appearance.staged {
                column()
                    .child(self.detail_section(IconName::Clock, tr!("启动记录"), cx))
                    .child(message)
            } else {
                message
            }
        };
        if self
            .library
            .instance(id)
            .is_none_or(|instance| instance.directory.is_none())
        {
            return empty();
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
            Some(Ok(entries)) if entries.is_empty() => return empty(),
            Some(Ok(entries)) => entries,
        };

        if let Some(page) = &history.bundle {
            return self.bundle_page(page, cx);
        }

        let current = history.current(entries);
        let selected = current.filter(|entry| Some(entry.report.id) == history.selected);
        let surface = self.appearance.workspace_surface(cx);
        let locked = self.instance_busy(id) || history.deleting;

        #[cfg(target_os = "android")]
        if self.appearance.staged && compact && selected.is_none() {
            return self.stage_records(entries, cx);
        }

        if !compact || selected.is_none() {
            #[cfg(not(target_os = "android"))]
            let Some(current) = current else {
                return column()
                    .child(self.record_filters(id, locked, cx))
                    .child(self.detail_empty(IconName::ScrollText, tr!("没有失败记录。"), cx));
            };
            #[cfg(target_os = "android")]
            let current = current.unwrap_or(&entries[0]);
            if self.appearance.staged && !compact && history.preview.is_some() {
                return self.launch_history_detail(id, current, false, locked, cx);
            }
            let items = entries.iter();
            #[cfg(not(target_os = "android"))]
            let items = items.filter(|entry| history.matches(entry));
            let rows = items.clone().take(4).count();
            #[cfg(not(target_os = "android"))]
            let heading = self.record_filters(id, locked, cx);
            #[cfg(target_os = "android")]
            let heading = {
                let clear = Button::new("clear-history", tr!("清空历史")).tile();
                row()
                    .justify_between()
                    .child(TEXT_ACTION.apply(div().child(tr!("启动记录"))))
                    .child(self.clear_history_action(clear, id, cx))
            };
            let history_list = column()
                .gap(if self.appearance.staged {
                    SPACE_S0
                } else {
                    SPACE_S2
                })
                .children(items.map(|entry| {
                    let key = entry.report.id;
                    let time = entry.time();
                    let (label, tone) = record_outcome(entry);
                    let name = format!("{time} - {label}");
                    let line = TEXT_LABEL.apply(div().child(time));
                    let outcome = TEXT_CAPTION.apply(status(label, tone, cx));
                    let active = !compact && key == current.report.id;
                    let button = if self.appearance.staged {
                        let c = palette(cx);
                        PickerBar::item(
                            Button::animated(key.to_string(), name, 150, move |f| {
                                let fill = if active {
                                    c.surface_selected
                                } else {
                                    c.floating_surface()
                                };
                                row()
                                    .w_full()
                                    .h(ui_length(TOOLBAR_FIELD_HEIGHT))
                                    .px(SPACE_S3)
                                    .justify_between()
                                    .bg(c.state_layer(fill, f.hover, f.depth))
                                    .g2(Curve::Control)
                                    .child(line)
                                    .child(row().gap(SPACE_S2).child(outcome))
                            })
                            .selected_in_content(active),
                        )
                    } else {
                        Button::with_content(
                            key.to_string(),
                            name,
                            column().gap_0().child(line).child(outcome),
                        )
                        .tile()
                        .full_width()
                        .variant(ButtonVariant::Ghost)
                        .padding(SPACE_S3, SPACE_S2)
                        .surface_opacity(surface.a)
                        .selected_row(active)
                    };
                    button.on_click(cx.listener(move |view, _, window, cx| {
                        view.open_record(key, compact, window, cx);
                    }))
                }));

            if self.appearance.staged {
                let height = PickerBar::height() * rows as f32;
                let list = scrollable("log-records", &history.records_scroll, history_list)
                    .h(ui_length(height))
                    .flex_shrink_0();
                return column()
                    .gap(SPACE_S3)
                    .child(heading)
                    .child(list)
                    .child(self.launch_history_detail(id, current, false, locked, cx));
            }
            let history_list = column()
                .gap(SPACE_S2)
                .when(!compact, |panel| {
                    panel.w(LAYOUT_DIALOG_WIDTH * 0.60).flex_shrink_0()
                })
                .child(heading)
                .child(history_list);
            if compact {
                return history_list;
            }

            let detail = self.launch_history_detail(id, current, compact, locked, cx);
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
        let (label, tone) = if !cfg!(target_os = "android") && entry.crash.is_some() {
            (tr!("游戏崩溃"), StatusTone::Danger)
        } else {
            report.outcome.display()
        };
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
        let choose = cx.listener(move |view, index: &usize, window, cx| {
            if view.detail.logs.preview.is_some() != (*index != 0) {
                let offset = if *index == 0 { -SPACE_S3 } else { SPACE_S3 };
                view.move_detail_page(offset, window, cx);
            }
            if *index == 0 {
                view.detail.logs.preview = None;
                reset_scroll(&view.detail.scroll);
                cx.notify();
            } else if let Some(path) = paths.get(*index - 1) {
                view.preview_log(id, path.clone(), cx);
            }
        });
        #[cfg(target_os = "android")]
        let sections = {
            let items: Vec<_> = labels.into_iter().map(|label| (None, label)).collect();
            let tabs = crate::design_system::segmented(
                "launch-record-tabs",
                tr!("日志"),
                &items,
                selected,
                choose,
                cx,
            );
            row().child(tabs.max_w_full().overflow_x_scroll())
        };
        #[cfg(not(target_os = "android"))]
        let sections = {
            let choose = std::rc::Rc::new(choose);
            source_strip(cx).children(labels.into_iter().enumerate().map(|(index, text)| {
                let choose = choose.clone();
                Button::new(("launch-record-tabs", index), text)
                    .variant(ButtonVariant::Ghost)
                    .selected_row(selected == index)
                    .on_click(move |_, window, cx| choose(&index, window, cx))
            }))
        };

        let export = Button::new("export-diagnostics", tr!("导出诊断包"))
            .tile()
            .size(ControlSize::Medium)
            .variant(ButtonVariant::Outline)
            .state(ButtonState::disabled_if(locked))
            .on_click(cx.listener(move |view, _, window, cx| {
                view.move_detail_page(SPACE_S3, window, cx);
                view.prepare_bundle(instance, id, cx);
            }));
        // The phone panel names the record above the scrolling body. Export joins the content.
        let (heading, export) = if self.phone_stage() {
            (None, Some(export))
        } else {
            let delete = self.delete_record_action(instance, id, locked, cx);
            let outcome = TEXT_CAPTION.apply(status(label, tone, cx));
            let heading = row()
                .justify_between()
                .flex_wrap()
                .gap(SPACE_S2)
                .child(
                    column()
                        .gap_0()
                        .child(TEXT_H3.apply(div().child(entry.time())))
                        .child(outcome),
                )
                .child(row().gap(SPACE_S2).child(export).child(delete));
            (Some(heading), None)
        };
        let detail = column()
            .when(
                !compact && (preview.is_some() || !self.appearance.staged),
                |p| p.flex_1(),
            )
            .min_h_0()
            .children(heading.map(|heading| heading.flex_shrink_0()))
            .child(sections.flex_shrink_0());

        if let Some(preview) = preview {
            return detail.child(self.log_preview(preview, compact, export, cx));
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
            .children(export.map(|export| export.full_width()))
            .child(self.history_checks(report, cx))
    }

    /// Whether the logs share the panel width of the phone settings form.
    fn phone_stage(&self) -> bool {
        cfg!(target_os = "android") && self.appearance.staged
    }

    fn history_checks(&self, report: &Report, cx: &Context<Self>) -> Div {
        let colors = palette(cx);
        let stage = self.phone_stage();
        let method = if report.integrity {
            tr!("大小与校验值")
        } else {
            tr!("仅检查文件存在和大小")
        };
        // A Java path needs the whole line in the phone panel.
        let fact = |label: &'static str, value: String| {
            column()
                .gap_0()
                .py(ui_length(SPACE_S1))
                .child(muted(label, cx).text_size(ui_length(TEXT_MICRO.size)))
                .child(TEXT_LABEL.apply(div().child(value)))
        };

        column()
            .gap_0()
            .when(!cfg!(target_os = "android"), |checks| {
                checks
                    .bg(colors.floating_surface())
                    .rounded(RADIUS_PANEL)
                    .shadow(detail_shadow(colors))
                    .g2(Curve::Panel)
                    .px(SPACE_S4)
                    .py(SPACE_S2)
            })
            .children(
                report
                    .error
                    .as_ref()
                    .map(|error| status(error.clone(), StatusTone::Danger, cx)),
            )
            .when_else(
                stage,
                |checks| {
                    checks
                        .child(fact(tr!("JVM 选择"), report.java.to_string()))
                        .child(
                            fact(tr!("检查方式"), method.to_owned())
                                .border_t(STROKE_DIVIDER)
                                .border_color(colors.divider()),
                        )
                },
                |checks| {
                    checks
                        .child(configuration_row(tr!("JVM 选择"), report.java.clone(), cx))
                        .child(configuration_row(tr!("检查方式"), method, cx))
                },
            )
            .children(report.checks.iter().enumerate().map(|(index, check)| {
                let (label, tone) = check.state.display();
                let name = if cfg!(target_os = "android") {
                    check.name.as_str()
                } else {
                    crate::i18n::text(&check.name)
                };

                row()
                    .justify_between()
                    .py(SPACE_S1)
                    .when(index > 0 || stage, |row| {
                        row.border_t(STROKE_DIVIDER).border_color(colors.divider())
                    })
                    .child(
                        column()
                            .flex_1()
                            .when(stage, |text| text.min_w_0())
                            .gap_0()
                            .child(TEXT_LABEL.apply(div().child(name.to_owned())))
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

    fn log_preview(
        &self,
        preview: &Preview,
        compact: bool,
        export: Option<Button>,
        cx: &Context<Self>,
    ) -> Div {
        let path = preview.path.clone();
        let copy_size = if export.is_some() {
            ControlSize::Medium
        } else {
            LOG_ACTION
        };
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
                            .children(export)
                            .child(
                                Button::new("copy-launch-log-preview", tr!("复制"))
                                    .tile()
                                    .size(copy_size)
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
                                        .size(LOG_ACTION)
                                        .variant(ButtonVariant::Outline)
                                        .on_click(move |_, _, cx| cx.reveal_path(&path)),
                                )
                            }),
                    ),
            )
            .child(output)
    }

    fn log_text(&self, text: String) -> Div {
        TEXT_MONO
            .apply(div().min_w_0().p(SPACE_S3).child(text))
            .when(self.phone_stage(), |text| {
                text.text_size(ui_length(TEXT_MICRO.size))
                    .line_height(ui_length(TEXT_MICRO.line_height))
            })
    }

    fn log_frame(&self, cx: &Context<Self>) -> Div {
        let colors = palette(cx);
        // The phone panel is already a floating surface.
        let fill = if self.phone_stage() {
            colors.control_surface()
        } else {
            colors.floating_surface()
        };

        column()
            .min_h_0()
            .bg(fill)
            .when(!cfg!(target_os = "android"), |frame| {
                frame.rounded(RADIUS_PANEL).shadow(detail_shadow(colors))
            })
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

    pub(in crate::desktop) fn dismiss_history_subview(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.detail.logs.pop_subview() {
            return false;
        }

        self.move_detail_page(-SPACE_S3, window, cx);
        reset_scroll(&self.detail.scroll);
        cx.notify();
        true
    }
}

#[cfg(test)]
#[path = "../../../../test/ui/desktop/history_page.rs"]
mod tests;
