use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs::File,
    io::{self, Read},
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize};
use zip::ZipArchive;

use super::{ModRecord, ProjectType, Version, checked_id, icon_png, post, valid_filename};
use crate::minecraft::{
    Control, Loader, LoaderSelection, Stage,
    files::{self, FileSpec},
    local_mods::LocalModFiles,
    manifest::safe_name,
    pack::{
        Overrides, PackRecord, PackTarget, StagedPack, loader_selection, read_manifest,
        scan_installed_mods, shared_hashes, stage_game, staging_dir,
    },
};
use bamboo_modpack::{PackPreview, local_pack_target};

const INDEX_NAME: &str = "modrinth.index.json";
const INDEX_LIMIT: u64 = 16 * 1024 * 1024;

#[path = "export.rs"]
pub(in crate::minecraft) mod export;
#[path = "pack_update.rs"]
pub(in crate::minecraft) mod update;

#[derive(Clone, serde::Deserialize, serde::Serialize)]
pub struct PackRequest {
    pub isolation: crate::minecraft::settings::Isolation,
    #[cfg(not(target_os = "android"))]
    pub java: crate::minecraft::settings::JavaChoice,
    pub title: String,
    pub icon_url: Option<String>,
    pub version: Arc<Version>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Index {
    #[serde(default)]
    name: String,
    #[serde(default)]
    version_id: String,
    format_version: u32,
    game: String,
    dependencies: BTreeMap<String, String>,
    files: Vec<IndexFile>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct IndexFile {
    path: String,
    hashes: FileHashes,
    #[serde(skip_serializing_if = "Option::is_none")]
    env: Option<Environment>,
    downloads: Vec<String>,
    file_size: u64,
}

#[derive(Clone, Deserialize, Serialize)]
struct FileHashes {
    sha1: String,
    sha512: String,
}

#[derive(Deserialize, Serialize)]
struct Environment {
    client: ClientSupport,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum ClientSupport {
    Required,
    Optional,
    Unsupported,
}

impl Index {
    fn includes(file: &IndexFile) -> bool {
        file.env
            .as_ref()
            .is_none_or(|env| matches!(env.client, ClientSupport::Required))
    }

    fn read<R: Read + io::Seek>(archive: &mut ZipArchive<R>) -> Result<Self> {
        let index: Self = read_manifest(
            archive,
            INDEX_NAME,
            INDEX_LIMIT,
            tr!("整合包缺少安装清单"),
            tr!("整合包清单无效或过大"),
            tr!("解析整合包清单"),
        )?;
        ensure!(
            index.format_version == 1,
            tr_format!("不支持整合包格式版本 {}", index.format_version)
        );
        ensure!(index.game == "minecraft", tr!("整合包不适用于 Minecraft"));

        Ok(index)
    }

    fn runtime(&self) -> Result<(&str, Option<LoaderSelection>)> {
        let game = safe_name(
            self.dependencies
                .get("minecraft")
                .context(tr!("整合包未指定 Minecraft 版本"))?,
        )?;
        let mut loader = None;

        for (key, build) in &self.dependencies {
            let kind = match key.as_str() {
                "minecraft" => continue,
                "forge" => Loader::Forge,
                "neoforge" => Loader::NeoForge,
                "fabric-loader" => Loader::Fabric,
                "quilt-loader" => Loader::Quilt,
                _ => anyhow::bail!(tr_format!("暂不支持整合包依赖 {key}", key = key)),
            };
            ensure!(loader.is_none(), tr!("整合包指定了多个加载器"));
            loader = Some(loader_selection(kind, game, build)?);
        }

        Ok((game, loader))
    }

    fn client_files(self) -> Result<Vec<FileSpec>> {
        let mut paths = HashSet::new();
        let mut files = Vec::new();

        for entry in self.files {
            if !Self::includes(&entry) {
                continue;
            }

            let path = pack_path(&entry.path)?;
            ensure!(
                paths.insert(entry.path.to_lowercase()),
                tr_format!("整合包列出了重复路径 {}", entry.path)
            );
            files.push(FileSpec::pack(
                path,
                entry.path,
                entry.downloads,
                entry.hashes.sha1,
                entry.hashes.sha512,
                entry.file_size,
            )?);
        }

        Ok(files)
    }
}

pub fn inspect_local(archive: &mut ZipArchive<File>) -> Result<(PackPreview, Vec<String>)> {
    let mut index = Index::read(archive)?;
    #[cfg(target_os = "android")]
    let notes = crate::minecraft::diagnostics::android_pack::preview(
        index
            .files
            .iter()
            .filter(|f| Index::includes(f))
            .map(|f| std::borrow::Cow::Borrowed(f.path.as_str()))
            .chain(archive.file_names().flatten()),
    );
    #[cfg(not(target_os = "android"))]
    let notes = Vec::new();
    let (game, loader) = index.runtime()?;

    // Use the installer's checks before confirming an import. Recheck on staging
    // because the user can replace the archive while the dialog is open.
    let game = game.to_owned();
    let name = std::mem::take(&mut index.name);
    let version = std::mem::take(&mut index.version_id);
    let required_files = index.client_files()?.len();
    Overrides::read(archive, "overrides", Some("client-overrides"))?;

    Ok((
        PackPreview {
            game,
            loader,
            required_files,
            name,
            version,
        },
        notes,
    ))
}

pub fn stage_local(
    mut archive: ZipArchive<File>,
    preview: PackPreview,
    title: String,
    root: &Path,
    control: &Control,
) -> Result<StagedPack> {
    let index = Index::read(&mut archive)?;
    let target = local_pack_target(preview, title);

    stage_archive(
        archive,
        index,
        staging_dir(root)?,
        root,
        target,
        StageFiles::Install,
        control,
    )
}

pub fn stage_pack(request: PackRequest, root: &Path, control: &Control) -> Result<StagedPack> {
    let version = &request.version;
    let (directory, mut archive) = fetch_pack_archive(version, root, control)?;
    let index = Index::read(&mut archive)?;
    let (_, loader) = index.runtime()?;
    let location = request.isolation.location(
        loader
            .as_ref()
            .map_or(crate::minecraft::Loader::Vanilla, |loader| loader.loader),
    );
    let target = PackTarget {
        record: PackRecord {
            project_id: version.project_id.clone(),
            version_id: version.id.clone(),
            title: request.title,
            version: version.version_number.clone(),
        },
        location,
        icon_url: request.icon_url,
        #[cfg(not(target_os = "android"))]
        java: request.java,
    };

    stage_archive(
        archive,
        index,
        directory,
        root,
        target,
        StageFiles::Install,
        control,
    )
}

fn fetch_pack_archive(
    version: &Version,
    root: &Path,
    control: &Control,
) -> Result<(tempfile::TempDir, ZipArchive<File>)> {
    control.stage(Stage::PackArchive, None);
    checked_id(&version.project_id)?;
    checked_id(&version.id)?;
    let file = version
        .download_file(ProjectType::Pack)
        .context(tr!("该版本没有可安装的 .mrpack 文件"))?;
    let archive_file = FileSpec::pack(
        "pack.mrpack".into(),
        file.filename.clone(),
        vec![file.url.clone()],
        file.hashes.sha1.clone(),
        file.hashes
            .sha512
            .clone()
            .context(tr!("整合包缺少 SHA-512"))?,
        file.size,
    )?;
    let directory = staging_dir(root)?;

    control.stage(Stage::PackArchive, Some(file.filename.clone()));
    control.totals(1, file.size);
    archive_file.fetch(directory.path(), control, Some(0))?;

    control.stage(Stage::Metadata, Some(INDEX_NAME.into()));
    let archive = ZipArchive::new(File::open(directory.path().join(&archive_file.path))?)
        .context(tr!("打开 Modrinth 整合包"))?;

    Ok((directory, archive))
}

enum StageFiles {
    Install,
    FullUpdate,
    SelectedUpdate(HashSet<PathBuf>),
}

fn select_update_files(
    mut pending: HashSet<PathBuf>,
    client_files: &mut Vec<FileSpec>,
    overrides: &mut Overrides,
) -> Result<()> {
    // Both the complete index and the archive paths have already been validated.
    overrides.select_for_update(&mut pending);
    client_files.retain(|file| pending.remove(&file.path));
    ensure!(pending.is_empty(), tr!("整合包更新文件校验失败"));
    Ok(())
}

fn stage_archive(
    mut archive: ZipArchive<File>,
    index: Index,
    directory: tempfile::TempDir,
    root: &Path,
    target: PackTarget,
    files: StageFiles,
    control: &Control,
) -> Result<StagedPack> {
    let (game, loader) = index.runtime()?;
    let game_id = game.to_owned();
    let mut client_files = index.client_files()?;
    let mut overrides = Overrides::read(&mut archive, "overrides", Some("client-overrides"))?;

    match files {
        StageFiles::Install => LocalModFiles::attach(
            root,
            None,
            client_files.iter_mut().filter(|file| {
                file.path.parent() == Some(Path::new("mods"))
                    && file
                        .path
                        .file_name()
                        .and_then(|name| name.to_str())
                        .is_some_and(super::valid_mod_filename)
            }),
            control,
        )?,
        StageFiles::FullUpdate => {}
        StageFiles::SelectedUpdate(paths) => {
            select_update_files(paths, &mut client_files, &mut overrides)?;
        }
    }

    let (game, runtime, game_dir) = stage_game(
        root,
        directory.path(),
        &game_id,
        loader.as_ref(),
        &client_files,
        #[cfg(not(target_os = "android"))]
        &target.java,
        control,
    )?;

    let mut mod_hashes: HashMap<_, _> = client_files
        .iter()
        .filter(|file| file.path.parent() == Some(Path::new("mods")))
        .map(|file| (file.path.clone(), file.sha1.to_ascii_lowercase()))
        .collect();

    control.stage(Stage::PackOverrides, None);
    let hashes = overrides.apply(&mut archive, &game_dir, &mut mod_hashes, control)?;
    let mods = installed_mods(&game_dir, &mod_hashes, control)?;
    let icon = target
        .icon_url
        .as_deref()
        .and_then(|url| icon_png(url).ok());
    control.checkpoint()?;
    control.stage(Stage::Save, None);

    Ok(StagedPack {
        directory,
        pack: target.record,
        icon,
        game,
        loader,
        runtime,
        location: target.location,
        shared_hashes: shared_hashes(target.location, &client_files, hashes),
        mods,
    })
}

fn pack_path(raw: &str) -> Result<PathBuf> {
    files::archive_path(raw)
}

#[derive(Deserialize)]
struct VersionIdentity {
    project_id: String,
    id: String,
    #[serde(default)]
    name: String,
    version_number: String,
}

fn known_mods(control: &Control, hashes: &[&str]) -> Result<HashMap<String, VersionIdentity>> {
    post(
        control,
        "version_files",
        &serde_json::json!({ "hashes": hashes, "algorithm": "sha1" }),
    )
}

fn installed_mods(
    game: &Path,
    hashes: &HashMap<PathBuf, String>,
    control: &Control,
) -> Result<Vec<ModRecord>> {
    if !game.join("mods").exists() {
        return Ok(Vec::new());
    }
    control.stage(Stage::PackOverrides, Some(tr!("整理模组记录").into()));
    let mut identified = HashMap::new();
    let mut values: Vec<_> = hashes.values().map(String::as_str).collect();
    values.sort_unstable();
    values.dedup();

    for batch in values.chunks(64) {
        control.checkpoint()?;

        let Ok(versions) = known_mods(control, batch) else {
            break;
        };

        identified.extend(versions);
    }

    scan_installed_mods(game, valid_filename, |relative, filename, stem| {
        let hash = hashes.get(relative);
        let record = match hash.and_then(|hash| identified.get(hash)) {
            Some(version)
                if checked_id(&version.project_id).is_ok() && checked_id(&version.id).is_ok() =>
            {
                ModRecord {
                    project_id: version.project_id.clone(),
                    version_id: version.id.clone(),
                    name: if version.name.trim().is_empty() {
                        stem.to_owned()
                    } else {
                        version.name.clone()
                    },
                    version: version.version_number.clone(),
                    filename: filename.to_owned(),
                }
            }
            _ => ModRecord {
                project_id: format!("local:{filename}"),
                version_id: hash.cloned().unwrap_or_default(),
                name: stem.to_owned(),
                version: "整合包随附".into(),
                filename: filename.to_owned(),
            },
        };
        Some(record)
    })
}

#[cfg(test)]
use std::fs;

#[cfg(test)]
#[path = "../../../../../test/core/minecraft/modrinth/pack.rs"]
mod tests;
