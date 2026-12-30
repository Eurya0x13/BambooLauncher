#[macro_use]
extern crate bamboo_i18n;

pub mod history;

use bamboo_design::design_system::{
    Button, ButtonVariant, Continuous, Curve, IconName, StatusTone, disclosure_body,
    loading_spinner, palette, progress, sized_icon, status, tokens::*,
};
use bamboo_install::{Progress, Stage};
use bamboo_launch::launch::{self, LaunchControl, Phase};
use bamboo_ui_model::{Route, model::ItemId};
use bamboo_ui_widgets::{Dispatch, column, muted, row, settings::SettingRow};
use gpui_kit::{App, Div, ParentElement as _, Styled as _, div, prelude::FluentBuilder as _};
use std::{
    path::{Path, PathBuf},
    time::Instant,
};

pub const PHASES: [Phase; 6] = [
    Phase::Java,
    Phase::Files,
    Phase::Assets,
    Phase::Graphics,
    Phase::Language,
    Phase::Start,
];

pub fn phase_name(phase: Phase) -> &'static str {
    match phase {
        Phase::Java => tr!("JVM 检查"),
        Phase::Files => tr!("游戏文件完整性"),
        Phase::Assets => tr!("游戏资源完整性"),
        Phase::Graphics => tr!("图形兼容性"),
        Phase::Language => tr!("同步游戏语言"),
        Phase::Start => tr!("启动游戏进程"),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LaunchState {
    Preparing,
    Cancelling,
    Running,
    Exited,
    Stopped,
    Cancelled,
    Failed,
}

impl LaunchState {
    pub fn is_active(self) -> bool {
        matches!(self, Self::Preparing | Self::Cancelling | Self::Running)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Preparing => tr!("正在准备游戏"),
            Self::Cancelling => tr!("正在取消启动"),
            Self::Running => tr!("游戏运行中"),
            Self::Exited => tr!("Minecraft 已正常退出"),
            Self::Stopped => tr!("已结束游戏"),
            Self::Cancelled => tr!("已取消启动"),
            Self::Failed => tr!("启动失败"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum RepairStage {
    Download,
    Verify,
    Done,
}

pub struct Repair {
    pub file: String,
    pub bytes: u64,
    pub total: Option<u64>,
    pub stage: RepairStage,
    pub completed: usize,
}

pub struct LoaderRepair {
    pub version: String,
    pub processor: Option<String>,
    pub finished: bool,
}

pub struct FileCheck {
    pub count: usize,
    pub total: Option<usize>,
    pub file: Option<String>,
}

impl FileCheck {
    pub fn label(&self) -> String {
        match self.total {
            Some(total) => tr_format!("已检查 {} / {} 个文件", self.count, total),
            None => tr_format!("已检查 {} 个文件", self.count),
        }
    }
}

pub enum CheckResult {
    Passed(String),
    Skipped(String),
}

impl CheckResult {
    pub fn detail(&self) -> &str {
        match self {
            Self::Passed(detail) | Self::Skipped(detail) => detail,
        }
    }
}

#[derive(Clone, Default)]
pub struct Overrides {
    pub server: Option<bamboo_multiplayer::multiplayer::ServerAddress>,
    pub exclusions: Option<launch::safe::Exclusions>,
    pub account: Option<uuid::Uuid>,
}

pub struct LaunchSession {
    pub record_id: uuid::Uuid,
    pub origin: Route,
    pub overrides: Overrides,
    pub directory: PathBuf,
    pub game_dir: PathBuf,
    pub java: String,
    pub java_progress: Option<Progress>,
    pub integrity: bool,
    pub state: LaunchState,
    pub process_spawned: bool,
    pub command: Option<&'static str>,
    #[cfg(not(target_os = "android"))]
    pub process: Option<LaunchControl>,
    pub control: Option<LaunchControl>,
    pub phase: Option<Phase>,
    pub completed: [Option<CheckResult>; PHASES.len()],
    pub completed_at: [Option<Instant>; PHASES.len()],
    pub phase_started: [Option<Instant>; PHASES.len()],
    pub checked: Option<FileCheck>,
    pub repair: [Option<Repair>; PHASES.len()],
    pub loader_repair: Option<LoaderRepair>,
    pub expanded: [bool; PHASES.len()],
    pub warnings: Vec<String>,
    pub graphics: Vec<String>,
    pub graphics_runtime: Vec<String>,
    pub error: Option<String>,
}

impl LaunchSession {
    pub fn progress_counts(&self) -> (usize, usize) {
        let mut completed = self.completed.iter().flatten().count();
        let mut total = PHASES.len();

        if let Some(repair) = &self.loader_repair {
            total += 1;
            completed += usize::from(repair.finished);
        }

        for repair in self.repair.iter().flatten() {
            total += 2;
            completed += match repair.stage {
                RepairStage::Download => 0,
                RepairStage::Verify => 1,
                RepairStage::Done => 2,
            };
        }

        (completed, total)
    }

    pub fn fail(&mut self, error: String) {
        self.state = LaunchState::Failed;
        self.control = None;
        self.error = Some(error);
    }

    pub fn label(&self) -> &'static str {
        if self.state.is_active()
            && let Some(label) = self.command
        {
            return label;
        }

        if self.state != LaunchState::Preparing {
            return self.state.label();
        }

        match self
            .phase
            .and_then(|phase| self.repair[phase as usize].as_ref())
            .map(|repair| repair.stage)
        {
            Some(RepairStage::Download) => tr!("正在下载异常文件"),
            Some(RepairStage::Verify) => tr!("正在复检新文件"),
            _ => match self.phase {
                Some(Phase::Java) => self
                    .java_progress
                    .as_ref()
                    .map_or(tr!("正在检查 JVM"), |progress| progress.stage.label()),
                Some(Phase::Files)
                    if self
                        .loader_repair
                        .as_ref()
                        .is_some_and(|repair| !repair.finished) =>
                {
                    tr!("正在修复加载器")
                }
                Some(Phase::Files) => tr!("正在检查游戏文件"),
                Some(Phase::Assets) => tr!("正在检查游戏资源"),
                Some(Phase::Graphics) => tr!("正在检查图形配置"),
                Some(Phase::Language) => tr!("正在同步游戏语言"),
                Some(Phase::Start) if self.process_spawned => tr!("正在等待游戏就绪"),
                Some(Phase::Start) => tr!("正在启动"),
                None => self.state.label(),
            },
        }
    }
}

#[derive(Clone)]
pub enum Action {
    Back(ItemId),
    Cancel(ItemId),
    Retry(ItemId, Route, Overrides),
    Logs(ItemId, Route, uuid::Uuid),
    Accounts,
    CopyLog(PathBuf),
    Toggle(ItemId, Phase),
}

impl LaunchSession {
    pub fn phase_fraction(&self) -> Option<f32> {
        let phase = self.phase?;
        let i = phase as usize;
        if self.state != LaunchState::Preparing || self.completed[i].is_some() {
            return None;
        }

        let portion = if let Some(repair) = &self.repair[i]
            && repair.stage != RepairStage::Done
        {
            let total = repair.total.filter(|n| *n != 0)?;
            (repair.stage == RepairStage::Download).then(|| repair.bytes as f32 / total as f32)
        } else if phase == Phase::Java {
            self.java_progress.as_ref()?.fraction()
        } else if matches!(phase, Phase::Files | Phase::Assets) {
            if phase == Phase::Files && self.loader_repair.as_ref().is_some_and(|r| !r.finished) {
                return None;
            }

            let check = self.checked.as_ref()?;
            let total = check.total.filter(|n| *n != 0)?;
            Some(check.count as f32 / total as f32)
        } else {
            None
        };

        portion.map(|n| n.clamp(0., 1.))
    }

    pub fn current_step(&self) -> String {
        let Some(phase) = self.phase else {
            return self.label().into();
        };
        if self.state != LaunchState::Preparing {
            return self.label().into();
        }

        if let Some(repair) = &self.repair[phase as usize] {
            match repair.stage {
                RepairStage::Download => {
                    return format!(
                        "{} · {}",
                        self.label(),
                        byte_progress(repair.bytes, repair.total)
                    );
                }
                RepairStage::Verify => return self.label().into(),
                RepairStage::Done => {}
            }
        }

        if phase == Phase::Java
            && let Some(progress) = &self.java_progress
            && progress.stage == Stage::JavaFiles
        {
            let total = (progress.total_bytes > 0).then_some(progress.total_bytes);
            return format!(
                "{} · {}",
                self.label(),
                byte_progress(progress.bytes, total)
            );
        }

        if phase == Phase::Files && self.loader_repair.as_ref().is_some_and(|r| !r.finished) {
            return self.label().into();
        }

        self.checked
            .as_ref()
            .map(FileCheck::label)
            .unwrap_or_else(|| self.label().into())
    }

    fn step_detail(
        &self,
        phase: Phase,
        outcome: &CheckResult,
        log: Option<&Path>,
        cx: &App,
    ) -> Div {
        let mut fields = vec![(tr!("检查结果"), outcome.detail().to_owned())];
        match phase {
            Phase::Java => fields.push((tr!("JVM 选择"), self.java.clone())),
            Phase::Files | Phase::Assets => fields.push((
                tr!("检查方式"),
                if self.integrity {
                    tr!("大小与校验值")
                } else {
                    tr!("仅检查文件存在和大小")
                }
                .to_owned(),
            )),
            Phase::Graphics | Phase::Language => {}
            Phase::Start => {
                fields.push((tr!("游戏目录"), self.game_dir.display().to_string()));

                if let Some(log) = log {
                    fields.push((tr!("启动日志"), log.display().to_string()));
                }
            }
        }

        column()
            .gap(SPACE_S2)
            .px(SPACE_S3)
            .pb(SPACE_S2)
            .children(fields.into_iter().map(|(label, value)| {
                column()
                    .gap_0()
                    .child(TEXT_LABEL.apply(div().child(label)))
                    .child(TEXT_CAPTION.apply(muted(value, cx)))
            }))
            .when(
                phase == Phase::Graphics && !self.graphics_runtime.is_empty(),
                |details| {
                    details.child(graphics_detail(
                        tr!("游戏实际渲染"),
                        &self.graphics_runtime,
                        cx,
                    ))
                },
            )
            .when(
                phase == Phase::Graphics && !self.graphics.is_empty(),
                |details| {
                    details.child(graphics_detail(tr!("Vulkan 驱动探测"), &self.graphics, cx))
                },
            )
    }

    fn step_time(&self, i: usize) -> Option<String> {
        let elapsed = self.completed_at[i]?.saturating_duration_since(self.phase_started[i]?);
        let seconds = elapsed.as_secs_f32();
        if seconds < 0.1 {
            return Some("< 0.1 s".to_owned());
        }

        Some(tr_format!("{} 秒", format!("{seconds:.1}")))
    }

    fn substeps(&self, phase: Phase, mut list: Div, cx: &App) -> Div {
        let extra = |name: &'static str, detail: String| {
            column()
                .gap_0()
                .px(SPACE_S3)
                .pb(SPACE_S2)
                .child(TEXT_LABEL.apply(div().child(name)))
                .child(TEXT_CAPTION.apply(muted(detail, cx)))
        };

        if phase == Phase::Files
            && let Some(loader) = &self.loader_repair
        {
            let label = if loader.finished {
                tr!("已完成")
            } else {
                loader.processor.as_deref().unwrap_or(self.label())
            };
            list = list.child(extra(
                tr!("修复模组加载器"),
                format!("{} · {label}", loader.version),
            ));
        }

        if let Some(repair) = &self.repair[phase as usize] {
            let (name, detail) = match repair.stage {
                RepairStage::Download => (tr!("重新下载异常文件"), repair.file.to_owned()),
                RepairStage::Verify => (tr!("复检已下载文件"), repair.file.to_owned()),
                RepairStage::Done => (
                    tr!("复检已下载文件"),
                    tr_format!("已修复 {} 个文件", repair.completed),
                ),
            };
            list = list.child(extra(name, detail));
        }

        list
    }

    pub fn steps(
        &self,
        id: ItemId,
        log: Option<&Path>,
        actions: &Dispatch<Action>,
        cx: &App,
    ) -> Div {
        let c = palette(cx);
        let (completed, total) = self.progress_counts();
        let mut list = column()
            .gap(SPACE_S1)
            .children(
                self.warnings
                    .iter()
                    .map(|message| status(message.clone(), StatusTone::Warning, cx)),
            )
            .child(TEXT_LABEL.apply(muted(
                tr_format!(
                    "已完成 {completed} / {total} 项",
                    completed = completed,
                    total = total
                ),
                cx,
            )))
            .child(progress(
                "launch-total-progress",
                tr!("启动总进度"),
                completed as f32 / total as f32,
                cx,
            ));

        for phase in PHASES {
            let i = phase as usize;
            let name = phase_name(phase);
            let result = &self.completed[i];
            let current = self.phase == Some(phase) && result.is_none();
            let active = current && self.state == LaunchState::Preparing;
            let failed = current && self.state == LaunchState::Failed;
            let expanded = self.expanded[i];
            let mut marker = div().size(ICON_SMALL).flex_shrink_0();
            let summary = if let Some(outcome) = result {
                match outcome {
                    CheckResult::Skipped(_) => {
                        marker = marker
                            .text_color(c.text_muted)
                            .child(sized_icon(IconName::Minus, ICON_SMALL));
                        tr!("已跳过").to_owned()
                    }
                    CheckResult::Passed(detail) => {
                        marker = marker
                            .text_color(c.accent_ink)
                            .child(sized_icon(IconName::Check, ICON_SMALL));
                        detail.clone()
                    }
                }
            } else if current {
                if active {
                    marker = marker.child(loading_spinner(ICON_SMALL, cx));
                } else if failed {
                    marker = marker
                        .text_color(c.danger)
                        .child(sized_icon(IconName::CircleX, ICON_SMALL));
                }

                self.current_step()
            } else {
                String::new()
            };

            let label = if active {
                self.phase_fraction().map(|n| format!("{:.0}%", n * 100.))
            } else {
                self.step_time(i)
            };
            let caption =
                (!summary.is_empty()).then(|| TEXT_CAPTION.apply(muted(summary, cx).truncate()));
            // Reserve the summary line throughout the fold. Only the text moves,
            // so the arrow rotates about a stationary center under the pointer.
            let content = move |amount: f32| {
                let title = div().child(name).when(caption.is_some(), |title| {
                    title
                        .relative()
                        .top(ui_length(TEXT_CAPTION.line_height * (amount * 0.5)))
                });
                let labels = column()
                    .flex_1()
                    .min_w_0()
                    .gap_0()
                    .child(title)
                    .children(caption.map(|line| line.opacity(1. - amount)));
                row()
                    .w_full()
                    .p(SPACE_S2)
                    .gap(SPACE_S2)
                    .when(active, |r| r.bg(c.surface_selected).g2(Curve::Control))
                    .child(marker)
                    .child(labels)
                    .children(label)
            };

            if let Some(outcome) = result {
                let hint = if expanded {
                    tr_format!("收起{}详情", name)
                } else {
                    tr_format!("展开{}详情", name)
                };
                let arrow = SettingRow::arrow(("launch-step-arrow", i), expanded);
                let toggle = actions.click(Action::Toggle(id, phase));
                let detail = self.step_detail(phase, outcome, log, cx);
                let group = disclosure_body(("launch-step-body", i), Some(detail))
                    .expanded(expanded)
                    .header(move |amount| {
                        let face = content(amount).child(arrow);
                        let button = Button::with_content(("launch-step-detail", i), hint, face)
                            .tile()
                            .full_width()
                            .variant(ButtonVariant::Ghost)
                            .on_click(toggle);
                        div().w_full().child(button)
                    });
                list = list.child(group);
            } else {
                list = list.child(content(0.));

                if active {
                    let file = match phase {
                        Phase::Java => self.java_progress.as_ref().and_then(|p| p.file.as_ref()),
                        Phase::Files | Phase::Assets => {
                            self.checked.as_ref().and_then(|check| check.file.as_ref())
                        }
                        _ => None,
                    };
                    if let Some(file) = file
                        && self.repair[i]
                            .as_ref()
                            .is_none_or(|r| r.stage == RepairStage::Done)
                    {
                        list = list.child(TEXT_CAPTION.apply(muted(file.clone(), cx).px(SPACE_S3)));
                    }
                }
            }

            list = self.substeps(phase, list, cx);
        }

        list
    }
}

pub fn graphics_detail(title: &str, details: &[String], cx: &App) -> Div {
    column()
        .gap(SPACE_S1)
        .pt(SPACE_S2)
        .child(TEXT_LABEL.apply(div().child(title.to_owned())))
        .children(
            details
                .iter()
                .map(|detail| TEXT_CAPTION.apply(muted(detail.clone(), cx))),
        )
}

fn byte_progress(bytes: u64, total: Option<u64>) -> String {
    let mib = |size| size as f64 / (1024. * 1024.);

    total.map_or_else(
        || tr_format!("已接收 {:.2} MiB", mib(bytes)),
        |total| format!("{:.2} / {:.2} MiB", mib(bytes), mib(total)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn checking() -> LaunchSession {
        LaunchSession {
            record_id: uuid::Uuid::nil(),
            origin: Route::Home,
            overrides: Overrides::default(),
            directory: PathBuf::new(),
            game_dir: PathBuf::new(),
            java: String::new(),
            java_progress: None,
            integrity: true,
            state: LaunchState::Preparing,
            process_spawned: false,
            command: None,
            #[cfg(not(target_os = "android"))]
            process: None,
            control: None,
            phase: Some(Phase::Files),
            completed: Default::default(),
            completed_at: Default::default(),
            phase_started: Default::default(),
            checked: Some(FileCheck {
                count: 3,
                total: Some(4),
                file: None,
            }),
            repair: Default::default(),
            loader_repair: None,
            expanded: Default::default(),
            warnings: Vec::new(),
            graphics: Vec::new(),
            graphics_runtime: Vec::new(),
            error: None,
        }
    }

    #[test]
    fn repair_progress_yields_back_to_file_checks_after_verification() {
        let mut s = checking();
        let i = Phase::Files as usize;
        assert_eq!(s.phase_fraction(), Some(0.75));
        s.repair[i] = Some(Repair {
            file: "library.jar".into(),
            bytes: 128,
            total: Some(256),
            stage: RepairStage::Download,
            completed: 0,
        });
        assert_eq!(s.phase_fraction(), Some(0.5));
        assert_eq!(s.progress_counts(), (0, 8));

        s.repair[i].as_mut().unwrap().stage = RepairStage::Verify;
        assert_eq!(s.phase_fraction(), None);
        assert_eq!(s.progress_counts(), (1, 8));

        s.repair[i].as_mut().unwrap().stage = RepairStage::Done;
        assert_eq!(s.phase_fraction(), Some(0.75));
        assert_eq!(s.progress_counts(), (2, 8));
    }

    #[test]
    fn no_stale_percentage_for_loader_repair_skips_or_failure() {
        let mut s = checking();
        s.loader_repair = Some(LoaderRepair {
            version: "test".into(),
            processor: None,
            finished: false,
        });
        assert_eq!(s.phase_fraction(), None);
        assert_eq!(s.current_step(), s.label());

        s.loader_repair.as_mut().unwrap().finished = true;
        assert_eq!(s.phase_fraction(), Some(0.75));
        s.completed[Phase::Files as usize] = Some(CheckResult::Skipped("skip".into()));
        assert_eq!(s.phase_fraction(), None);
        assert_eq!(s.progress_counts(), (2, 7));

        s.phase = Some(Phase::Assets);
        s.checked.as_mut().unwrap().total = Some(0);
        assert_eq!(s.phase_fraction(), None);
        s.checked.as_mut().unwrap().total = Some(1);
        assert_eq!(s.phase_fraction(), Some(1.));
        s.fail("failed".into());
        assert_eq!(s.phase_fraction(), None);
        assert_eq!(s.current_step(), s.label());
    }
}
