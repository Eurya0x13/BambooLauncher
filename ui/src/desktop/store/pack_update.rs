use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{self, BufReader},
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize};
use tempfile::TempPath;

use crate::minecraft::{
    self,
    modrinth::{
        ModRecord, PackUpdatePlan, StagedPack, pack_file_hash, safe_pack_update_path,
        valid_filename,
    },
    settings::GameLocation,
};

use super::{CONFIG_FILE, Record, mods, real_directory, write};

const PENDING: &str = ".pack-update-pending";
const TRANSACTION: &str = "transaction.json";
const BACKUPS: &str = ".pack-update-backups";

#[derive(Serialize, Deserialize)]
struct FileUpdate {
    path: PathBuf,
    before: Option<String>,
    after: Option<String>,
    keep_backup: bool,
}

#[derive(Serialize, Deserialize)]
struct Journal {
    project: String,
    old_version: String,
    new_version: String,
    files: Vec<FileUpdate>,
    mods_before: Option<Vec<ModRecord>>,
}

fn metadata(path: &Path) -> Result<Option<fs::Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => Ok(Some(metadata)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| path.display().to_string()),
    }
}

pub(super) fn game_path(game: &Path, relative: &Path, create: bool) -> Result<PathBuf> {
    safe_pack_update_path(relative)?;
    ensure!(real_directory(game)?, tr!("找不到实例游戏目录"));
    let mut current = game.to_owned();
    let mut parts = relative.iter().peekable();

    while let Some(part) = parts.next() {
        current.push(part);

        if parts.peek().is_none() {
            break;
        }

        match metadata(&current)? {
            Some(item) => ensure!(item.is_dir(), tr!("整合包更新路径已更改")),
            None if create => fs::create_dir(&current)?,
            None => {}
        }
    }

    Ok(current)
}

pub(super) fn current_hash(path: &Path) -> Result<Option<String>> {
    metadata(path)?
        .map(|meta| {
            ensure!(meta.is_file(), tr!("整合包更新路径已更改"));
            pack_file_hash(path)
        })
        .transpose()
}

fn save_conflict_backups(directory: &Path, pending: &Path, journal: &Journal) -> Result<()> {
    if !journal.files.iter().any(|change| change.keep_backup) {
        return Ok(());
    }

    ensure!(
        !journal.new_version.is_empty()
            && journal
                .new_version
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric()),
        tr!("整合包版本与实例记录不匹配")
    );
    let root = directory.join(BACKUPS);
    if !real_directory(&root)? {
        fs::create_dir(&root)?;
    }

    let root = root.join(&journal.new_version);
    if !real_directory(&root)? {
        fs::create_dir(&root)?;
    }

    for (index, change) in journal
        .files
        .iter()
        .enumerate()
        .filter(|(_, change)| change.keep_backup)
    {
        let from = pending.join("original").join(index.to_string());
        let to = game_path(&root, &change.path, true)?;

        if current_hash(&to)? == change.before {
            continue;
        }

        let hash = current_hash(&from)?;
        ensure!(
            hash.is_some() && hash == change.before,
            tr!("整合包备份校验失败")
        );
        let mut backup = TempPath::try_from_path(from)?;
        backup.disable_cleanup(true);
        backup.persist_noclobber(to)?;
    }

    Ok(())
}

fn recover_pending(directory: &Path) -> Result<()> {
    let pending = directory.join(PENDING);
    if !real_directory(&pending)? {
        return Ok(());
    }

    let journal: Journal = serde_json::from_reader(BufReader::new(
        File::open(pending.join(TRANSACTION)).context(tr!("读取整合包恢复记录"))?,
    ))?;
    let saved: Record =
        serde_json::from_reader(BufReader::new(File::open(directory.join(CONFIG_FILE))?))?;
    let pack = saved
        .pack
        .context(tr!("整合包版本与实例记录不匹配"))?
        .record;

    ensure!(
        pack.project_id == journal.project,
        tr!("整合包版本与实例记录不匹配")
    );

    if pack.version_id == journal.new_version {
        save_conflict_backups(directory, &pending, &journal)?;
    } else {
        ensure!(
            pack.version_id == journal.old_version,
            tr!("整合包版本与实例记录不匹配")
        );
        let game = directory.join("game");
        for (index, change) in journal.files.iter().enumerate().rev() {
            let original = pending.join("original").join(index.to_string());
            let live = game_path(&game, &change.path, false)?;
            let hash = current_hash(&live)?;

            if let Some(backup) = current_hash(&original)? {
                ensure!(
                    Some(&backup) == change.before.as_ref(),
                    tr!("整合包备份校验失败")
                );

                if hash.is_some() {
                    ensure!(hash == change.after, tr!("恢复时发现实例文件已被修改"));
                    fs::remove_file(&live)?;
                }

                let mut backup = TempPath::try_from_path(original)?;
                backup.disable_cleanup(true);
                backup.persist_noclobber(&live)?;
            } else if hash != change.before {
                // An addition can have been published without an original to back up.
                ensure!(
                    change.before.is_none() && hash == change.after,
                    tr!("恢复时发现实例文件已被修改")
                );
                fs::remove_file(&live)?;
            }
        }

        if let Some(records) = &journal.mods_before {
            mods::write_manifest(directory, records)?;
        }
    }

    // Move the transaction out of the recovery path before deleting its journal.
    let cleanup = tempfile::tempdir_in(directory)?;
    fs::rename(pending, cleanup.path().join("committed")).context(tr!("清理整合包更新记录"))?;

    Ok(())
}

pub(in crate::desktop) fn pack_update_pending(directory: &Path) -> bool {
    fs::symlink_metadata(directory.join(PENDING)).is_ok()
}

pub(super) fn recover_pack_update(directory: &Path) -> Result<()> {
    if !pack_update_pending(directory) {
        return Ok(());
    }

    let _instance = minecraft::game_directory::lock(directory)?;
    let _running = minecraft::game_directory::lock_if_present(directory)?;
    #[cfg(not(target_os = "android"))]
    minecraft::game_directory::check_game_processes(directory)?;
    let _mods = mods::lock(directory)?;
    let _content = super::lock(&directory.join("content.lock"))?;

    recover_pending(directory)
}

pub(in crate::desktop) fn commit_pack_update(
    directory: &Path,
    plan: &PackUpdatePlan,
    staged: &StagedPack,
    choices: &BTreeSet<usize>,
) -> Result<()> {
    let _instance = minecraft::game_directory::lock(directory)?;
    let _running = minecraft::game_directory::lock_if_present(directory)?;
    #[cfg(not(target_os = "android"))]
    minecraft::game_directory::check_game_processes(directory)?;
    let _mods = mods::lock(directory)?;
    let _content = super::lock(&directory.join("content.lock"))?;
    recover_pending(directory)?;
    let _ = mods::installed_with_lock_held(directory)?;

    let path = directory.join(CONFIG_FILE);
    let mut config: serde_json::Value =
        serde_json::from_reader(BufReader::new(File::open(&path)?))?;
    let previous_config = config.clone();
    let saved = Record::deserialize(&config)?;
    let pack = saved
        .pack
        .context(tr!("整合包版本与实例记录不匹配"))?
        .record;

    ensure!(
        saved.game_location == GameLocation::Isolated
            && pack.project_id == plan.current.project_id
            && pack.version_id == plan.current.version_id,
        tr!("整合包版本与实例记录不匹配")
    );
    ensure!(
        staged.pack.project_id == pack.project_id && staged.pack.version_id == plan.target.id,
        tr!("整合包版本与实例记录不匹配")
    );

    let game = directory.join("game");
    let changes = plan.changes(&game, choices)?;
    let staged_game = staged.directory.path().join("game");
    let transaction = tempfile::Builder::new()
        .prefix(".pack-update-")
        .tempdir_in(directory)?;
    let original = transaction.path().join("original");
    let incoming = transaction.path().join("incoming");

    fs::create_dir(&original)?;
    fs::create_dir(&incoming)?;
    let mut seen = BTreeSet::new();
    let mut changed_mods = BTreeMap::new();

    for (index, change) in changes.iter().enumerate() {
        let _ = game_path(&game, &change.path, false)?;
        ensure!(
            seen.insert(change.path.to_string_lossy().to_lowercase()),
            tr!("整合包存在大小写冲突的文件路径")
        );

        if let (Some(source), Some(expected)) = (&change.incoming, &change.after) {
            let source = game_path(&staged_game, source, false)?;
            let ready = incoming.join(index.to_string());
            fs::copy(source, &ready)?;
            File::open(&ready)?.sync_all()?;
            ensure!(
                pack_file_hash(&ready)? == *expected,
                tr!("整合包更新文件校验失败")
            );
        }

        if change.path.parent() == Some(Path::new("mods"))
            && let Some(filename) = change.path.file_name().and_then(|name| name.to_str())
        {
            let filename = filename.strip_suffix(".disabled").unwrap_or(filename);
            if valid_filename(filename) {
                changed_mods.insert(filename, change.after.is_some());
            }
        }
    }

    let mods_before = (!changed_mods.is_empty())
        .then(|| mods::read_manifest(directory))
        .transpose()?;
    let mods_after = mods_before.as_ref().map(|before| {
        let mut records = before.clone();
        records.retain(|record| !changed_mods.contains_key(record.filename.as_str()));
        records.extend(
            staged
                .mods
                .iter()
                .filter(|record| changed_mods.get(record.filename.as_str()) == Some(&true))
                .cloned(),
        );
        records
    });
    let journal = Journal {
        project: pack.project_id,
        old_version: pack.version_id,
        new_version: staged.pack.version_id.clone(),
        files: changes
            .into_iter()
            .enumerate()
            .map(|(index, change)| FileUpdate {
                path: change.path,
                keep_backup: index >= plan.review.automatic.len() && change.before.is_some(),
                before: change.before,
                after: change.after,
            })
            .collect(),
        mods_before,
    };

    write(&transaction.path().join(TRANSACTION), &journal)?;

    config["version"] = serde_json::to_value(&staged.game.id)?;
    config["kind"] = serde_json::to_value(super::super::create::version_kind(&staged.game))?;
    config["required_java"] = serde_json::to_value(staged.runtime.required_java)?;
    config["launch_version"] = serde_json::to_value(&staged.runtime.launch_version)?;
    config["loader"] = serde_json::to_value(
        staged
            .loader
            .as_ref()
            .map_or(minecraft::Loader::Vanilla, |loader| loader.loader),
    )?;
    config["build"] = serde_json::to_value(staged.loader.as_ref().map(|loader| &loader.build))?;
    config["pack"]["version"] = serde_json::to_value(&staged.pack.version)?;
    config["pack"]["version_id"] = serde_json::to_value(&staged.pack.version_id)?;

    let point = super::restore::capture(
        directory,
        super::restore::Operation::Pack,
        journal
            .files
            .iter()
            .map(|f| (f.path.clone(), f.before.clone(), f.after.clone())),
        journal.mods_before.as_deref().zip(mods_after.as_deref()),
        Some((&previous_config, &config)),
    )?;
    let pending = directory.join(PENDING);
    fs::rename(transaction.path(), &pending)?;
    let _ = transaction.keep();
    let original = pending.join("original");
    let incoming = pending.join("incoming");
    let committed = (|| -> Result<()> {
        for (index, change) in journal.files.iter().enumerate() {
            let live = game_path(&game, &change.path, change.after.is_some())?;
            ensure!(
                current_hash(&live)? == change.before,
                tr!("实例文件已变更，请重新核对整合包更新")
            );

            if change.before.is_some() {
                fs::rename(&live, original.join(index.to_string()))?;
            }

            if change.after.is_some() {
                TempPath::try_from_path(incoming.join(index.to_string()))?
                    .persist_noclobber(&live)?;
            }
        }

        if let Some(records) = &mods_after {
            mods::write_manifest(directory, records)?;
        }

        write(&path, &config)
    })();

    if committed.is_ok() {
        point.complete();
    }

    match (committed, recover_pending(directory)) {
        (Ok(()), Ok(())) => Ok(()),
        (Ok(()), Err(error)) => {
            log::warn!("Pack update cleanup for {}: {error:#}", directory.display());
            Ok(())
        }
        (Err(error), Ok(())) => Err(error),
        (Err(error), Err(recovery)) => {
            Err(error.context(format!("{} - {recovery:#}", pending.display())))
        }
    }
}

#[cfg(test)]
#[path = "../../../../test/ui/desktop/store/pack_update.rs"]
mod tests;
