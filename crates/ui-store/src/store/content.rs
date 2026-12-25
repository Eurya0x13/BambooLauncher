use std::{
    collections::HashMap,
    fs::{self, File},
    io::{self, BufReader},
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result, ensure};
use tempfile::{TempDir, TempPath};

use crate::minecraft::{
    modrinth::{
        ContentKind, ContentRecord, PackDirectory, StagedContent, valid_content_name,
        valid_zip_name,
    },
    world::WorldRecord,
};

pub(super) const MANIFEST: &str = "content.json";
type Records = HashMap<(PackDirectory, Option<String>, String), ContentRecord>;

fn same_location(a: &ContentRecord, b: &ContentRecord) -> bool {
    a.folder == b.folder && a.world == b.world && a.filename == b.filename
}

fn valid_location(record: &ContentRecord) -> bool {
    match record.folder {
        PackDirectory::DataPacks => {
            record.kind == ContentKind::DataPack
                && record.world.as_deref().is_none_or(valid_content_name)
        }
        _ => record.world.is_none() && record.kind != ContentKind::DataPack,
    }
}

pub(super) fn read_manifest(instance: &Path) -> Result<Vec<ContentRecord>> {
    let records: Vec<ContentRecord> = match File::open(instance.join(MANIFEST)) {
        Ok(file) => {
            serde_json::from_reader(BufReader::new(file)).context(tr!("读取已安装内容记录"))?
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(error) => return Err(error).context(tr!("打开已安装内容记录")),
    };
    ensure!(
        records
            .iter()
            .all(|record| valid_location(record) && valid_zip_name(&record.filename)),
        tr!("内容记录包含无效的位置或文件名")
    );
    Ok(records)
}

fn pack_directory(instance: &Path, folder: PackDirectory, world: Option<&str>) -> Result<PathBuf> {
    let owner = if let Some(world) = world {
        super::worlds::world_directory(instance, world)?
    } else {
        let game = instance.join("game");
        super::real_directory(&game)?;
        game
    };

    let path = owner.join(folder.name());
    super::real_directory(&path)?;
    Ok(path)
}

pub fn installed_content(instance: &Path, worlds: &[WorldRecord]) -> Result<Vec<ContentRecord>> {
    let mut records: Records = read_manifest(instance)?
        .into_iter()
        .map(|record| {
            (
                (record.folder, record.world.clone(), record.filename.clone()),
                record,
            )
        })
        .collect();
    let mut installed = Vec::new();

    let game = instance.join("game");
    super::real_directory(&game)?;
    for folder in PackDirectory::INSTANCE {
        let path = game.join(folder.name());
        installed.extend(scan_directory(&path, folder, None, &mut records)?);
    }

    if worlds.is_empty() {
        return Ok(installed);
    }

    // Check the shared ancestors once, then validate each save before entering it.
    let saves = game.join("saves");
    super::real_directory(&saves)?;
    for world in worlds {
        let folder = PackDirectory::DataPacks;
        let path = super::worlds::checked_world(&saves, &world.folder)?.join(folder.name());
        installed.extend(scan_directory(
            &path,
            folder,
            Some(&world.folder),
            &mut records,
        )?);
    }

    Ok(installed)
}

pub(super) fn local_datapacks(world: &Path, folder: &str) -> Result<Vec<ContentRecord>> {
    let kind = PackDirectory::DataPacks;
    let path = world.join(kind.name());
    scan_directory(&path, kind, Some(folder), &mut Records::new())
}

fn scan_directory(
    path: &Path,
    folder: PackDirectory,
    world: Option<&str>,
    records: &mut Records,
) -> Result<Vec<ContentRecord>> {
    if !super::real_directory(path)? {
        return Ok(Vec::new());
    }

    let entries = match fs::read_dir(path) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error).with_context(|| tr_format!("读取 {}", path.display())),
    };
    let mut installed = Vec::new();

    for entry in entries {
        let entry = entry?;
        let Ok(filename) = entry.file_name().into_string() else {
            continue;
        };

        if !valid_content_name(&filename) {
            continue;
        }

        let file_type = entry.file_type()?;
        let world = world.map(str::to_owned);

        if file_type.is_file() && valid_zip_name(&filename) {
            let existing = records.remove(&(folder, world.clone(), filename.clone()));
            installed.push(existing.unwrap_or_else(|| ContentRecord {
                kind: folder.default_kind(),
                folder,
                world,
                name: filename[..filename.len() - 4].to_owned(),
                filename,
                release: None,
            }));
        } else if file_type.is_dir()
            && match folder {
                PackDirectory::ShaderPacks => entry.path().join("shaders").is_dir(),
                _ => entry.path().join("pack.mcmeta").is_file(),
            }
        {
            installed.push(ContentRecord {
                kind: folder.default_kind(),
                folder,
                world,
                name: filename.clone(),
                filename,
                release: None,
            });
        }
    }

    installed.sort_by(|a, b| a.name.cmp(&b.name).then(a.filename.cmp(&b.filename)));

    Ok(installed)
}

pub fn install_content(instance: &Path, staged: StagedContent) -> Result<ContentRecord> {
    let _lock = super::lock(&instance.join("content.lock"))?;
    let record = staged.record;
    ensure!(
        valid_location(&record) && valid_zip_name(&record.filename),
        tr!("内容位置或文件名无效")
    );
    let release = record.release.as_ref().context(tr!("缺少安装版本信息"))?;
    let folder = pack_directory(instance, record.folder, record.world.as_deref())?;
    let mut records = read_manifest(instance)?;

    records.retain(|item| {
        item.kind != record.kind
            || item.world != record.world
            || pack_directory(instance, item.folder, item.world.as_deref()).is_ok_and(|folder| {
                fs::symlink_metadata(folder.join(&item.filename))
                    .is_ok_and(|metadata| metadata.is_file())
            })
    });
    ensure!(
        !records.iter().any(|item| item.kind == record.kind
            && item.world == record.world
            && item
                .release
                .as_ref()
                .is_some_and(|item| item.project_id == release.project_id)),
        tr_format!("当前目标已安装「{}」", record.name)
    );
    fs::create_dir_all(&folder).with_context(|| tr_format!("创建 {}", folder.display()))?;
    let path = folder.join(&record.filename);
    TempPath::try_from_path(staged.directory.path().join(&record.filename))?
        .persist_noclobber(&path)
        .with_context(|| {
            tr_format!(
                "无法安装「{}」，请检查目标目录是否已有同名文件",
                record.name
            )
        })?;
    records.retain(|item| !same_location(item, &record));
    records.push(record.clone());

    if let Err(error) = super::write(&instance.join(MANIFEST), &records) {
        if let Err(cleanup) = fs::remove_file(&path) {
            return Err(error.context(tr_format!(
                "未能清理 {} - {cleanup}",
                path.display(),
                cleanup = cleanup
            )));
        }

        return Err(error.context(tr!("保存内容记录")));
    }

    Ok(record)
}

pub fn remove_content(instance: &Path, content: &ContentRecord) -> Result<Option<TempDir>> {
    let _lock = super::lock(&instance.join("content.lock"))?;
    ensure!(
        valid_location(content) && valid_content_name(&content.filename),
        tr!("内容位置或文件名无效")
    );
    let mut records = read_manifest(instance)?;
    let saved = records.iter().find(|item| same_location(item, content));
    ensure!(
        saved == content.release.as_ref().map(|_| content),
        tr!("内容记录已更改，请重新打开实例")
    );
    let path =
        pack_directory(instance, content.folder, content.world.as_deref())?.join(&content.filename);
    let pending = match fs::symlink_metadata(&path) {
        Ok(metadata) => {
            ensure!(
                metadata.is_file() || (content.release.is_none() && metadata.is_dir()),
                tr!("内容文件已更改")
            );
            let pending = tempfile::Builder::new()
                .prefix(".content-remove-")
                .tempdir_in(instance)?;
            fs::rename(&path, pending.path().join("content"))
                .with_context(|| tr_format!("移除「{}」", content.name))?;
            Some(pending)
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error).with_context(|| tr_format!("读取 {}", path.display())),
    };

    if saved.is_some() {
        records.retain(|item| !same_location(item, content));

        if let Err(error) = super::write(&instance.join(MANIFEST), &records) {
            if let Some(pending) = pending
                && fs::rename(pending.path().join("content"), &path).is_err()
            {
                let location = pending.keep();
                anyhow::bail!(tr_format!(
                    "{error:#}，原内容保留在 {}",
                    location.display(),
                    error = error
                ));
            }

            return Err(error.context(tr!("保存内容记录")));
        }
    }

    Ok(pending)
}

#[cfg(test)]
#[path = "../../../../test/ui/desktop/store/content.rs"]
mod tests;
