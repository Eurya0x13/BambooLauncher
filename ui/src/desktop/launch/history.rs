mod bundle;
#[cfg(not(target_os = "android"))]
mod live;
mod playtime;
use std::{
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::Arc,
    time::SystemTime,
};

use chrono::{Local, Utc};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    BackgroundExecutor, ClipboardItem, Context, Div, InteractiveElement as _, ParentElement as _,
    Role, ScrollHandle, StatefulInteractiveElement as _, Styled as _, Window, div,
};
use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;
use uuid::Uuid;

use crate::design_system::{
    Button, ButtonState, ButtonVariant, ControlSize, IconName, StatusTone, loading_indicator,
    palette, scrollable, status, tokens::*,
};

use crate::minecraft::diagnostics::{self, Diagnosis};

use super::{
    CheckResult, LaunchSession, LaunchState, PHASES, PageScaffold, graphics_detail, phase_name,
};
use crate::desktop::{
    app_shell::{AppShell, Route},
    instances::DetailTab,
    model::ItemId,
    store,
    widgets::{column, configuration_row, muted, reset_scroll, row},
};

const PREVIEW_BYTES: u64 = 32 * 1024;
const RECORD_PAGE_SIZE: usize = 20;
const REPORT: &str = "report.json";
const OUTPUT_LOG: &str = "launcher.log";
const CRASH: &str = "crash.txt";
const GAME_LOG: &str = "minecraft.log";

#[derive(Serialize, Deserialize)]
pub(super) struct Report {
    id: Uuid,
    started: i64,
    outcome: Outcome,
    java: String,
    integrity: bool,
    checks: Vec<Check>,
    warnings: Vec<String>,
    #[serde(default)]
    graphics: Vec<String>,
    #[serde(default)]
    graphics_runtime: Vec<String>,
    error: Option<String>,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Outcome {
    Preparing,
    Started,
    Exited,
    Stopped,
    Cancelled,
    Failed,
}

impl Outcome {
    fn display(self) -> (&'static str, StatusTone) {
        match self {
            Self::Preparing => (tr!("启动检查进行中"), StatusTone::Neutral),
            Self::Started => (tr!("Minecraft 已启动"), StatusTone::Success),
            Self::Exited => (tr!("Minecraft 已正常退出"), StatusTone::Success),
            Self::Stopped => (tr!("已结束游戏"), StatusTone::Neutral),
            Self::Cancelled => (tr!("已取消启动"), StatusTone::Neutral),
            Self::Failed => (tr!("启动失败"), StatusTone::Danger),
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Check {
    name: String,
    detail: String,
    state: CheckState,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum CheckState {
    Passed,
    Skipped,
    Failed,
    NotRun,
}

impl CheckState {
    fn display(&self) -> (&'static str, StatusTone) {
        match self {
            Self::Passed => (tr!("已完成"), StatusTone::Success),
            Self::Skipped => (tr!("已跳过"), StatusTone::Neutral),
            Self::Failed => (tr!("未通过"), StatusTone::Danger),
            Self::NotRun => (tr!("未执行"), StatusTone::Neutral),
        }
    }
}

#[derive(PartialEq, Eq)]
struct Stamp {
    length: u64,
    modified: Option<SystemTime>,
}

fn stamp(path: &Path) -> Option<Stamp> {
    let file = fs::symlink_metadata(path).ok()?;

    file.is_file().then(|| Stamp {
        length: file.len(),
        modified: file.modified().ok(),
    })
}

struct SourceLog {
    path: PathBuf,
    before: Option<Stamp>,
    destination: &'static str,
}

impl SourceLog {
    fn new(path: PathBuf, destination: &'static str) -> Self {
        let before = stamp(&path);

        Self {
            path,
            before,
            destination,
        }
    }

    fn archive(&self, directory: &Path) -> io::Result<()> {
        let Some(current) = stamp(&self.path) else {
            return Ok(());
        };

        if Some(&current) == self.before.as_ref() {
            return Ok(());
        }

        fs::create_dir_all(directory)?;
        let mut stage = NamedTempFile::new_in(directory)?;
        io::copy(&mut File::open(&self.path)?, &mut stage)?;
        stage.as_file().sync_all()?;
        stage.persist(directory.join(self.destination))?;

        Ok(())
    }
}

pub(super) struct Capture {
    pub(super) clock: playtime::Clock,
    instance: PathBuf,
    directory: PathBuf,
    pub(super) id: Uuid,
    started: i64,
    logs: [SourceLog; 2],
    crashes: PathBuf,
}

pub(in crate::desktop) fn last_played(instance: &Path) -> Option<i64> {
    playtime::Stats::read(instance)
        .ok()
        .map(|s| s.last_start)
        .filter(|n| *n > 0)
}

fn history_directory(instance: &Path) -> PathBuf {
    instance.join("logs").join("history")
}

impl Capture {
    pub(super) fn new(instance: &Path, content: &Path) -> Self {
        let id = Uuid::new_v4();

        Self {
            directory: history_directory(instance).join(id.to_string()),
            instance: instance.to_owned(),
            clock: playtime::Clock::default(),
            id,
            started: Utc::now().timestamp_millis(),
            crashes: content.join("game/crash-reports"),
            logs: [
                SourceLog::new(crate::minecraft::launch::log_path(instance), OUTPUT_LOG),
                SourceLog::new(
                    content.join("game").join("logs").join("latest.log"),
                    GAME_LOG,
                ),
            ],
        }
    }

    pub(super) fn report(&self, session: &LaunchSession) -> Report {
        let outcome = match session.state {
            LaunchState::Preparing | LaunchState::Cancelling => Outcome::Preparing,
            LaunchState::Running => Outcome::Started,
            LaunchState::Exited => Outcome::Exited,
            LaunchState::Stopped => Outcome::Stopped,
            LaunchState::Cancelled => Outcome::Cancelled,
            LaunchState::Failed => Outcome::Failed,
        };
        let mut checks: Vec<_> = PHASES
            .into_iter()
            .map(|phase| {
                let (state, detail) = match &session.completed[phase as usize] {
                    Some(CheckResult::Passed(detail)) => (CheckState::Passed, detail.as_str()),
                    Some(CheckResult::Skipped(detail)) => (CheckState::Skipped, detail.as_str()),
                    None if session.phase == Some(phase)
                        && session.state == LaunchState::Failed =>
                    {
                        (CheckState::Failed, "")
                    }
                    None => (CheckState::NotRun, ""),
                };

                Check {
                    name: phase_name(phase).to_owned(),
                    detail: detail.to_owned(),
                    state,
                }
            })
            .collect();

        if let Some(repair) = &session.loader_repair {
            checks.push(Check {
                name: tr!("修复模组加载器").to_owned(),
                detail: repair.version.clone(),
                state: if repair.finished {
                    CheckState::Passed
                } else {
                    CheckState::Failed
                },
            });
        }

        Report {
            id: self.id,
            started: self.started,
            outcome,
            java: session.java.clone(),
            integrity: session.integrity,
            checks,
            warnings: session.warnings.clone(),
            graphics: session.graphics.clone(),
            graphics_runtime: session.graphics_runtime.clone(),
            error: session.error.clone(),
        }
    }

    pub(super) async fn persist(
        self: &Arc<Self>,
        report: Report,
        executor: &BackgroundExecutor,
    ) -> Option<String> {
        let directory = self.directory.clone();
        let capture = self.clone();
        let result = executor
            .spawn(async move {
                fs::create_dir_all(&directory)?;
                store::write(&directory.join(REPORT), &report)?;
                capture.clock.save(&capture.instance, report.id)
            })
            .await;

        result
            .err()
            .map(|error| tr_format!("无法保存启动记录 - {error:#}", error = error))
    }

    fn archive_crash(&self) -> io::Result<()> {
        let files = match fs::read_dir(&self.crashes) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            files => files?,
        };
        let start = SystemTime::UNIX_EPOCH + std::time::Duration::from_millis(self.started as u64);
        let end = SystemTime::now();
        let mut latest = None;

        for file in files {
            let file = file?;
            let name = file.file_name();
            let name = name.to_string_lossy();

            if !name.starts_with("crash-")
                || !name.ends_with(".txt")
                || !file.file_type()?.is_file()
            {
                continue;
            }

            let modified = file.metadata()?.modified()?;
            if (start..=end).contains(&modified)
                && latest.as_ref().is_none_or(|(time, _)| *time < modified)
            {
                latest = Some((modified, file.path()));
            }
        }

        if let Some((_, path)) = latest {
            SourceLog {
                path,
                before: None,
                destination: CRASH,
            }
            .archive(&self.directory)?;
        }

        Ok(())
    }

    pub(super) async fn copy_logs(
        self: &Arc<Self>,
        game_spawned: bool,
        failed: bool,
        executor: &BackgroundExecutor,
    ) -> Option<String> {
        let capture = Arc::clone(self);
        let errors = executor
            .spawn(async move {
                let mut errors = capture
                    .logs
                    .iter()
                    .take(if game_spawned { capture.logs.len() } else { 1 })
                    .filter_map(|log| {
                        log.archive(&capture.directory)
                            .err()
                            .map(|error| error.to_string())
                    })
                    .collect::<Vec<_>>();

                if game_spawned
                    && failed
                    && let Err(error) = capture.archive_crash()
                {
                    errors.push(error.to_string());
                }

                errors
            })
            .await;
        (!errors.is_empty()).then(|| tr_format!("无法归档游戏日志 - {}", errors.join(" - ")))
    }
}

struct Entry {
    report: Report,
    output: Option<PathBuf>,
    game: Option<PathBuf>,
    crash: Option<PathBuf>,
}

impl Entry {
    fn contains(&self, path: &Path) -> bool {
        [
            self.output.as_deref(),
            self.game.as_deref(),
            self.crash.as_deref(),
        ]
        .contains(&Some(path))
    }
}

fn read_history(instance: &Path) -> io::Result<Vec<Entry>> {
    let directories = match fs::read_dir(history_directory(instance)) {
        Ok(directories) => directories,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut entries = Vec::new();

    for directory in directories {
        let directory = directory?;
        if !directory.file_type()?.is_dir() {
            continue;
        }

        let path = directory.path();
        let report = match File::open(path.join(REPORT)) {
            Ok(file) => match serde_json::from_reader::<_, Report>(io::BufReader::new(file)) {
                Ok(report) if directory.file_name() == report.id.to_string().as_str() => report,
                Ok(_) | Err(_) => {
                    log::warn!("Ignoring invalid launch history at {}", path.display());
                    continue;
                }
            },
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        let output = path.join(OUTPUT_LOG);
        let game = path.join(GAME_LOG);
        let crash = path.join(CRASH);

        entries.push(Entry {
            report,
            output: stamp(&output).map(|_| output),
            game: stamp(&game).map(|_| game),
            crash: stamp(&crash).map(|_| crash),
        });
    }

    entries
        .sort_unstable_by_key(|entry| std::cmp::Reverse((entry.report.started, entry.report.id)));

    Ok(entries)
}

pub(in crate::desktop) fn last_failure(instance: &Path) -> io::Result<Option<(Uuid, String)>> {
    Ok(read_history(instance)?
        .into_iter()
        .find(|e| matches!(e.report.outcome, Outcome::Failed))
        .map(|e| (e.report.id, e.time())))
}

// Only remove known launcher-owned files from the confirmed set of records.
// Never recursively delete an instance directory or follow redirected history paths.
fn checked_record(instance: &Path, id: Uuid) -> io::Result<(PathBuf, Report)> {
    let mut path = instance.to_owned();
    for component in ["logs", "history", &id.to_string()] {
        path.push(component);
        let meta = fs::symlink_metadata(&path)?;
        if !meta.is_dir() || meta.is_symlink() {
            return Err(io::ErrorKind::InvalidInput.into());
        }

        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt as _;

            if meta.file_attributes() & 0x400 != 0 {
                return Err(io::ErrorKind::InvalidInput.into());
            }
        }
    }

    if stamp(&path.join(REPORT)).is_none() {
        return Err(io::ErrorKind::InvalidData.into());
    }

    let report: Report = serde_json::from_reader(io::BufReader::new(
        File::open(path.join(REPORT))?.take(2 * 1024 * 1024),
    ))?;

    if report.id != id {
        return Err(io::ErrorKind::InvalidData.into());
    }

    Ok((path, report))
}

fn delete_record(instance: &Path, id: Uuid) -> io::Result<()> {
    let (path, _) = checked_record(instance, id)?;
    let names = [OUTPUT_LOG, GAME_LOG, CRASH, REPORT];

    for item in fs::read_dir(&path)? {
        let item = item?;
        if !item.file_type()?.is_file() || !names.iter().any(|name| item.file_name() == *name) {
            return Err(io::ErrorKind::InvalidData.into());
        }
    }

    for name in names {
        match fs::remove_file(path.join(name)) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => (),
            result => result?,
        }
    }

    fs::remove_dir(path)
}

impl Entry {
    fn time(&self) -> String {
        chrono::DateTime::from_timestamp_millis(self.report.started)
            .map(|date| {
                date.with_timezone(&Local)
                    .format("%Y-%m-%d %H:%M:%S")
                    .to_string()
            })
            .unwrap_or_default()
    }
}

struct Preview {
    scroll: ScrollHandle,
    path: PathBuf,
    content: Option<Result<String, String>>,
}

fn read_tail(path: &Path) -> io::Result<String> {
    read_excerpt(path, PREVIEW_BYTES, false).map(|text| diagnostics::log::preview(&text, &Local))
}

fn read_excerpt(path: &Path, limit: u64, head: bool) -> io::Result<String> {
    let mut file = File::open(path)?;
    let start = if head {
        0
    } else {
        file.metadata()?.len().saturating_sub(limit)
    };

    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::new();
    file.take(limit).read_to_end(&mut bytes)?;

    let visible = if start == 0 {
        bytes.as_slice()
    } else {
        bytes
            .iter()
            .position(|byte| *byte == b'\n')
            .map_or(bytes.as_slice(), |offset| &bytes[offset + 1..])
    };

    Ok(String::from_utf8_lossy(visible).into_owned())
}

#[derive(Default)]
pub(in crate::desktop) struct HistoryPage {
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
        self.preview = None;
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
                    view.analyze_record(cx);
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
                .child(self.detail_section("01", tr!("启动记录"), cx))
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
                    .child(self.detail_section("01", tr!("启动记录"), cx))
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
                .when(!compact, |panel| {
                    panel.w(LAYOUT_DIALOG_WIDTH * 0.60).flex_shrink_0()
                })
                .gap(SPACE_S2)
                .child(
                    self.detail_section("01", tr!("启动记录"), cx).child(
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
                    let (label, tone) = entry.report.outcome.display();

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
            .when(!compact, |panel| panel.flex_1())
            .min_h_0()
            .child(
                self.detail_section("02", entry.time(), cx)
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
            .border(STROKE_DIVIDER)
            .border_color(colors.border)
            .when(!self.appearance.has_backdrop(), |log| log.bg(colors.canvas))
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
#[path = "../../../../test/ui/desktop/launch_history.rs"]
mod tests;
