use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize};
use tempfile::TempDir;
use zip::ZipArchive;

use super::modrinth::ModRecord;
use super::{
    Control, InstalledVersion, LoaderSelection, Stage, Version, fetch_batch,
    files::{self, FileSpec},
    settings::GameLocation,
};

pub(super) const OVERRIDES_LIMIT: u64 = 8 * 1024 * 1024 * 1024;

#[derive(Clone, Serialize, Deserialize)]
pub struct PackRecord {
    pub project_id: String,
    pub version_id: String,
    pub title: String,
    pub version: String,
}

pub(super) struct PackTarget {
    pub record: PackRecord,
    pub location: GameLocation,
    pub icon_url: Option<String>,
    #[cfg(not(target_os = "android"))]
    pub java: super::settings::JavaChoice,
}

pub struct StagedPack {
    pub directory: TempDir,
    pub pack: PackRecord,
    pub icon: Option<Vec<u8>>,
    pub game: Version,
    pub loader: Option<LoaderSelection>,
    pub runtime: InstalledVersion,
    pub location: GameLocation,
    pub mods: Vec<ModRecord>,
}

pub(super) struct Overrides {
    common: Vec<(usize, PathBuf)>,
    client: Vec<(usize, PathBuf)>,
}

impl Overrides {
    pub(super) fn entries(&self) -> impl Iterator<Item = (usize, &Path)> {
        self.common
            .iter()
            .chain(&self.client)
            .map(|(index, path)| (*index, path.as_path()))
    }

    pub(super) fn read<R: Read + io::Seek>(
        archive: &mut ZipArchive<R>,
        common: &str,
        client: Option<&str>,
    ) -> Result<Self> {
        let common = (!common.is_empty()).then(|| format!("{common}/"));
        let client = client.map(|directory| format!("{directory}/"));
        let mut overrides = Self {
            common: Vec::new(),
            client: Vec::new(),
        };
        let mut paths = HashSet::new();
        let mut bytes = 0u64;
        for index in 0..archive.len() {
            let file = archive.by_index_raw(index)?;
            let name = file.name()?;
            let (layer, relative) = if let Some(relative) = common
                .as_deref()
                .and_then(|common| name.strip_prefix(common))
            {
                (&mut overrides.common, relative)
            } else if let Some(relative) = client
                .as_deref()
                .and_then(|client| name.strip_prefix(client))
            {
                (&mut overrides.client, relative)
            } else {
                continue;
            };
            ensure!(!file.is_symlink(), "整合包配置中含有符号链接 {name}");
            if file.is_dir() {
                continue;
            }
            let path = files::archive_path(relative)?;
            ensure!(
                paths.insert(name.to_lowercase()),
                "整合包配置含有重复路径 {name}"
            );
            ensure!(
                file.size() <= files::ARTIFACT_LIMIT,
                "整合包配置文件过大 {name}"
            );
            bytes = bytes
                .checked_add(file.size())
                .context("整合包配置总量过大")?;
            ensure!(bytes <= OVERRIDES_LIMIT, "整合包配置总量过大");
            layer.push((index, path));
        }
        Ok(overrides)
    }

    pub(super) fn apply<R: Read + io::Seek>(
        self,
        archive: &mut ZipArchive<R>,
        game: &Path,
        mod_hashes: &mut HashMap<PathBuf, String>,
        control: &Control,
    ) -> Result<()> {
        // The client layer takes priority over shared overrides and downloaded files.
        for (index, path) in self.common.into_iter().chain(self.client) {
            control.checkpoint()?;
            control.stage(Stage::PackOverrides, Some(path.display().to_string()));
            let mut file = archive.by_index(index)?;
            let size = file.size();
            files::publish(&game.join(&path), &mut file, None, Some(size), control)
                .with_context(|| format!("应用整合包配置 {}", path.display()))?;
            mod_hashes.remove(&path);
        }
        Ok(())
    }
}

pub(super) fn staging_dir(root: &Path) -> Result<TempDir> {
    let instances = root.join("instances");
    fs::create_dir_all(&instances).context("建立实例目录")?;
    Ok(tempfile::Builder::new()
        .prefix(".pack-install-")
        .tempdir_in(instances)?)
}

pub(super) fn stage_game(
    root: &Path,
    directory: &Path,
    game: &str,
    loader: Option<&LoaderSelection>,
    client_files: &[FileSpec],
    #[cfg(not(target_os = "android"))] java: &super::settings::JavaChoice,
    agent: &ureq::Agent,
    control: &Control,
) -> Result<(Version, InstalledVersion, PathBuf)> {
    control.pack_runtime(game, loader);
    let version = super::version_catalog(control)?
        .into_iter()
        .find(|version| version.id == game)
        .with_context(|| format!("Mojang 版本目录中没有 Minecraft {game}"))?;
    let runtime = super::install(
        &version,
        loader,
        &root.join("minecraft"),
        client_files,
        #[cfg(not(target_os = "android"))]
        java,
        control,
    )?;
    let game_dir = directory.join("game");
    fs::create_dir(&game_dir)?;
    control.stage(Stage::PackFiles, None);
    fetch_batch(agent, &game_dir, control, client_files)?;
    Ok((version, runtime, game_dir))
}
