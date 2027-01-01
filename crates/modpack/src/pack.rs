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

use super::ModRecord;
use super::{
    Control, InstalledVersion, LoaderSelection, Stage, Version,
    files::{self, FileSpec},
    settings::GameLocation,
};
use bamboo_instance::{Loader, manifest::safe_name};
use serde::de::DeserializeOwned;

pub const OVERRIDES_LIMIT: u64 = 8 * 1024 * 1024 * 1024;

#[derive(Clone, Serialize, Deserialize)]
pub struct PackRecord {
    pub project_id: String,
    pub version_id: String,
    pub title: String,
    pub version: String,
}

pub struct PackTarget {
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
    pub shared_hashes: HashMap<PathBuf, String>,
}

pub struct Overrides {
    common: Vec<(usize, PathBuf)>,
    client: Vec<(usize, PathBuf)>,
}

impl Overrides {
    /// Consume selected paths in precedence order. Remaining paths need a download.
    pub fn select_for_update(&mut self, pending: &mut HashSet<PathBuf>) {
        self.client.retain(|(_, path)| pending.remove(path));
        self.common.retain(|(_, path)| pending.remove(path));
    }

    pub fn entries(&self) -> impl Iterator<Item = (usize, &Path)> {
        self.common
            .iter()
            .chain(&self.client)
            .map(|(index, path)| (*index, path.as_path()))
    }

    pub fn read<R: Read + io::Seek>(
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

    pub fn apply<R: Read + io::Seek>(
        self,
        archive: &mut ZipArchive<R>,
        game: &Path,
        mod_hashes: &mut HashMap<PathBuf, String>,
        control: &Control,
    ) -> Result<HashMap<PathBuf, String>> {
        let mut hashes = HashMap::new();
        // The client layer takes priority over shared overrides and downloaded files.
        for (index, path) in self.common.into_iter().chain(self.client) {
            control.checkpoint()?;
            control.stage(Stage::PackOverrides, Some(path.display().to_string()));
            let mut file = archive.by_index(index)?;
            let size = file.size();
            let digest =
                files::publish_with_digest(&game.join(&path), &mut file, None, Some(size), control)
                    .with_context(|| format!("应用整合包配置 {}", path.display()))?;
            mod_hashes.remove(&path);
            hashes.insert(path, digest.sha1);
        }

        Ok(hashes)
    }
}

/// Reuse verified download and extraction digests for recovery of a shared install.
pub fn shared_hashes(
    location: GameLocation,
    files: &[FileSpec],
    mut overrides: HashMap<PathBuf, String>,
) -> HashMap<PathBuf, String> {
    if location == GameLocation::Isolated {
        return HashMap::new();
    }

    for file in files {
        overrides
            .entry(file.path.clone())
            .or_insert_with(|| file.sha1.to_ascii_lowercase());
    }

    overrides
}

pub fn read_manifest<R: Read + io::Seek, T: DeserializeOwned>(
    archive: &mut ZipArchive<R>,
    name: &str,
    limit: u64,
    missing: &str,
    invalid: &str,
    parse: &str,
) -> Result<T> {
    let mut entry = archive.by_name(name).with_context(|| missing.to_owned())?;
    ensure!(entry.is_file() && entry.size() <= limit, "{invalid}");
    let mut bytes = Vec::new();
    entry.by_ref().take(limit + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= limit, "{invalid}");
    serde_json::from_slice(&bytes).with_context(|| parse.to_owned())
}

pub fn loader_selection(loader: Loader, game: &str, raw_build: &str) -> Result<LoaderSelection> {
    let build = if loader == Loader::Forge || (loader == Loader::NeoForge && game == "1.20.1") {
        raw_build
            .strip_prefix(&format!("{game}-"))
            .unwrap_or(raw_build)
    } else {
        raw_build
    };

    Ok(LoaderSelection {
        loader,
        build: safe_name(build)?.to_owned(),
        java: None,
    })
}

pub fn scan_installed_mods<F>(
    game: &Path,
    valid_name: impl Fn(&str) -> bool,
    mut resolve: F,
) -> Result<Vec<ModRecord>>
where
    F: FnMut(&Path, &str, &str) -> Option<ModRecord>,
{
    let entries = match fs::read_dir(game.join("mods")) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error).context("读取整合包模组目录"),
    };
    let mut records = Vec::new();

    for entry in entries {
        let entry = entry?;
        let filename = entry.file_name().into_string().unwrap_or_default();
        if !entry.file_type()?.is_file() || !valid_name(&filename) {
            continue;
        }

        let relative = Path::new("mods").join(&filename);
        let record =
            resolve(&relative, &filename, &filename[..filename.len() - 4]).unwrap_or_else(|| {
                let name = filename[..filename.len() - 4].to_owned();
                ModRecord {
                    project_id: format!("local:{filename}"),
                    version_id: String::new(),
                    name,
                    version: "整合包随附".into(),
                    filename,
                }
            });
        records.push(record);
    }

    records.sort_by(|a, b| {
        a.name
            .cmp(&b.name)
            .then_with(|| a.filename.cmp(&b.filename))
    });

    Ok(records)
}

pub fn staging_dir(root: &Path) -> Result<TempDir> {
    let instances = root.join("instances");
    fs::create_dir_all(&instances).context("建立实例目录")?;

    Ok(tempfile::Builder::new()
        .prefix(".pack-install-")
        .tempdir_in(instances)?)
}

pub fn stage_game(
    root: &Path,
    directory: &Path,
    game: &str,
    loader: Option<&LoaderSelection>,
    client_files: &[FileSpec],
    #[cfg(not(target_os = "android"))] java: &super::settings::JavaChoice,
    control: &Control,
) -> Result<(Version, InstalledVersion, PathBuf)> {
    control.pack_runtime(game, loader);
    let version = super::version_catalog(control)?
        .into_iter()
        .find(|version| version.id == game)
        .with_context(|| format!("Mojang 版本目录中没有 Minecraft {game}"))?;
    let game_dir = directory.join("game");
    fs::create_dir(&game_dir)?;
    let runtime = super::install(
        &version,
        loader,
        &root.join("minecraft"),
        Some((&game_dir, client_files)),
        #[cfg(not(target_os = "android"))]
        java,
        control,
    )?;

    Ok((version, runtime, game_dir))
}
