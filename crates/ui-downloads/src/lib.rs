#[macro_use]
extern crate bamboo_i18n;

pub mod persistence;

mod kind;
mod page;

pub use kind::DownloadKind;
pub use page::{install_progress, task_progress};

use bamboo_design::design_system::StatusTone;
#[cfg(test)]
use bamboo_minecraft::minecraft::world;
use bamboo_minecraft::minecraft::{
    Job, LoaderSelection, Progress, Stage, curseforge, modrinth, settings::GameDownloadSource,
};
use bamboo_ui_model::{
    Route,
    catalog::{Loader, ResourceKind},
    model::{Instance, ItemId, Library},
};
use bamboo_ui_widgets::Dispatch;
use gpui_kit::Hsla;
use std::time::Instant;

pub enum DownloadState {
    Running {
        job: Job,
        paused: bool,
        cancelling: bool,
    },
    Failed(String),
}

/// Rates use stage-local counters. Pauses and stage changes discard the baseline.
#[derive(Default)]
pub struct TransferRate {
    sample: Option<(Stage, u64, Instant)>,
    bytes_per_second: Option<f64>,
}

impl TransferRate {
    pub fn observe(&mut self, progress: &Progress, now: Instant) {
        let current = Some((progress.stage, progress.bytes, now));
        let Some((stage, bytes, start)) = self.sample else {
            self.sample = current;
            return;
        };
        if stage != progress.stage || progress.bytes < bytes {
            self.sample = current;
            self.bytes_per_second = None;
            return;
        }
        let seconds = now.saturating_duration_since(start).as_secs_f64();
        if seconds >= 0.75 {
            self.bytes_per_second =
                (progress.bytes > bytes).then(|| (progress.bytes - bytes) as f64 / seconds);
            self.sample = current;
        }
    }

    pub fn current(&self) -> Option<f64> {
        self.bytes_per_second
    }
}

pub fn speed_label(rate: f64) -> String {
    if rate >= 1048576. {
        format!("{:.1} MiB/s", rate / 1048576.)
    } else {
        format!("{:.0} KiB/s", rate / 1024.)
    }
}

pub struct Download {
    pub rate: TransferRate,
    pub id: ItemId,
    pub title: String,
    pub kind: DownloadKind,
    pub progress: Progress,
    pub state: DownloadState,
    pub source: GameDownloadSource,
    pub pause_changed_at: Option<Instant>,
    pub ticket: persistence::Ticket,
    pub target: persistence::Target,
}

impl Download {
    pub fn in_progress(&self) -> bool {
        matches!(self.state, DownloadState::Running { .. })
    }

    pub fn start(&mut self, paused: bool) {
        self.rate = TransferRate::default();
        self.state = self
            .kind
            .start(self.source, self.ticket.options(paused))
            .unwrap_or_else(|error| DownloadState::Failed(format!("{error:#}")));
        self.save_failure();
    }

    pub fn save_failure(&self) {
        if let DownloadState::Failed(error) = &self.state
            && let Err(error) = self.save(persistence::State::Failed(error.clone()))
        {
            log::warn!("Save failed download: {error:#}");
        }
    }

    pub fn finish(self) {
        if let Err(error) = self.ticket.finish() {
            log::warn!("Clear download record: {error:#}");
        } else {
            self.kind.release_imports();
        }
    }

    pub fn task_summary(&self) -> (&str, String) {
        (&self.title, self.feedback())
    }

    pub fn task_priority(&self) -> u8 {
        match self.state {
            DownloadState::Running {
                cancelling: true, ..
            }
            | DownloadState::Running { paused: false, .. } => 0,
            DownloadState::Running { .. } => 1,
            DownloadState::Failed(_) => 2,
        }
    }
}

fn runtime_label(game: &str, loader: Option<&LoaderSelection>) -> String {
    match loader {
        Some(loader) => format!(
            "Minecraft {game} - {} {}",
            loader.loader.label(),
            loader.build
        ),
        None => tr_format!("Minecraft {game} - 原版", game = game),
    }
}

fn curseforge_label(preview: bool) -> &'static str {
    if preview {
        tr!("CurseForge 预览")
    } else {
        "CurseForge"
    }
}

fn content_details(
    target: Option<&Instance>,
    kind: modrinth::ContentKind,
    folder: Option<&str>,
) -> (String, String) {
    let title = if kind == modrinth::ContentKind::DataPack && folder.is_none() {
        tr!("下载数据包").to_owned()
    } else {
        tr_format!("安装{}", ResourceKind::from(kind).label())
    };
    let world = folder
        .and_then(|folder| {
            target?
                .worlds
                .iter()
                .find(|world| world.record.folder == folder)
        })
        .map_or_else(String::new, |world| format!(" - {}", world.record.name));

    (title, world)
}

/// One stage-local reading for the bar, the displayed integer and view invalidation.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Reading {
    fraction: f32,
    percent: u8,
}

impl Reading {
    fn from_progress(progress: &Progress) -> Option<Self> {
        if matches!(
            progress.stage,
            Stage::JavaCheck
                | Stage::JavaSetup
                | Stage::Metadata
                | Stage::Processors
                | Stage::PackOverrides
                | Stage::Save
        ) {
            return None;
        }

        let (done, total) = if progress.total_bytes > 0 {
            (progress.bytes, progress.total_bytes)
        } else if progress.total_files > 0 {
            (progress.files as u64, progress.total_files as u64)
        } else {
            return None;
        };

        // Casting a large, nearly complete transfer to f32 can round both operands
        // to the same value. Only the integer counters can establish completion.
        let done = done.min(total);
        let percent = (u128::from(done) * 100 / u128::from(total)) as u8;
        let fraction = if done == total {
            1.
        } else {
            (done as f32 / total as f32).min(1_f32.next_down())
        };
        Some(Self { fraction, percent })
    }
}

impl Download {
    pub fn fraction(&self) -> Option<f32> {
        Reading::from_progress(&self.progress).map(|reading| reading.fraction)
    }

    pub fn whole_percent(&self) -> Option<u8> {
        Reading::from_progress(&self.progress).map(|reading| reading.percent)
    }

    pub fn stage(&self) -> &'static str {
        match &self.state {
            DownloadState::Running {
                cancelling: true, ..
            } => tr!("正在取消"),
            DownloadState::Running { paused: true, .. } => tr!("暂停队列"),
            DownloadState::Running { .. } => self.kind.stage_label(self.progress.stage),
            DownloadState::Failed(_) => tr!("安装失败"),
        }
    }

    pub fn tone(&self) -> StatusTone {
        match self.state {
            DownloadState::Failed(_) => StatusTone::Danger,
            DownloadState::Running { paused: true, .. }
            | DownloadState::Running {
                cancelling: true, ..
            } => StatusTone::Warning,
            DownloadState::Running { .. } => StatusTone::Active,
        }
    }

    pub fn percent(&self) -> String {
        self.whole_percent()
            .map_or_else(|| "—".to_owned(), |percent| format!("{percent}%"))
    }

    pub fn feedback(&self) -> String {
        if matches!(self.state, DownloadState::Failed(_)) {
            tr_format!("失败 - {}", self.kind.stage_label(self.progress.stage))
        } else {
            self.stage().into()
        }
    }
}

#[derive(Clone)]
pub enum Action {
    Open(ItemId),
    Back,
    Cancel(ItemId),
    Toggle(ItemId),
    Retry(ItemId),
    CopyError(String),
}

pub struct DownloadPage<'a> {
    pub downloads: &'a [Download],
    pub library: &'a Library,
    pub parent: Route,
    pub surface: Hsla,
    pub surface_opacity: f32,
    pub actions: Dispatch<Action>,
}

impl DownloadPage<'_> {
    fn description(&self, job: &Download) -> (String, String) {
        let id = job.id;
        let mod_configuration = |game: &str, loader: Loader| {
            let name = self
                .library
                .instance(id)
                .map_or("", |target| target.name.as_str());
            format!("{name} - Minecraft {game} - {}", loader.label())
        };
        match &job.kind {
            DownloadKind::LocalPack(request) => (
                tr!("导入本地整合包").into(),
                runtime_label(&request.preview.game, request.preview.loader.as_ref()),
            ),
            DownloadKind::Migration(profile) => (
                tr!("导入已有实例").into(),
                runtime_label(&profile.game, profile.loader.as_ref()),
            ),
            DownloadKind::LocalMods { request, .. } => (
                tr!("导入本地模组").into(),
                tr_format!("{count} 个模组文件", count = request.files.len()),
            ),
            #[cfg(not(target_os = "android"))]
            DownloadKind::Java(release) => (
                tr!("安装 Java").into(),
                format!("Java {} - JRE", release.major),
            ),
            #[cfg(target_os = "android")]
            DownloadKind::Java(major) => (
                tr!("解包 Java 运行时").into(),
                format!("Java {major} - JRE"),
            ),
            DownloadKind::Instance {
                version, loader, ..
            } => (
                tr!("安装实例").into(),
                runtime_label(&version.id, loader.as_ref()),
            ),
            DownloadKind::LoaderChange {
                version, loader, ..
            } => (
                tr!("更换 Mod 加载器").into(),
                runtime_label(&version.id, loader.as_ref()),
            ),
            DownloadKind::Mod { request, .. } => (
                tr!("安装模组").into(),
                mod_configuration(&request.game, request.loader),
            ),
            DownloadKind::ModUpdates { request, .. } => {
                let mut selected = request.inputs.iter().filter(|input| input.selected);
                let title = if selected.nth(1).is_some() {
                    tr!("批量更新模组")
                } else {
                    tr!("更新模组")
                };

                (
                    title.into(),
                    mod_configuration(&request.game, request.loader),
                )
            }
            DownloadKind::Pack(request) => (
                tr!("安装整合包").into(),
                job.progress.pack_runtime.as_ref().map_or_else(
                    || format!("Modrinth - {}", request.version.version_number),
                    |runtime| runtime_label(&runtime.game, runtime.loader.as_ref()),
                ),
            ),
            DownloadKind::CurseForgePack(request) => (
                tr!("安装整合包").into(),
                job.progress.pack_runtime.as_ref().map_or_else(
                    || {
                        format!(
                            "{} - {}",
                            curseforge_label(request.client.preview()),
                            request.release.name
                        )
                    },
                    |runtime| runtime_label(&runtime.game, runtime.loader.as_ref()),
                ),
            ),
            DownloadKind::PackUpdate { plan, .. } => (
                tr!("更新整合包").into(),
                format!("{} → {}", plan.current.version, plan.target.version_number),
            ),
            DownloadKind::CurseForgeResource { request, .. } => {
                use curseforge::ResourceTarget;
                let target = self.library.instance(id);
                let name = target.map_or("", |target| target.name.as_str());

                let source = curseforge_label(request.client.preview());
                let (title, detail) = match &request.target {
                    ResourceTarget::Mod { loader, .. } => {
                        (tr!("安装模组").into(), format!(" - {}", loader.label()))
                    }
                    ResourceTarget::Content { kind, world, .. } => {
                        content_details(target, *kind, world.as_deref())
                    }
                    ResourceTarget::World => (tr!("导入世界存档").into(), String::new()),
                };

                (
                    title,
                    format!("{name}{detail} - Minecraft {} - {source}", request.game),
                )
            }
            DownloadKind::Content { request, .. } => {
                let target = self.library.instance(id);
                let name = target.map_or("", |target| target.name.as_str());
                let (title, world) =
                    content_details(target, request.kind, request.world.as_deref());

                (
                    title,
                    format!(
                        "{name}{world} - Minecraft {} - {}",
                        request.game, request.version.version_number
                    ),
                )
            }
            DownloadKind::World { .. } => (
                tr!("导入世界存档").into(),
                self.library
                    .instance(id)
                    .map_or_else(String::new, |target| {
                        format!("{} - Minecraft {}", target.name, target.version)
                    }),
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn data_pack_labels_follow_world_selection_even_if_the_target_is_missing() {
        use bamboo_ui_model::model::WorldSave;
        use modrinth::ContentKind::DataPack;

        let mut item = Instance::new(1, "Test".into(), "1.21".into(), Loader::Vanilla, None);
        item.worlds.push(WorldSave {
            id: 2,
            record: world::WorldRecord {
                name: "Island".into(),
                folder: "world".into(),
            },
        });
        let install = tr_format!("安装{}", ResourceKind::Data.label());

        assert_eq!(
            content_details(Some(&item), DataPack, None),
            (tr!("下载数据包").into(), String::new())
        );
        assert_eq!(
            content_details(Some(&item), DataPack, Some("world")),
            (install.clone(), " - Island".into())
        );
        assert_eq!(
            content_details(None, DataPack, Some("world")),
            (install, String::new())
        );
    }

    #[test]
    fn task_progress_distinguishes_unknown_zero_and_exact_completion() {
        let mut p = Progress {
            stage: Stage::Client,
            ..Progress::default()
        };
        let read = |p: &Progress| Reading::from_progress(p).unwrap();
        assert_eq!(Reading::from_progress(&p), None);
        p.total_files = 1000;
        assert_eq!(read(&p).percent, 0);
        p.files = 999;
        assert_eq!(read(&p).percent, 99);
        p.files = 1000;
        assert_eq!(read(&p).percent, 100);

        p.total_bytes = 1000;
        p.bytes = 999;
        assert_eq!(read(&p).percent, 99);
        p.bytes = 1100;
        assert_eq!(read(&p).percent, 100);
        assert_eq!(read(&p).fraction, 1.);
        p.total_bytes = u64::MAX;
        p.bytes = u64::MAX - 1;
        assert_eq!(read(&p).percent, 99);
        assert!(read(&p).fraction < 1.);
        p.bytes += 1;
        assert_eq!(read(&p).percent, 100);
        for stage in [
            Stage::Metadata,
            Stage::JavaCheck,
            Stage::Processors,
            Stage::Save,
        ] {
            p.stage = stage;
            assert_eq!(Reading::from_progress(&p), None);
        }
    }

    #[test]
    fn transfer_rate_never_carries_bytes_into_a_new_stage_or_retry() {
        let mut rate = TransferRate::default();
        let mut progress = Progress::default();
        let now = Instant::now();
        rate.observe(&progress, now);
        progress.bytes = 3 * 1024 * 1024;
        rate.observe(&progress, now + Duration::from_secs(1));
        assert_eq!(
            rate.current().map(speed_label).as_deref(),
            Some("3.0 MiB/s")
        );

        progress.bytes = 0;
        rate.observe(&progress, now + Duration::from_secs(2));
        assert_eq!(rate.current(), None);
        progress.bytes = 4096;
        rate.observe(&progress, now + Duration::from_secs(3));
        assert_eq!(rate.current().map(speed_label).as_deref(), Some("4 KiB/s"));
        progress.stage = if progress.stage == Stage::Save {
            Stage::JavaCheck
        } else {
            Stage::Save
        };
        rate.observe(&progress, now + Duration::from_secs(4));
        assert_eq!(rate.current(), None);
    }
}
