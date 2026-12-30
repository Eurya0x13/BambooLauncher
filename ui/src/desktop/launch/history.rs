mod bundle;
#[cfg(not(target_os = "android"))]
mod live;
mod records;
mod report;
mod view;
use view::source_strip;

#[cfg(test)]
use std::fs;
use std::{
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

use gpui_kit::{
    Context, Div, ParentElement as _, ScrollHandle, Styled as _, Window, div,
    prelude::FluentBuilder as _,
};
use uuid::Uuid;

use crate::{
    design_system::{
        Button, ButtonState, ButtonVariant, ControlSize, StatusTone, loading_indicator, palette,
        status, tokens::*,
    },
    minecraft::diagnostics::{self, Diagnosis},
};

use super::{PageScaffold, graphics_detail};
use crate::desktop::{
    app_shell::{AppShell, Route},
    instances::DetailTab,
    model::ItemId,
    widgets::{column, muted, reset_scroll, row},
};

pub(in crate::desktop) use bamboo_ui_launch::history::last_failure;
use bamboo_ui_launch::history::*;
use bamboo_ui_widgets::log::LogState;

const LOG_ACTION: ControlSize = ControlSize::Medium;

struct Preview {
    scroll: LogState,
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
    // Back navigation follows the rendered panel even after the window is resized.
    split: std::cell::Cell<bool>,
    refresh: usize,
    failures_only: bool,
    folds: report::Folds,
    stats: Option<playtime::Stats>,
    deleting: bool,
    bundle: Option<bundle::PreviewPage>,
    #[cfg(not(target_os = "android"))]
    live: Option<live::Tail>,
    diagnosis: Option<(Uuid, Option<Diagnosis>)>,
}

impl HistoryPage {
    pub(in crate::desktop) fn split_visible(&self) -> bool {
        self.split.get()
    }

    fn pop_subview(&mut self) -> bool {
        self.bundle.take().is_some()
            || self.preview.take().is_some()
            || (!self.split.get() && self.selected.take().is_some())
    }

    pub(in crate::desktop) fn select_record(&mut self, id: Uuid) {
        self.failures_only = false;
        self.pick(id);
    }

    fn current<'a>(&self, entries: &'a [Entry]) -> Option<&'a Entry> {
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
        if self.selected != Some(id) {
            self.folds = Default::default();
        }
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
                        page.folds = Default::default();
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
                            page.folds = Default::default();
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
            scroll: LogState::new(),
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

    fn open_record(&mut self, record: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        if !self.detail.logs.split.get() {
            self.move_detail_page(SPACE_S3, window, cx);
        }
        self.detail.logs.pick(record);
        self.analyze_record(cx);
        reset_scroll(&self.detail.scroll);
        cx.notify();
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
