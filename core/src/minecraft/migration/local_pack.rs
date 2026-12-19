use std::{
    fs::{self, File},
    path::Path,
};

use anyhow::{Context as _, Result, bail, ensure};

use crate::minecraft::{self, Control, LoaderSelection, world::WorldSource};

#[derive(Clone, Copy, serde::Deserialize, serde::Serialize)]
pub enum PackFormat {
    Modrinth,
    CurseForge,
}

impl PackFormat {
    pub fn label(self) -> &'static str {
        match self {
            Self::Modrinth => "Modrinth",
            Self::CurseForge => "CurseForge",
        }
    }
}

#[derive(Clone, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub struct PackPreview {
    pub name: String,
    pub version: String,
    pub game: String,
    pub loader: Option<LoaderSelection>,
    pub required_files: usize,
}

#[derive(Clone, serde::Deserialize, serde::Serialize)]
pub struct LocalPack {
    pub format: PackFormat,
    pub preview: PackPreview,
    #[serde(skip)]
    pub android_notes: Vec<String>,
    pub title: String,
    source: WorldSource,
}

impl LocalPack {
    pub fn source(&self) -> &WorldSource {
        &self.source
    }

    pub fn open(source: WorldSource) -> Result<Self> {
        let path = source.path();
        let mut archive = open_pack(path)?;

        let format = if archive.index_for_name("modrinth.index.json").is_some() {
            PackFormat::Modrinth
        } else if archive.index_for_name("manifest.json").is_some() {
            PackFormat::CurseForge
        } else {
            bail!("{}", tr!("找不到受支持的整合包清单"));
        };

        let (preview, android_notes) = inspect_pack(format, &mut archive)?;

        let title = if preview.name.trim().is_empty() {
            path.file_stem()
                .and_then(|name| name.to_str())
                .unwrap_or(&preview.game)
                .to_owned()
        } else {
            preview.name.clone()
        };

        Ok(Self {
            android_notes,
            format,
            preview,
            title,
            source,
        })
    }
}

fn open_pack(path: &Path) -> Result<zip::ZipArchive<File>> {
    ensure!(
        fs::symlink_metadata(path)?.is_file(),
        tr!("请选择整合包文件")
    );
    zip::ZipArchive::new(File::open(path)?).context(tr!("无法打开整合包文件"))
}

fn inspect_pack(
    format: PackFormat,
    archive: &mut zip::ZipArchive<File>,
) -> Result<(PackPreview, Vec<String>)> {
    match format {
        PackFormat::Modrinth => minecraft::modrinth::inspect_local_pack(archive),
        PackFormat::CurseForge => {
            let preview = minecraft::curseforge::inspect_local_pack(archive)?;
            #[cfg(target_os = "android")]
            let notes =
                minecraft::diagnostics::android_pack::preview(archive.file_names().flatten());
            #[cfg(not(target_os = "android"))]
            let notes = Vec::new();

            Ok((preview, notes))
        }
    }
}

pub(in crate::minecraft) fn local_pack_target(
    preview: PackPreview,
    title: String,
) -> minecraft::pack::PackTarget {
    minecraft::pack::PackTarget {
        location: minecraft::settings::GameLocation::Isolated,
        record: minecraft::pack::PackRecord {
            project_id: "local:".into(),
            version_id: String::new(),
            version: preview.version,
            title,
        },
        icon_url: None,
        #[cfg(not(target_os = "android"))]
        java: minecraft::settings::JavaChoice::Auto,
    }
}

pub(in crate::minecraft) fn stage_local_pack(
    request: LocalPack,
    root: &Path,
    control: &Control,
) -> Result<minecraft::pack::StagedPack> {
    let mut archive = open_pack(request.source.path())?;
    let (preview, _) = inspect_pack(request.format, &mut archive)?;
    ensure!(
        preview == request.preview,
        tr!("整合包清单已有变化，请重新导入")
    );

    match request.format {
        PackFormat::Modrinth => {
            minecraft::modrinth::stage_local_pack(archive, preview, request.title, root, control)
        }
        PackFormat::CurseForge => {
            minecraft::curseforge::stage_local_pack(archive, preview, request.title, root, control)
        }
    }
}
