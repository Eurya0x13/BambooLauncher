use std::{
    collections::{HashSet, VecDeque},
    path::PathBuf,
    sync::Arc,
};

use anyhow::{Context as _, Result, ensure};

use super::{Client, Dependency, ProjectType, Release};
use crate::minecraft::{
    Control, InstallResult, Loader, Stage,
    modrinth::{
        ContentKind, ContentRecord, ContentRelease, InstalledMod, MAX_MODS_PER_INSTALL, ModRecord,
        StagedMods, stage_content_file, stage_mod_files,
    },
    world::{WorldRequest, stage_world},
};

#[derive(Clone, serde::Deserialize, serde::Serialize)]
pub struct ResourceRequest {
    pub client: Client,
    pub target: ResourceTarget,
    pub directory: PathBuf,
    pub project: u32,
    pub title: String,
    pub game: String,
    pub release: Arc<Release>,
}

#[derive(Clone, serde::Deserialize, serde::Serialize)]
pub enum ResourceTarget {
    Mod {
        loader: Loader,
        installed: Vec<InstalledMod>,
    },
    Content {
        kind: ContentKind,
        world: Option<String>,
        cached_file: Option<PathBuf>,
    },
    World,
}

impl ResourceTarget {
    pub(crate) fn kind(&self) -> ProjectType {
        match self {
            Self::Mod { .. } => ProjectType::Mod,
            Self::Content { kind, .. } => ProjectType::Content(*kind),
            Self::World => ProjectType::World,
        }
    }
}

pub(in crate::minecraft) fn stage_resource(
    request: ResourceRequest,
    control: &Control,
) -> Result<InstallResult> {
    control.checkpoint()?;
    let file = &request.release;
    ensure!(
        file.mod_id == request.project && file.client_file(request.target.kind()) && file.usable(),
        "所选 CurseForge 文件无法安装"
    );
    ensure!(
        file.supports_game(&request.game),
        "此文件不兼容 Minecraft {}",
        request.game
    );
    control.stage(Stage::Metadata, Some(file.filename.clone()));
    match &request.target {
        ResourceTarget::Mod { loader, installed } => {
            stage_mods(&request, *loader, installed, control).map(InstallResult::Mods)
        }
        ResourceTarget::Content {
            kind,
            world,
            cached_file,
        } => {
            ensure!(
                world.is_none() || *kind == ContentKind::DataPack,
                "只有数据包可选目标存档"
            );
            let record = ContentRecord {
                kind: *kind,
                folder: kind.directory(&file.shader_loaders()),
                world: world.clone(),
                name: request.title,
                filename: file.filename.clone(),
                release: Some(ContentRelease {
                    project_id: request.client.record_id(request.project),
                    version_id: request.client.record_id(file.id),
                    version: file.name.clone(),
                }),
            };
            let spec = request
                .client
                .file_spec(file, PathBuf::from(&file.filename))?;
            stage_content_file(
                &request.directory,
                record,
                cached_file.as_deref(),
                &spec,
                &request.client.agent,
                control,
            )
            .map(InstallResult::Content)
        }
        ResourceTarget::World => {
            let directory = tempfile::Builder::new()
                .prefix(".world-download-")
                .tempdir_in(&request.directory)
                .context("创建存档下载临时目录")?;
            let spec = request
                .client
                .file_spec(file, PathBuf::from(&file.filename))?;
            control.totals(1, file.size);
            control.stage(Stage::ContentFile, Some(file.filename.clone()));
            spec.fetch(&request.client.agent, directory.path(), control, Some(0))?;
            stage_world(
                WorldRequest {
                    instance: request.directory,
                    source: directory.path().join(&spec.path).into(),
                },
                control,
            )
            .map(InstallResult::World)
        }
    }
}

fn stage_mods(
    request: &ResourceRequest,
    loader: Loader,
    installed: &[InstalledMod],
    control: &Control,
) -> Result<StagedMods> {
    let client = &request.client;
    let installed_project = |id| {
        let id = client.record_id(id);
        installed.iter().find(|item| item.record.project_id == id)
    };
    ensure!(
        installed_project(request.project).is_none(),
        "所选模组已安装"
    );
    ensure!(
        request.release.supports_loader(loader),
        "所选文件不兼容 {}",
        loader.label()
    );
    let mut resolved = HashSet::from([request.project]);
    let mut pending = VecDeque::from([(request.title.clone(), request.release.clone())]);
    let mut selected = Vec::new();
    while let Some((name, file)) = pending.pop_front() {
        control.checkpoint()?;
        for dependency in file
            .dependencies
            .iter()
            .filter(|dep| dep.relation_type == Dependency::REQUIRED)
        {
            let id = dependency.mod_id;
            if !resolved.insert(id) {
                continue;
            }
            ensure!(
                resolved.len() <= MAX_MODS_PER_INSTALL,
                "此模组的依赖数量过多"
            );
            if let Some(installed) = installed_project(id) {
                ensure!(
                    installed.enabled,
                    "请先启用必需模组「{}」",
                    installed.record.name
                );
                continue;
            }
            control.checkpoint()?;
            let project = client
                .required_project(id)
                .with_context(|| format!("读取必需模组 {id}"))?;
            ensure!(
                project.class_id == Some(ProjectType::Mod.class_id())
                    && project.is_available != Some(false)
                    && project.allow_mod_distribution != Some(false),
                "必需模组「{}」不可从 CurseForge 下载",
                project.name
            );
            let file = client
                .versions(id, ProjectType::Mod, Some(&request.game), Some(loader))?
                .into_iter()
                .find(|file| file.usable())
                .with_context(|| format!("必需模组「{}」缺少兼容文件", project.name))?;
            pending.push_back((project.name, file));
        }
        selected.push((name, file));
    }

    let mut downloads = Vec::new();
    let mut records = Vec::new();
    for (name, file) in selected {
        control.checkpoint()?;
        for conflict in file
            .dependencies
            .iter()
            .filter(|dep| dep.relation_type == Dependency::INCOMPATIBLE)
        {
            let id = conflict.mod_id;
            ensure!(
                !resolved.contains(&id) && !installed_project(id).is_some_and(|item| item.enabled),
                "「{name}」与模组项目 {id} 不兼容"
            );
        }
        downloads.push(client.file_spec(&file, PathBuf::from(&file.filename))?);
        records.push(ModRecord {
            project_id: client.record_id(file.mod_id),
            version_id: client.record_id(file.id),
            name,
            version: file.name.clone(),
            filename: file.filename.clone(),
        });
    }
    stage_mod_files(
        &request.directory,
        &downloads,
        records,
        &client.agent,
        control,
    )
}
