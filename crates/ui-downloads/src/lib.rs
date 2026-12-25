#[macro_use]
extern crate bamboo_i18n;

pub mod persistence;

mod page;

use bamboo_design::design_system::StatusTone;
use bamboo_minecraft::minecraft::{
    self, DownloadOptions, Job, LoaderSelection, Progress, Stage, Version, curseforge, migration,
    modrinth, settings::GameDownloadSource, world,
};
use bamboo_ui_model::{
    Route,
    catalog::{Loader, ResourceKind},
    model::{Instance, ItemId, Library},
};
use bamboo_ui_store::store;
use bamboo_ui_widgets::Dispatch;
use gpui_kit::Hsla;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, path::PathBuf, sync::Arc, time::Instant};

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

    pub fn label(&self, stage: &str) -> String {
        match self.bytes_per_second {
            Some(rate) => format!("{stage} · {}", speed_label(rate)),
            None => stage.to_owned(),
        }
    }
}

fn speed_label(rate: f64) -> String {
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

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DownloadKind {
    Migration(migration::Profile),
    LocalPack(migration::LocalPack),
    LocalMods {
        request: migration::LocalMods,
        #[serde(skip, default = "restored_origin")]
        origin: Route,
    },
    Instance {
        version: Version,
        loader: Option<LoaderSelection>,
        #[cfg(not(target_os = "android"))]
        java: minecraft::settings::JavaChoice,
    },
    LoaderChange {
        version: Version,
        loader: Option<LoaderSelection>,
        #[serde(skip, default = "restored_origin")]
        origin: Route,
        #[cfg(not(target_os = "android"))]
        java: minecraft::settings::JavaChoice,
    },
    #[cfg(not(target_os = "android"))]
    Java(minecraft::java::Release),
    #[cfg(target_os = "android")]
    Java(u8),
    Mod {
        request: modrinth::InstallRequest,
        #[serde(skip, default = "restored_origin")]
        origin: Route,
    },
    ModUpdates {
        request: modrinth::ModUpdateRequest,
        #[serde(skip, default = "restored_origin")]
        origin: Route,
    },
    Pack(modrinth::PackRequest),
    PackUpdate {
        plan: Arc<modrinth::PackUpdatePlan>,
        choices: BTreeSet<usize>,
        directory: PathBuf,
        #[serde(skip, default = "restored_origin")]
        origin: Route,
        #[cfg(not(target_os = "android"))]
        java: minecraft::settings::JavaChoice,
    },
    CurseForgePack(curseforge::PackRequest),
    CurseForgeResource {
        request: curseforge::ResourceRequest,
        #[serde(skip, default = "restored_origin")]
        origin: Route,
    },
    Content {
        request: modrinth::ContentRequest,
        #[serde(skip, default = "restored_origin")]
        origin: Route,
    },
    World {
        request: world::WorldRequest,
        #[serde(skip, default = "restored_origin")]
        origin: Route,
    },
}

fn restored_origin() -> Route {
    Route::Instances
}

impl DownloadKind {
    pub fn creates_instance(&self) -> bool {
        matches!(
            self,
            Self::Instance { .. }
                | Self::Migration(_)
                | Self::LocalPack(_)
                | Self::Pack(_)
                | Self::CurseForgePack(_)
        )
    }

    pub fn with_imports(&self, action: impl Fn(&world::WorldSource)) {
        match self {
            Self::LocalPack(request) => action(request.source()),
            Self::Migration(profile) => action(profile.source()),
            Self::LocalMods { request, .. } => request.files.iter().for_each(action),
            Self::World { request, .. } => action(&request.source),
            _ => {}
        }
    }

    pub fn release_imports(&self) {
        self.with_imports(world::WorldSource::release_after_download);
    }

    pub fn start(
        &self,
        source: GameDownloadSource,
        options: DownloadOptions,
    ) -> anyhow::Result<DownloadState> {
        let paused = options.paused;
        let job = match self {
            Self::LocalPack(request) => {
                Job::start_local_pack(options, request.clone(), minecraft::data_dir()?, source)?
            }
            Self::Migration(profile) => {
                Job::start_migration(options, profile.clone(), minecraft::data_dir()?, source)?
            }
            Self::LocalMods { request, .. } => Job::start_local_mods(options, request.clone())?,
            Self::Instance {
                version,
                loader,
                #[cfg(not(target_os = "android"))]
                java,
            }
            | Self::LoaderChange {
                version,
                loader,
                #[cfg(not(target_os = "android"))]
                java,
                ..
            } => Job::start(
                options,
                version.clone(),
                loader.clone(),
                minecraft::data_dir()?,
                source,
                #[cfg(not(target_os = "android"))]
                java.clone(),
            )?,
            #[cfg(not(target_os = "android"))]
            Self::Java(release) => {
                Job::start_java(options, release.clone(), minecraft::data_dir()?)?
            }
            #[cfg(target_os = "android")]
            Self::Java(major) => Job::start_java(options, *major)?,
            Self::Mod { request, .. } => Job::start_mod(options, request.clone())?,
            Self::ModUpdates { request, .. } => Job::start_mod_updates_with_commit(
                options,
                request.clone(),
                store::commit_mod_updates,
            )?,
            Self::Pack(request) => {
                Job::start_pack(options, request.clone(), minecraft::data_dir()?, source)?
            }
            Self::PackUpdate {
                plan,
                choices,
                directory,
                #[cfg(not(target_os = "android"))]
                java,
                ..
            } => {
                let choices = choices.clone();
                let directory = directory.clone();

                Job::start_pack_update(
                    options,
                    plan.clone(),
                    minecraft::data_dir()?,
                    source,
                    #[cfg(not(target_os = "android"))]
                    java.clone(),
                    move |plan, staged| {
                        store::commit_pack_update(&directory, plan, staged, &choices)
                    },
                )?
            }
            Self::CurseForgePack(request) => Job::start_curseforge_pack(
                options,
                request.clone(),
                minecraft::data_dir()?,
                source,
            )?,
            Self::CurseForgeResource { request, .. } => {
                Job::start_curseforge_resource(options, request.clone())?
            }
            Self::Content { request, .. } => Job::start_content(options, request.clone())?,
            Self::World { request, .. } => Job::start_world(options, request.clone())?,
        };

        Ok(DownloadState::Running {
            job,
            paused,
            cancelling: false,
        })
    }

    fn stage_label(&self, stage: Stage) -> &'static str {
        match (self, stage) {
            (Self::Migration(_), Stage::PackOverrides) => tr!("复制存档和实例内容"),
            (Self::LocalMods { .. }, Stage::ModFiles) => tr!("读取本地模组"),
            (Self::Mod { .. }, Stage::Metadata) => tr!("解析模组与依赖"),
            (Self::LocalMods { .. } | Self::Mod { .. }, Stage::Save) => tr!("安装模组"),
            (Self::ModUpdates { .. }, Stage::Metadata) => tr!("核对更新版本与依赖"),
            (Self::ModUpdates { .. }, Stage::Save) => tr!("替换模组文件"),
            (Self::PackUpdate { .. }, Stage::Save) => tr!("应用整合包更新"),
            (Self::Pack(_) | Self::CurseForgePack(_) | Self::LocalPack(_), Stage::Metadata) => {
                tr!("读取整合包配置与版本资料")
            }
            (Self::Content { .. }, Stage::Save) => tr!("安装内容"),
            (Self::World { .. }, Stage::Metadata) => tr!("读取存档文件"),
            (Self::World { .. }, Stage::Save) => tr!("保存世界存档"),
            (Self::CurseForgeResource { request, .. }, stage) => {
                use curseforge::ResourceTarget;

                match (&request.target, stage) {
                    (ResourceTarget::Mod { .. }, Stage::Metadata) => tr!("解析模组与依赖"),
                    (ResourceTarget::Mod { .. }, Stage::Save) => tr!("安装模组"),
                    (ResourceTarget::Content { .. }, Stage::Save) => tr!("安装内容"),
                    (ResourceTarget::World, Stage::ContentFile) => tr!("下载世界存档"),
                    (ResourceTarget::World, Stage::Save) => tr!("保存世界存档"),
                    _ => stage.label(),
                }
            }
            _ => stage.label(),
        }
    }

    pub fn initial_progress(&self) -> Progress {
        Progress {
            stage: match self {
                Self::Java(_) => Stage::JavaCheck,
                Self::LocalMods { .. } => Stage::ModFiles,
                _ if self.downloads_pack_archive() => Stage::PackArchive,
                _ => Stage::Metadata,
            },
            ..Progress::default()
        }
    }

    fn downloads_pack_archive(&self) -> bool {
        matches!(self, Self::Pack(_) | Self::CurseForgePack(_))
    }

    pub fn is_pack(&self) -> bool {
        self.downloads_pack_archive()
            || matches!(self, Self::LocalPack(_) | Self::PackUpdate { .. })
    }

    pub fn is_java_extract(&self) -> bool {
        cfg!(target_os = "android") && matches!(self, Self::Java(_))
    }

    pub fn needs_existing_instance(&self) -> bool {
        matches!(self, Self::PackUpdate { .. })
            || (!matches!(self, Self::Java(_) | Self::Migration(_)) && !self.is_pack())
    }

    fn stages(&self, progress: &Progress) -> Vec<Stage> {
        match self {
            Self::Migration(profile) => {
                let mut stages: Vec<_> = instance_stages(profile.loader.as_ref()).collect();
                stages.insert(stages.len() - 1, Stage::PackOverrides);
                stages
            }
            Self::LocalMods { .. } => vec![Stage::ModFiles, Stage::Save],
            Self::Java(_) => vec![Stage::JavaCheck, Stage::JavaFiles, Stage::JavaSetup],
            Self::Instance { loader, .. } | Self::LoaderChange { loader, .. } => {
                instance_stages(loader.as_ref()).collect()
            }
            Self::Mod { .. } | Self::ModUpdates { .. } => {
                vec![Stage::Metadata, Stage::ModFiles, Stage::Save]
            }
            Self::Content { .. } => vec![Stage::Metadata, Stage::ContentFile, Stage::Save],
            Self::World { .. } => vec![Stage::Metadata, Stage::WorldFiles, Stage::Save],
            Self::CurseForgeResource { request, .. } => match &request.target {
                curseforge::ResourceTarget::Mod { .. } => {
                    vec![Stage::Metadata, Stage::ModFiles, Stage::Save]
                }
                curseforge::ResourceTarget::Content { .. } => {
                    vec![Stage::Metadata, Stage::ContentFile, Stage::Save]
                }
                curseforge::ResourceTarget::World => {
                    vec![
                        Stage::Metadata,
                        Stage::ContentFile,
                        Stage::WorldFiles,
                        Stage::Save,
                    ]
                }
            },
            Self::Pack(_)
            | Self::CurseForgePack(_)
            | Self::LocalPack(_)
            | Self::PackUpdate { .. } => {
                let mut stages = Vec::with_capacity(Stage::ALL.len() + 3);
                if self.downloads_pack_archive() {
                    stages.push(Stage::PackArchive);
                }

                if let Some(runtime) = &progress.pack_runtime {
                    stages.extend(instance_stages(runtime.loader.as_ref()));
                } else if let Self::LocalPack(request) = self {
                    stages.extend(instance_stages(request.preview.loader.as_ref()));
                } else {
                    stages.extend(Stage::ALL);
                }

                stages.splice(
                    stages.len() - 1..stages.len() - 1,
                    [Stage::PackFiles, Stage::PackOverrides],
                );
                stages
            }
        }
    }

    fn queue_stage(&self, stage: Stage) -> Stage {
        #[cfg(not(target_os = "android"))]
        if !matches!(self, Self::Java(_)) && matches!(stage, Stage::JavaFiles | Stage::JavaSetup) {
            return Stage::JavaCheck;
        }

        stage
    }

    fn queue_label(&self, stage: Stage) -> &'static str {
        #[cfg(not(target_os = "android"))]
        if !matches!(self, Self::Java(_)) && stage == Stage::JavaCheck {
            return tr!("准备 Java");
        }

        self.stage_label(stage)
    }
}

fn instance_stages(loader: Option<&LoaderSelection>) -> impl Iterator<Item = Stage> {
    let loader = loader.map(|selection| selection.loader);
    Stage::ALL.into_iter().filter(move |stage| match stage {
        Stage::Loader => loader.is_some(),
        Stage::Processors => matches!(loader, Some(Loader::Forge | Loader::NeoForge)),
        _ => true,
    })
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

impl Download {
    pub fn fraction(&self) -> Option<f32> {
        if matches!(self.progress.stage, Stage::JavaCheck | Stage::JavaSetup) {
            return None;
        }

        if matches!(
            self.progress.stage,
            Stage::Metadata | Stage::Processors | Stage::PackOverrides | Stage::Save
        ) {
            None
        } else {
            self.progress
                .fraction()
                .map(|fraction| fraction.clamp(0., 1.))
        }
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
        self.fraction().map_or_else(
            || "—".to_owned(),
            |fraction| format!("{:.0}%", fraction * 100.),
        )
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
    fn transfer_rate_never_carries_bytes_into_a_new_stage_or_retry() {
        let mut rate = TransferRate::default();
        let mut progress = Progress::default();
        let now = Instant::now();
        rate.observe(&progress, now);
        progress.bytes = 3 * 1024 * 1024;
        rate.observe(&progress, now + Duration::from_secs(1));
        assert_eq!(rate.label("A"), "A · 3.0 MiB/s");

        progress.bytes = 0;
        rate.observe(&progress, now + Duration::from_secs(2));
        assert_eq!(rate.current(), None);
        progress.bytes = 4096;
        rate.observe(&progress, now + Duration::from_secs(3));
        assert_eq!(rate.label("B"), "B · 4 KiB/s");
        progress.stage = if progress.stage == Stage::Save {
            Stage::JavaCheck
        } else {
            Stage::Save
        };
        rate.observe(&progress, now + Duration::from_secs(4));
        assert_eq!(rate.label("C"), "C");
    }
}
