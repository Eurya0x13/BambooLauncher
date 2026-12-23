#[macro_use]
extern crate bamboo_i18n;

pub mod history;

use bamboo_design::{
    design_system::{
        Button, ButtonState, ButtonVariant, IconName, StatusTone, icon, loading_indicator,
        loading_spinner, palette, progress, scaled_icon, state_feedback, status, tokens::*,
    },
    page_scaffold::PageScaffold,
};
use bamboo_install::{Progress, Stage};
use bamboo_launch::launch::{self, LaunchControl, Phase};
use bamboo_ui_badges::{instance_mark, instance_meta};
use bamboo_ui_model::{
    Route,
    model::{AccountKind, Instance, ItemId, Library},
};
use bamboo_ui_widgets::{Dispatch, column, configuration_row, empty, muted, panel_on, row};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Div, ElementId, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, div,
};
use std::{collections::HashMap, path::PathBuf, time::Instant};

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

pub struct LaunchPage<'a> {
    pub sessions: &'a HashMap<ItemId, LaunchSession>,
    pub library: &'a Library,
    pub detail_origin: Route,
    pub surface: Hsla,
    pub blocked: bool,
    pub status: Option<(&'static str, StatusTone)>,
    pub actions: Dispatch<Action>,
}

impl LaunchPage<'_> {
    pub fn render(&self, id: ItemId, cx: &App) -> PageScaffold {
        let mut page =
            PageScaffold::new(("game-launch", id), tr!("游戏启动"), DESKTOP_MAIN_PADDING);

        let session = self.sessions.get(&id);
        let origin = session.map_or(Route::Instances, |session| session.origin);
        page.place_back(
            Button::back("launch-back", origin.title())
                .on_click(self.actions.click(Action::Back(id))),
        );
        let Some((session, instance)) = session.zip(self.library.instance(id)) else {
            return page.body(empty(tr!("暂无启动任务。"), cx));
        };

        let can_retry = matches!(session.state, LaunchState::Cancelled | LaunchState::Failed);
        let actions = row()
            .justify_end()
            .gap(SPACE_S2)
            .children(session.control.is_some().then(|| {
                Button::new("cancel-launch", tr!("取消任务"))
                    .tile()
                    .variant(ButtonVariant::Danger)
                    .state(ButtonState::disabled_if(
                        session.state == LaunchState::Cancelling,
                    ))
                    .on_click(self.actions.click(Action::Cancel(id)))
            }))
            .children(can_retry.then(|| {
                let overrides = session.overrides.clone();
                let origin = session.origin;

                Button::new("retry-launch", tr!("重试"))
                    .tile()
                    .variant(ButtonVariant::Primary)
                    .state(ButtonState::disabled_if(self.blocked))
                    .on_click(self.actions.click(Action::Retry(id, origin, overrides)))
            }));
        let config = panel_on(self.surface, cx)
            .flex_1()
            .min_w_0()
            .child(TEXT_H3.apply(div().child(tr!("本次配置"))))
            .child(configuration_row(
                tr!("所需 Java"),
                bamboo_ui_widgets::required_java_label(instance.required_java()),
                cx,
            ))
            .child(configuration_row(
                tr!("JVM 选择"),
                div()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .child(session.java.clone()),
                cx,
            ))
            .child(configuration_row(
                tr!("游戏文件完整性"),
                if session.integrity {
                    tr!("已开启")
                } else {
                    tr!("仅检查文件存在和大小")
                },
                cx,
            ))
            .child(configuration_row(
                tr!("渲染器"),
                session.completed[Phase::Graphics as usize]
                    .as_ref()
                    .map_or(tr!("等待检查"), CheckResult::detail)
                    .to_owned(),
                cx,
            ));
        let checks = self.launch_steps(id, session, cx);
        let (completed, total) = session.progress_counts();
        let overall = panel_on(self.surface, cx)
            .child(
                row()
                    .justify_between()
                    .child(TEXT_H3.apply(div().child(tr!("启动总进度"))))
                    .child(TEXT_LABEL.apply(muted(
                        tr_format!(
                            "已完成 {completed} / {total} 项",
                            completed = completed,
                            total = total
                        ),
                        cx,
                    ))),
            )
            .child(progress(
                "launch-total-progress",
                tr!("启动总进度"),
                completed as f32 / total as f32,
                cx,
            ));
        let task_status = self
            .status
            .unwrap_or((session.label(), StatusTone::Neutral));
        let feedback = column()
            .gap(SPACE_S2)
            .children(
                session
                    .error
                    .as_ref()
                    .map(|error| self.launch_failure(id, instance, error, cx)),
            )
            .children(
                session
                    .warnings
                    .iter()
                    .map(|message| status(message.clone(), StatusTone::Warning, cx)),
            );
        let metadata =
            instance_meta(instance, cx)
                .flex_wrap()
                .child(status(task_status.0, task_status.1, cx));

        let page = page
            .identity(
                instance_mark(instance, true, SPACE_S12, cx),
                column()
                    .gap_0()
                    .child(TEXT_LABEL.apply(div().child(instance.name.clone())))
                    .child(metadata),
            )
            .body(
                column()
                    .gap(SPACE_S4)
                    .child(overall)
                    .child(
                        row()
                            .items_start()
                            .gap(SPACE_S4)
                            .child(checks)
                            .child(config),
                    )
                    .child(feedback),
            );

        if session.control.is_some() || can_retry {
            page.footer(actions)
        } else {
            page
        }
    }

    fn launch_failure(
        &self,
        id: ItemId,
        instance: &Instance,
        error: &str,
        cx: &App,
    ) -> impl IntoElement {
        let manage_account = self
            .library
            .selected_account()
            .is_none_or(|account| account.kind != AccountKind::Offline);
        let log = instance.directory.as_deref().map(launch::log_path);

        panel_on(self.surface, cx)
            .id(("launch-error", id))
            .role(Role::Alert)
            .child(TEXT_H3.apply(status(tr!("游戏启动失败"), StatusTone::Danger, cx)))
            .child(div().child(error.to_owned()))
            .child(
                row()
                    .flex_wrap()
                    .children(self.sessions.get(&id).map(|session| {
                        let record = session.record_id;
                        let origin = match session.origin {
                            Route::Detail(_) => self.detail_origin,
                            origin => origin,
                        };

                        Button::new("launch-diagnosis", tr!("查看故障分析"))
                            .tile()
                            .variant(ButtonVariant::Outline)
                            .on_click(self.actions.click(Action::Logs(id, origin, record)))
                    }))
                    .children(manage_account.then(|| {
                        Button::new("launch-manage-account", tr!("账户管理"))
                            .tile()
                            .variant(ButtonVariant::Outline)
                            .on_click(self.actions.click(Action::Accounts))
                    }))
                    .children(log.map(|path| {
                        Button::new("launch-copy-log", tr!("复制日志路径"))
                            .tile()
                            .variant(ButtonVariant::Outline)
                            .on_click(self.actions.click(Action::CopyLog(path)))
                    })),
            )
    }

    fn launch_steps(&self, id: ItemId, session: &LaunchSession, cx: &App) -> impl IntoElement {
        let mut list = column().gap_0();
        let selection_fill =
            bamboo_design::design_system::panel_selection_fill(self.surface, palette(cx));

        for phase in PHASES {
            let name = phase_name(phase);
            let current = session.phase == Some(phase);
            let repair = session.repair[phase as usize].as_ref();
            let outcome = session.completed[phase as usize].as_ref();
            let checking =
                (current && outcome.is_none() && matches!(phase, Phase::Files | Phase::Assets))
                    .then_some(session.checked.as_ref())
                    .flatten();
            let java_progress =
                (phase == Phase::Java && current && session.state == LaunchState::Preparing)
                    .then(|| session.java_progress.as_ref())
                    .flatten();

            let detail = if let Some(checking) = checking {
                checking.file.as_ref().map_or_else(
                    || checking.label(),
                    |file| format!("{} - {file}", checking.label()),
                )
            } else if let Some(progress) =
                java_progress.filter(|progress| progress.stage == Stage::JavaFiles)
            {
                let size = (progress.total_bytes > 0).then_some(progress.total_bytes);
                format!(
                    "{} - {}",
                    progress.file.as_deref().unwrap_or(progress.stage.label()),
                    byte_progress(progress.bytes, size)
                )
            } else {
                outcome.map_or("", CheckResult::detail).to_owned()
            };

            let (label, tone) = if matches!(outcome, Some(CheckResult::Skipped(_))) {
                (tr!("已跳过"), StatusTone::Neutral)
            } else if current
                && session.state == LaunchState::Preparing
                && repair.is_some_and(|repair| repair.stage != RepairStage::Done)
            {
                (tr!("发现异常"), StatusTone::Warning)
            } else {
                step_status(session, current, outcome.is_some())
            };

            if let Some(outcome) = outcome {
                let expanded = session.expanded[phase as usize];
                let summary = match (phase, outcome) {
                    (Phase::Files, CheckResult::Passed(detail)) => {
                        tr_format!("客户端与依赖已核对 - {}", detail)
                    }
                    (Phase::Assets, CheckResult::Passed(detail)) => {
                        tr_format!("资源索引与对象已核对 - {}", detail)
                    }
                    _ => detail,
                };
                list = list.child(
                    div()
                        .border_t(STROKE_DIVIDER)
                        .border_color(palette(cx).border)
                        .child(
                            Button::with_content(
                                ("launch-step-detail", phase as usize),
                                if expanded {
                                    tr_format!("收起{}详情", name)
                                } else {
                                    tr_format!("展开{}详情", name)
                                },
                                launch_step_body(
                                    name,
                                    label,
                                    tone,
                                    summary,
                                    Some(expanded),
                                    session.completed_at[phase as usize],
                                    cx,
                                ),
                            )
                            .tile()
                            .full_width()
                            .variant(ButtonVariant::Ghost)
                            .on_click(self.actions.click(Action::Toggle(id, phase))),
                        )
                        .children(
                            expanded
                                .then(|| self.launch_step_details(id, phase, session, outcome, cx)),
                        ),
                );
            } else {
                list = list.child(launch_step(
                    ("launch-step", phase as usize),
                    name,
                    label,
                    tone,
                    detail,
                    selection_fill,
                    cx,
                ));
            }

            if phase == Phase::Files
                && let Some(repair) = session.loader_repair.as_ref()
            {
                let (label, tone) = step_status(session, !repair.finished, repair.finished);
                let detail = repair
                    .processor
                    .as_ref()
                    .filter(|_| !repair.finished)
                    .map_or_else(
                        || repair.version.clone(),
                        |processor| format!("{} - {processor}", repair.version),
                    );
                list = list.child(launch_step(
                    "launch-loader-repair",
                    tr!("修复模组加载器"),
                    label,
                    tone,
                    detail,
                    selection_fill,
                    cx,
                ));
            }

            if let Some(runtime) = java_progress
                .filter(|progress| progress.stage == Stage::JavaFiles && progress.total_bytes > 0)
            {
                list = list.child(div().pb(SPACE_S2).child(progress(
                    "launch-java-progress",
                    runtime.stage.label(),
                    (runtime.bytes as f32 / runtime.total_bytes as f32).clamp(0., 1.),
                    cx,
                )));
            }

            if let Some(checking) = checking
                && let Some(total) = checking.total.filter(|total| *total > 0)
            {
                list = list.child(div().pb(SPACE_S2).child(progress(
                    "launch-check-progress",
                    name,
                    (checking.count as f32 / total as f32).clamp(0., 1.),
                    cx,
                )));
            }

            if let Some(repair) = repair {
                let downloading = repair.stage == RepairStage::Download;
                let verifying = repair.stage == RepairStage::Verify;
                let done = repair.stage == RepairStage::Done;
                let (label, tone) = step_status(session, downloading, !downloading);

                let detail = if downloading {
                    format!(
                        "{} - {}",
                        repair.file,
                        byte_progress(repair.bytes, repair.total)
                    )
                } else {
                    repair.file.clone()
                };

                list = list.child(launch_step(
                    ("launch-file-repair", phase as usize),
                    tr!("重新下载异常文件"),
                    label,
                    tone,
                    detail,
                    selection_fill,
                    cx,
                ));

                if downloading
                    && session.state == LaunchState::Preparing
                    && let Some(total) = repair.total.filter(|total| *total > 0)
                {
                    list = list.child(div().pb(SPACE_S2).child(progress(
                        "launch-file-progress",
                        tr!("文件下载进度"),
                        (repair.bytes as f32 / total as f32).clamp(0., 1.),
                        cx,
                    )));
                }

                let (label, tone) = step_status(session, verifying, done);
                let detail = if repair.completed == 0 {
                    String::new()
                } else {
                    tr_format!("已修复 {} 个文件", repair.completed)
                };

                list = list.child(launch_step(
                    ("launch-repair-verify", phase as usize),
                    tr!("复检已下载文件"),
                    label,
                    tone,
                    detail,
                    selection_fill,
                    cx,
                ));
            }
        }

        panel_on(self.surface, cx)
            .flex_grow(1.6)
            .flex_basis(gpui_kit::px(0.))
            .min_w_0()
            .child(TEXT_H3.apply(div().child(tr!("启动步骤"))))
            .children(
                (session.phase.is_none() && session.state == LaunchState::Preparing).then(|| {
                    loading_indicator("launch-reading-config", tr!("正在读取启动配置"), cx)
                }),
            )
            .child(list)
    }

    fn launch_step_details(
        &self,
        id: ItemId,
        phase: Phase,
        session: &LaunchSession,
        outcome: &CheckResult,
        cx: &App,
    ) -> Div {
        let mut fields = vec![(tr!("检查结果"), outcome.detail().to_owned())];
        match phase {
            Phase::Java => fields.push((tr!("JVM 选择"), session.java.clone())),
            Phase::Files | Phase::Assets => fields.push((
                tr!("检查方式"),
                if session.integrity {
                    tr!("大小与校验值")
                } else {
                    tr!("仅检查文件存在和大小")
                }
                .to_owned(),
            )),
            Phase::Graphics | Phase::Language => {}
            Phase::Start => {
                fields.push((tr!("游戏目录"), session.game_dir.display().to_string()));

                if let Some(directory) = self
                    .library
                    .instance(id)
                    .and_then(|instance| instance.directory.as_deref())
                {
                    fields.push((
                        tr!("启动日志"),
                        launch::log_path(directory).display().to_string(),
                    ));
                }
            }
        }

        column()
            .gap_0()
            .px(SPACE_S3)
            .pb(SPACE_S2)
            .children(fields.into_iter().map(|(label, value)| {
                configuration_row(
                    label,
                    div().text_ellipsis().whitespace_nowrap().child(value),
                    cx,
                )
            }))
            .children(
                (phase == Phase::Graphics && !session.graphics_runtime.is_empty())
                    .then(|| graphics_detail(tr!("游戏实际渲染"), &session.graphics_runtime, cx)),
            )
            .children(
                (phase == Phase::Graphics && !session.graphics.is_empty())
                    .then(|| graphics_detail(tr!("Vulkan 驱动探测"), &session.graphics, cx)),
            )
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

fn step_status(session: &LaunchSession, current: bool, done: bool) -> (&'static str, StatusTone) {
    match (current, done, session.state) {
        (_, true, _) => (tr!("已完成"), StatusTone::Success),
        (true, false, LaunchState::Failed) => (tr!("未通过"), StatusTone::Danger),
        (true, false, LaunchState::Cancelled) => (tr!("已取消启动"), StatusTone::Neutral),
        (true, false, LaunchState::Preparing | LaunchState::Cancelling) => {
            (session.label(), StatusTone::Active)
        }
        (_, false, LaunchState::Failed | LaunchState::Cancelled) => {
            (tr!("未执行"), StatusTone::Neutral)
        }
        _ => (tr!("等待中"), StatusTone::Neutral),
    }
}

fn launch_step(
    id: impl Into<ElementId>,
    name: &'static str,
    label: &'static str,
    tone: StatusTone,
    detail: String,
    selection_fill: gpui_kit::Hsla,
    cx: &gpui_kit::App,
) -> impl IntoElement {
    let colors = palette(cx);

    row()
        .id(id)
        .justify_between()
        .gap(SPACE_S2)
        .px(SPACE_S2)
        .py(SPACE_S2)
        .border_t(STROKE_DIVIDER)
        .border_color(colors.border)
        .when(
            matches!(tone, StatusTone::Active | StatusTone::Danger),
            |step| {
                step.rounded(RADIUS_CONTROL)
                    .border_color(gpui_kit::transparent_black())
                    .bg(if matches!(tone, StatusTone::Danger) {
                        colors.danger.opacity(0.1)
                    } else {
                        selection_fill
                    })
            },
        )
        .child(launch_step_body(name, label, tone, detail, None, None, cx))
}

fn launch_step_body(
    name: &'static str,
    label: &'static str,
    tone: StatusTone,
    detail: String,
    expanded: Option<bool>,
    completed_at: Option<Instant>,
    cx: &gpui_kit::App,
) -> Div {
    let colors = palette(cx);

    row()
        .w_full()
        .gap(SPACE_S2)
        .child(
            div()
                .size(ICON_MEDIUM)
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .children(
                    matches!(tone, StatusTone::Active).then(|| loading_spinner(ICON_SMALL, cx)),
                )
                .children(tone.marker().map(|name| {
                    state_feedback(
                        completed_at,
                        div().text_color(tone.color(colors)).child(icon(name)),
                    )
                })),
        )
        .child(
            column()
                .gap_0()
                .flex_1()
                .min_w_0()
                .child(TEXT_LABEL.apply(div().child(name)))
                .children((!detail.is_empty()).then(|| TEXT_CAPTION.apply(muted(detail, cx)))),
        )
        .child(
            row()
                .gap(SPACE_S1)
                .flex_shrink_0()
                .child(
                    TEXT_CAPTION.apply(bamboo_design::design_system::status_text(label, tone, cx)),
                )
                .children(expanded.map(|expanded| {
                    div().text_color(colors.text_muted).child(scaled_icon(
                        if expanded {
                            IconName::ChevronDown
                        } else {
                            IconName::ChevronRight
                        },
                        0.7,
                    ))
                })),
        )
}

fn byte_progress(bytes: u64, total: Option<u64>) -> String {
    let mib = |size| size as f64 / (1024. * 1024.);

    total.map_or_else(
        || tr_format!("已接收 {:.2} MiB", mib(bytes)),
        |total| format!("{:.2} / {:.2} MiB", mib(bytes), mib(total)),
    )
}
