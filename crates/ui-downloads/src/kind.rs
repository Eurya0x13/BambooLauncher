use std::{collections::BTreeSet, path::PathBuf, sync::Arc};

use bamboo_minecraft::minecraft::{
    self, DownloadOptions, Job, LoaderSelection, Progress, Stage, Version, curseforge, migration,
    modrinth, settings::GameDownloadSource, world,
};
use bamboo_ui_model::{Route, catalog::Loader};
use bamboo_ui_store::store;
use serde::{Deserialize, Serialize};

use super::DownloadState;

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
                    Some(choices.clone()),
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

    pub(crate) fn stage_label(&self, stage: Stage) -> &'static str {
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

    pub(crate) fn stages(&self, progress: &Progress) -> Vec<Stage> {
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

    pub(crate) fn queue_stage(&self, stage: Stage) -> Stage {
        #[cfg(not(target_os = "android"))]
        if !matches!(self, Self::Java(_)) && matches!(stage, Stage::JavaFiles | Stage::JavaSetup) {
            return Stage::JavaCheck;
        }

        stage
    }

    pub(crate) fn queue_label(&self, stage: Stage) -> &'static str {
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
