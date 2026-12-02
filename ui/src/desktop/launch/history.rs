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
    Role, StatefulInteractiveElement as _, Styled as _, div,
};
use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;
use uuid::Uuid;

use crate::design_system::{
    Button, ButtonVariant, ControlSize, StatusTone, loading_indicator, palette, status, tokens::*,
};

use super::{CheckResult, LaunchSession, LaunchState, PHASES, graphics_detail, phase_name};
use crate::desktop::{
    app_shell::{AppShell, Route},
    instances::DetailTab,
    model::ItemId,
    store,
    widgets::{column, configuration_row, empty, muted, reset_scroll, row},
};

const PREVIEW_BYTES: u64 = 32 * 1024;
const RECORD_PAGE_SIZE: usize = 20;
const REPORT: &str = "report.json";
const OUTPUT_LOG: &str = "launcher.log";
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
    Cancelled,
    Failed,
}

impl Outcome {
    fn display(self) -> (&'static str, StatusTone) {
        match self {
            Self::Preparing => (tr!("启动检查进行中"), StatusTone::Neutral),
            Self::Started => (tr!("Minecraft 已启动"), StatusTone::Success),
            Self::Exited => (tr!("Minecraft 已正常退出"), StatusTone::Success),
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
    let file = fs::metadata(path).ok()?;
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
    directory: PathBuf,
    id: Uuid,
    started: i64,
    logs: [SourceLog; 2],
}

fn history_directory(instance: &Path) -> PathBuf {
    instance.join("logs").join("history")
}

impl Capture {
    pub(super) fn new(instance: &Path, content: &Path) -> Self {
        let id = Uuid::new_v4();
        Self {
            directory: history_directory(instance).join(id.to_string()),
            id,
            started: Utc::now().timestamp_millis(),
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
        let result = executor
            .spawn(async move {
                fs::create_dir_all(&directory)?;
                store::write(&directory.join(REPORT), &report)
            })
            .await;
        result
            .err()
            .map(|error| tr_format!("无法保存启动记录 - {error:#}", error = error))
    }

    pub(super) async fn copy_logs(
        self: &Arc<Self>,
        game_started: bool,
        executor: &BackgroundExecutor,
    ) -> Option<String> {
        let capture = Arc::clone(self);
        let errors = executor
            .spawn(async move {
                capture
                    .logs
                    .iter()
                    .take(if game_started { capture.logs.len() } else { 1 })
                    .filter_map(|log| {
                        log.archive(&capture.directory)
                            .err()
                            .map(|error| error.to_string())
                    })
                    .collect::<Vec<_>>()
            })
            .await;
        (!errors.is_empty()).then(|| tr_format!("无法归档游戏日志 - {}", errors.join(" - ")))
    }
}

struct Entry {
    report: Report,
    output: Option<PathBuf>,
    game: Option<PathBuf>,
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
        entries.push(Entry {
            report,
            output: output.is_file().then_some(output),
            game: game.is_file().then_some(game),
        });
    }
    entries
        .sort_unstable_by_key(|entry| std::cmp::Reverse((entry.report.started, entry.report.id)));
    Ok(entries)
}

struct Preview {
    path: PathBuf,
    content: Option<Result<String, String>>,
}

fn read_tail(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let start = file.metadata()?.len().saturating_sub(PREVIEW_BYTES);
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::new();
    file.take(PREVIEW_BYTES).read_to_end(&mut bytes)?;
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
    refresh: usize,
    visible: usize,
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
        let load = cx
            .background_executor()
            .spawn(async move { read_history(&instance).map_err(|error| error.to_string()) });
        cx.spawn(async move |view, cx| {
            let data = load.await;
            let _ = view.update(cx, |view, cx| {
                let page = &mut view.detail.logs;
                if page.instance == Some(id) && page.refresh == refresh {
                    page.data = Some(data);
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

    fn preview_log(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        reset_scroll(&self.detail.scroll);
        self.detail.logs.preview = Some(Preview {
            path: path.clone(),
            content: None,
        });
        let load = cx.background_executor().spawn({
            let path = path.clone();
            async move { read_tail(&path).map_err(|error| error.to_string()) }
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

    pub(in crate::desktop) fn instance_logs(&self, id: ItemId, cx: &Context<Self>) -> Div {
        if self
            .library
            .instance(id)
            .is_none_or(|instance| instance.directory.is_none())
        {
            return div().child(empty(tr!("暂无启动记录。"), cx));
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
                return div().child(empty(tr!("暂无启动记录。"), cx));
            }
            Some(Ok(entries)) => entries,
        };
        let selected = entries
            .iter()
            .find(|entry| Some(entry.report.id) == history.selected)
            .unwrap_or_else(|| &entries[0]);
        let surface = self.appearance.workspace_surface(cx);
        let history_list = self
            .workspace_panel(cx)
            .w(LAYOUT_DIALOG_WIDTH * 0.55)
            .flex_shrink_0()
            .gap(SPACE_S2)
            .child(TEXT_H3.apply(div().child(tr!("启动记录"))))
            .children(entries.iter().take(history.visible).map(|entry| {
                let id = entry.report.id;
                let time = chrono::DateTime::from_timestamp_millis(entry.report.started)
                    .map(|date| {
                        date.with_timezone(&Local)
                            .format("%Y-%m-%d %H:%M:%S")
                            .to_string()
                    })
                    .unwrap_or_default();
                let (label, tone) = entry.report.outcome.display();
                Button::with_content(
                    id.to_string(),
                    time.clone(),
                    column()
                        .gap_0()
                        .child(div().child(time))
                        .child(TEXT_CAPTION.apply(status(label, tone, cx))),
                )
                .tile()
                .full_width()
                .variant(ButtonVariant::Outline)
                .selected_on_panel(id == selected.report.id, surface)
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.detail.logs.selected = Some(id);
                    view.detail.logs.preview = None;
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
        row()
            .items_start()
            .gap(SPACE_S4)
            .child(history_list)
            .child(self.launch_history_detail(selected, cx))
    }

    fn launch_history_detail(&self, entry: &Entry, cx: &Context<Self>) -> Div {
        let report = &entry.report;
        let (label, tone) = report.outcome.display();
        let preview = self.detail.logs.preview.as_ref().filter(|item| {
            entry.output.as_ref() == Some(&item.path) || entry.game.as_ref() == Some(&item.path)
        });
        let surface = self.appearance.workspace_surface(cx);
        let log_actions = row()
            .flex_wrap()
            .gap(SPACE_S2)
            .child(
                Button::new("view-launch-checks", tr!("启动检查"))
                    .tile()
                    .size(ControlSize::Small)
                    .variant(ButtonVariant::Outline)
                    .selected_on_panel(preview.is_none(), surface)
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.detail.logs.preview = None;
                        reset_scroll(&view.detail.scroll);
                        cx.notify();
                    })),
            )
            .children(
                [
                    ("view-launch-output", tr!("启动输出"), entry.output.as_ref()),
                    ("view-minecraft-log", tr!("游戏日志"), entry.game.as_ref()),
                ]
                .into_iter()
                .filter_map(|(id, label, path)| path.map(|path| (id, label, path.clone())))
                .map(|(id, label, path)| {
                    Button::new(id, label)
                        .tile()
                        .size(ControlSize::Small)
                        .variant(ButtonVariant::Outline)
                        .selected_on_panel(preview.is_some_and(|item| item.path == path), surface)
                        .on_click(
                            cx.listener(move |view, _, _, cx| view.preview_log(path.clone(), cx)),
                        )
                }),
            );
        self.workspace_panel(cx)
            .flex_1()
            .min_w_0()
            .child(
                row()
                    .flex_wrap()
                    .justify_between()
                    .child(log_actions)
                    .child(TEXT_CAPTION.apply(status(label, tone, cx))),
            )
            .child(preview.map_or_else(
                || self.history_checks(report, cx),
                |preview| self.log_preview(preview, cx),
            ))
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

    fn log_preview(&self, preview: &Preview, cx: &Context<Self>) -> Div {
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
        let colors = palette(cx);
        let copy = tail.clone();
        column()
            .min_w_0()
            .child(
                row()
                    .justify_between()
                    .flex_wrap()
                    .child(
                        TEXT_CAPTION.apply(muted(tr!("预览日志末尾 - 完整日志保存在实例目录"), cx)),
                    )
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
            .child(
                TEXT_MONO.apply(
                    div()
                        .id("archived-log-preview")
                        .role(Role::Log)
                        .min_w_0()
                        .border(STROKE_DIVIDER)
                        .border_color(colors.border)
                        .when(!self.appearance.has_backdrop(), |log| log.bg(colors.canvas))
                        .p(SPACE_S3)
                        .child(tail),
                ),
            )
    }
}

#[cfg(test)]
#[path = "../../../../test/ui/desktop/launch_history.rs"]
mod tests;
