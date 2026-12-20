pub mod playtime;

use super::{CheckResult, LaunchSession, LaunchState, PHASES, phase_name};
use bamboo_design::design_system::{StatusTone, tokens::*};
use bamboo_minecraft::minecraft::diagnostics;
use bamboo_ui_store::store;
use bamboo_ui_widgets::{muted, row};
use chrono::{Local, Utc};
use gpui_kit::{App, BackgroundExecutor, Div, ParentElement as _, Styled as _};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::Arc,
    time::SystemTime,
};
use tempfile::NamedTempFile;
use uuid::Uuid;

pub const PREVIEW_BYTES: u64 = 32 * 1024;
pub const RECORD_PAGE_SIZE: usize = 20;
pub const REPORT: &str = "report.json";
pub const OUTPUT_LOG: &str = "launcher.log";
pub const CRASH: &str = "crash.txt";
pub const GAME_LOG: &str = "minecraft.log";

#[derive(Serialize, Deserialize)]
pub struct Report {
    pub id: Uuid,
    pub started: i64,
    pub outcome: Outcome,
    pub java: String,
    pub integrity: bool,
    pub checks: Vec<Check>,
    pub warnings: Vec<String>,
    #[serde(default)]
    pub graphics: Vec<String>,
    #[serde(default)]
    pub graphics_runtime: Vec<String>,
    pub error: Option<String>,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Preparing,
    Started,
    Exited,
    Stopped,
    Cancelled,
    Failed,
}

impl Outcome {
    pub fn display(self) -> (&'static str, StatusTone) {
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
pub struct Check {
    pub name: String,
    pub detail: String,
    pub state: CheckState,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckState {
    Passed,
    Skipped,
    Failed,
    NotRun,
}

impl CheckState {
    pub fn display(&self) -> (&'static str, StatusTone) {
        match self {
            Self::Passed => (tr!("已完成"), StatusTone::Success),
            Self::Skipped => (tr!("已跳过"), StatusTone::Neutral),
            Self::Failed => (tr!("未通过"), StatusTone::Danger),
            Self::NotRun => (tr!("未执行"), StatusTone::Neutral),
        }
    }
}

#[derive(PartialEq, Eq)]
pub struct Stamp {
    pub length: u64,
    pub modified: Option<SystemTime>,
}

pub fn stamp(path: &Path) -> Option<Stamp> {
    let file = fs::symlink_metadata(path).ok()?;

    file.is_file().then(|| Stamp {
        length: file.len(),
        modified: file.modified().ok(),
    })
}

struct SourceLog {
    pub path: PathBuf,
    pub before: Option<Stamp>,
    pub destination: &'static str,
}

impl SourceLog {
    pub fn new(path: PathBuf, destination: &'static str) -> Self {
        let before = stamp(&path);

        Self {
            path,
            before,
            destination,
        }
    }

    pub fn archive(&self, directory: &Path) -> io::Result<()> {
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

pub struct Capture {
    pub clock: playtime::Clock,
    instance: PathBuf,
    directory: PathBuf,
    pub id: Uuid,
    started: i64,
    logs: [SourceLog; 2],
    crashes: PathBuf,
}

pub fn last_played(instance: &Path) -> Option<i64> {
    playtime::Stats::read(instance)
        .ok()
        .map(|s| s.last_start)
        .filter(|n| *n > 0)
}

fn history_directory(instance: &Path) -> PathBuf {
    instance.join("logs").join("history")
}

impl Capture {
    pub fn new(instance: &Path, content: &Path) -> Self {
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

    pub fn report(&self, session: &LaunchSession) -> Report {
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

    pub async fn persist(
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

    pub async fn copy_logs(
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

pub struct Entry {
    pub report: Report,
    pub output: Option<PathBuf>,
    pub game: Option<PathBuf>,
    pub crash: Option<PathBuf>,
}

impl Entry {
    pub fn contains(&self, path: &Path) -> bool {
        [
            self.output.as_deref(),
            self.game.as_deref(),
            self.crash.as_deref(),
        ]
        .contains(&Some(path))
    }
}

pub fn read_history(instance: &Path) -> io::Result<Vec<Entry>> {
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

pub fn last_failure(instance: &Path) -> io::Result<Option<(Uuid, String)>> {
    Ok(read_history(instance)?
        .into_iter()
        .find(|e| matches!(e.report.outcome, Outcome::Failed))
        .map(|e| (e.report.id, e.time())))
}

// Only remove known launcher-owned files from the confirmed set of records.
// Never recursively delete an instance directory or follow redirected history paths.
pub fn checked_record(instance: &Path, id: Uuid) -> io::Result<(PathBuf, Report)> {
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

pub fn delete_record(instance: &Path, id: Uuid) -> io::Result<()> {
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
    pub fn time(&self) -> String {
        chrono::DateTime::from_timestamp_millis(self.report.started)
            .map(|date| {
                date.with_timezone(&Local)
                    .format("%Y-%m-%d %H:%M:%S")
                    .to_string()
            })
            .unwrap_or_default()
    }
}

pub fn read_tail(path: &Path) -> io::Result<String> {
    read_excerpt(path, PREVIEW_BYTES, false).map(|text| diagnostics::log::preview(&text, &Local))
}

pub fn read_excerpt(path: &Path, limit: u64, head: bool) -> io::Result<String> {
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

#[cfg(test)]
#[path = "../../../test/ui/desktop/launch_history.rs"]
mod tests;
