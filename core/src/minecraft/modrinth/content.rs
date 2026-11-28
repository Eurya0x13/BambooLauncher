use std::{
    fs::{self, File},
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize};
use tempfile::TempDir;
use zip::ZipArchive;

use super::{ProjectType, Version, checked_id};
use crate::minecraft::{
    Control, Stage,
    files::{self, FileSpec},
};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ContentKind {
    ResourcePack,
    Shader,
    DataPack,
}

impl ContentKind {
    pub fn directory(self, loaders: &[String]) -> PackDirectory {
        if self == Self::Shader {
            let uses_resources = loaders
                .iter()
                .any(|name| matches!(name.as_str(), "canvas" | "vanilla"));
            let uses_shaderpacks = loaders
                .iter()
                .any(|name| matches!(name.as_str(), "iris" | "optifine"));
            if !uses_resources || uses_shaderpacks {
                return PackDirectory::ShaderPacks;
            }
        }
        match self {
            Self::DataPack => PackDirectory::DataPacks,
            _ => PackDirectory::ResourcePacks,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PackDirectory {
    ResourcePacks,
    ShaderPacks,
    DataPacks,
}

impl PackDirectory {
    pub const INSTANCE: [Self; 3] = [Self::ResourcePacks, Self::ShaderPacks, Self::DataPacks];

    pub fn name(self) -> &'static str {
        match self {
            Self::ResourcePacks => "resourcepacks",
            Self::ShaderPacks => "shaderpacks",
            Self::DataPacks => "datapacks",
        }
    }

    pub fn default_kind(self) -> ContentKind {
        match self {
            Self::ResourcePacks => ContentKind::ResourcePack,
            Self::ShaderPacks => ContentKind::Shader,
            Self::DataPacks => ContentKind::DataPack,
        }
    }
}

pub fn shader_loader_name(code: &str) -> &str {
    match code {
        "iris" => "Iris",
        "optifine" => "OptiFine",
        "canvas" => "Canvas",
        "vanilla" => tr!("原版核心光影"),
        name => name,
    }
}

pub fn valid_content_name(name: &str) -> bool {
    files::valid_path_component(name)
}

pub fn valid_zip_name(name: &str) -> bool {
    valid_content_name(name)
        && name.len() > 4
        && name.as_bytes()[name.len() - 4..].eq_ignore_ascii_case(b".zip")
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct ContentRelease {
    pub project_id: String,
    pub version_id: String,
    pub version: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct ContentRecord {
    pub kind: ContentKind,
    pub folder: PackDirectory,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub world: Option<String>,
    pub name: String,
    pub filename: String,
    pub release: Option<ContentRelease>,
}

#[derive(Clone, serde::Deserialize, serde::Serialize)]
pub struct ContentRequest {
    pub directory: PathBuf,
    pub kind: ContentKind,
    pub world: Option<String>,
    pub cached_file: Option<PathBuf>,
    pub game: String,
    pub title: String,
    pub version: Arc<Version>,
}

pub struct StagedContent {
    pub directory: TempDir,
    pub record: ContentRecord,
}

pub(in crate::minecraft) fn stage_content(
    request: ContentRequest,
    control: &Control,
) -> Result<StagedContent> {
    control.checkpoint()?;
    let version = &request.version;
    ensure!(
        request.world.is_none() || request.kind == ContentKind::DataPack,
        tr!("只有数据包可选目标存档")
    );
    checked_id(&version.project_id)?;
    checked_id(&version.id)?;
    ensure!(
        version.supports_content(request.kind, &request.game),
        tr_format!("内容版本不兼容 Minecraft {}", request.game)
    );
    let file = version
        .download_file(ProjectType::Content(request.kind))
        .context(tr!("此版本没有可下载的 ZIP"))?;
    let spec = FileSpec::new(
        PathBuf::from(&file.filename),
        file.filename.clone(),
        file.url.clone(),
        file.hashes.sha1.clone(),
        Some(file.size),
    );
    let record = ContentRecord {
        kind: request.kind,
        folder: request.kind.directory(&version.loaders),
        world: request.world,
        name: request.title,
        filename: file.filename.clone(),
        release: Some(ContentRelease {
            project_id: version.project_id.clone(),
            version_id: version.id.clone(),
            version: version.version_number.clone(),
        }),
    };
    stage_content_file(
        &request.directory,
        record,
        request.cached_file.as_deref(),
        &spec,
        &files::agent(),
        control,
    )
}

pub(in crate::minecraft) fn stage_content_file(
    instance: &Path,
    record: ContentRecord,
    cached_file: Option<&Path>,
    spec: &FileSpec,
    agent: &ureq::Agent,
    control: &Control,
) -> Result<StagedContent> {
    let directory = tempfile::Builder::new()
        .prefix(".content-download-")
        .tempdir_in(instance)
        .context(tr!("创建内容下载临时目录"))?;
    let size = spec.size.context(tr!("缺少下载文件大小"))?;
    control.totals(1, size);
    control.stage(Stage::ContentFile, Some(record.filename.clone()));
    let path = directory.path().join(&spec.path);
    if let Some(cached) = cached_file.filter(|path| {
        fs::symlink_metadata(path)
            .is_ok_and(|metadata| metadata.is_file() && metadata.len() == size)
    }) {
        let _ = fs::copy(cached, &path);
    }
    spec.fetch(agent, directory.path(), control, Some(0))?;
    let mut archive =
        ZipArchive::new(File::open(&path)?).context(tr!("下载的内容不是有效的 ZIP 存档"))?;
    if record.kind == ContentKind::DataPack {
        ensure!(
            archive
                .by_name("pack.mcmeta")
                .is_ok_and(|entry| entry.is_file()),
            tr!("数据包的 ZIP 根目录缺少 pack.mcmeta")
        );
    }
    control.checkpoint()?;
    control.stage(Stage::Save, None);
    Ok(StagedContent { directory, record })
}

#[cfg(test)]
#[path = "../../../../test/core/minecraft/modrinth/content.rs"]
mod tests;
