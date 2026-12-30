//! Provider-independent resources and staging for mods and ZIP content.
use std::{
    collections::HashSet,
    fs::{self, File},
    path::Path,
};

use anyhow::{Context as _, Result, ensure};
use bamboo_i18n::tr;
use bamboo_install::{
    Control, Stage, download,
    files::{self, FileSpec},
};
use serde::{Deserialize, Serialize};
use tempfile::TempDir;
use zip::ZipArchive;

use crate::ModRecord;

pub const MAX_MODS_PER_INSTALL: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct InstalledMod {
    pub record: ModRecord,
    pub enabled: bool,
}

pub struct StagedMods {
    pub directory: TempDir,
    pub records: Vec<ModRecord>,
}

pub fn stage_mod_files(
    instance: &Path,
    files: &[FileSpec],
    records: Vec<ModRecord>,
    control: &Control,
) -> Result<StagedMods> {
    ensure!(!files.is_empty(), "所选模组已安装");
    let mut filenames = HashSet::new();
    for record in &records {
        ensure!(
            filenames.insert(record.filename.to_lowercase()),
            "多个模组提供相同的文件名 {}",
            record.filename
        );
    }

    let directory = tempfile::Builder::new()
        .prefix(".mod-download-")
        .tempdir_in(instance)
        .context("创建模组下载临时目录")?;
    control.totals(files.len(), files.iter().filter_map(|file| file.size).sum());
    control.stage(Stage::ModFiles, None);
    download::batch(directory.path(), control, files)?;
    control.stage(Stage::Save, None);
    control.checkpoint()?;

    Ok(StagedMods { directory, records })
}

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

impl ContentRecord {
    pub fn matches_project(&self, kind: ContentKind, project: &str, world: Option<&str>) -> bool {
        self.kind == kind
            && self.world.as_deref() == world
            && self
                .release
                .as_ref()
                .is_some_and(|r| r.project_id == project)
    }
}

pub struct StagedContent {
    pub directory: TempDir,
    pub record: ContentRecord,
}

pub fn stage_content_file(
    instance: &Path,
    record: ContentRecord,
    cached_file: Option<&Path>,
    spec: &FileSpec,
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

    spec.fetch(directory.path(), control, Some(0))?;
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
