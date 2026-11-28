use std::{
    fs::{self, File},
    io::{self, BufReader},
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize};
use tempfile::TempPath;

use crate::minecraft::modrinth::{ModRecord, StagedModUpdates, verify_replacement};

use super::{
    installed_from_records, lock, mod_paths, read_manifest, records_with_local, write_manifest,
};

const PENDING: &str = ".mod-update-pending";
const JOURNAL: &str = "transaction.json";
const ORIGINALS: &str = "originals";

#[derive(Serialize, Deserialize)]
pub(in crate::desktop) struct ModReplacement {
    pub before: ModRecord,
    pub after: ModRecord,
    pub enabled: bool,
    original_sha1: String,
    sha1: String,
}

pub(super) fn pending_update(directory: &Path) -> PathBuf {
    directory.join(PENDING)
}

fn path_exists(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error).with_context(|| tr_format!("读取 {}", path.display())),
    }
}

fn active_path(directory: &Path, record: &ModRecord, enabled: bool) -> Result<PathBuf> {
    let (active, disabled) = mod_paths(directory, record)?;
    Ok(if enabled { active } else { disabled })
}

fn clean_pending(pending: &Path) -> Result<()> {
    let journal = pending.join(JOURNAL);
    for entry in fs::read_dir(pending)? {
        let entry = entry?;
        let path = entry.path();
        if path == journal {
            continue;
        }
        if entry.file_type()?.is_dir() {
            fs::remove_dir_all(path)?;
        } else {
            fs::remove_file(path)?;
        }
    }
    fs::remove_file(journal)?;
    fs::remove_dir(pending)?;
    Ok(())
}

fn recover_files(directory: &Path, originals: &Path, change: &ModReplacement) -> Result<()> {
    let original = active_path(directory, &change.before, change.enabled)?;
    let replacement = active_path(directory, &change.after, change.enabled)?;
    let backup = originals.join(&change.before.filename);
    let metadata = match fs::symlink_metadata(&backup) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    ensure!(metadata.is_file(), tr!("原模组备份不是普通文件"));
    let restored = fs::symlink_metadata(&original).is_ok_and(|metadata| metadata.is_file())
        && verify_replacement(&original, &change.original_sha1).is_ok();
    let replacement_exists = path_exists(&replacement)?;
    let shares_restored_path = restored
        && replacement_exists
        && fs::canonicalize(&original)? == fs::canonicalize(&replacement)?;
    if replacement_exists && !shares_restored_path {
        ensure!(
            fs::symlink_metadata(&replacement)?.is_file(),
            tr!("新文件已被替换")
        );
        verify_replacement(&replacement, &change.sha1)?;
        fs::remove_file(&replacement)?;
    }
    if restored {
        fs::remove_file(backup)?;
        return Ok(());
    }
    ensure!(
        !path_exists(&original)?,
        tr_format!("恢复位置已有文件 {}", original.display())
    );
    let mut backup = TempPath::try_from_path(backup)?;
    backup.disable_cleanup(true);
    backup.persist_noclobber(original)?;
    Ok(())
}

pub(super) fn recover_update(directory: &Path) -> Result<()> {
    let pending = pending_update(directory);
    if !super::super::real_directory(&pending)? {
        return Ok(());
    }
    let file = match File::open(pending.join(JOURNAL)) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            fs::remove_dir(&pending).context(tr!("清理已完成的模组更新"))?;
            return Ok(());
        }
        Err(error) => return Err(error).context(tr!("读取模组更新记录")),
    };
    let changes: Vec<ModReplacement> =
        serde_json::from_reader(BufReader::new(file)).context(tr!("解析模组更新记录"))?;
    ensure!(!changes.is_empty(), tr!("模组更新记录为空"));
    let records = read_manifest(directory)?;
    if !changes.iter().all(|change| records.contains(&change.after)) {
        ensure!(
            changes
                .iter()
                .all(|change| records.contains(&change.before)),
            tr_format!("模组记录已被修改，原文件保留在 {}", pending.display())
        );
        let originals = pending.join(ORIGINALS);
        let game = directory.join("game");
        ensure!(
            super::super::real_directory(&game)?
                && super::super::real_directory(&game.join("mods"))?,
            tr_format!("恢复所需的目录已更改，原文件保留在 {}", pending.display())
        );
        if super::super::real_directory(&originals)? {
            let mut failure = None;
            for change in changes.iter().rev() {
                if let Err(error) = recover_files(directory, &originals, change) {
                    failure.get_or_insert(error);
                }
            }
            if let Some(error) = failure {
                return Err(error.context(tr_format!(
                    "部分模组未能恢复，原文件保留在 {}",
                    originals.display()
                )));
            }
        } else {
            for change in &changes {
                verify_replacement(
                    &active_path(directory, &change.before, change.enabled)?,
                    &change.original_sha1,
                )
                .context(tr!("核对已恢复的模组文件"))?;
            }
        }
    }
    clean_pending(&pending).context(tr!("清理已完成的模组更新"))
}

pub(in crate::desktop) fn commit_mod_updates(
    directory: &Path,
    staged: StagedModUpdates,
) -> Result<Vec<ModReplacement>> {
    let _lock = lock(directory)?;
    recover_update(directory)?;
    let game = directory.join("game");
    ensure!(
        super::super::real_directory(&game)? && super::super::real_directory(&game.join("mods"))?,
        tr!("目标实例的模组目录不存在")
    );
    let before_manifest = read_manifest(directory)?;
    let mut records = records_with_local(directory)?;
    let mut installed = installed_from_records(directory, records.clone())?;
    let mut expected = staged.installed;
    installed.sort_unstable_by(|a, b| a.record.filename.cmp(&b.record.filename));
    expected.sort_unstable_by(|a, b| a.record.filename.cmp(&b.record.filename));
    ensure!(
        installed == expected,
        tr!("实例模组已被修改，请重新打开启动器并检查更新")
    );
    let mut changes = Vec::new();
    for update in staged.updates {
        let before = update.before.record;
        let after = update.after;
        let enabled = update.before.enabled;
        let original = active_path(directory, &before, enabled)?;
        ensure!(
            update.original.matches(&fs::symlink_metadata(&original)?),
            tr_format!("「{}」的原文件已更改，请重新检查更新", before.name)
        );
        ensure!(
            !records.iter().any(|record| record != &before
                && (record.project_id == after.project_id
                    || record.filename.eq_ignore_ascii_case(&after.filename))),
            tr_format!("目标实例已有「{}」的模组或同名文件", after.name)
        );
        let (active, disabled) = mod_paths(directory, &after)?;
        // The current file may already occupy the target name for this mod.
        for path in [active, disabled] {
            if path_exists(&path)? {
                ensure!(
                    fs::symlink_metadata(&path)?.is_file()
                        && fs::canonicalize(&path)? == fs::canonicalize(&original)?,
                    tr_format!("目标实例已有文件 {}", path.display())
                );
            }
        }
        let record = records
            .iter_mut()
            .find(|record| **record == before)
            .context(tr!("模组记录已更改，请重新打开实例"))?;
        *record = after.clone();
        changes.push(ModReplacement {
            before,
            after,
            enabled,
            original_sha1: update.original.sha1().to_owned(),
            sha1: update.sha1,
        });
    }
    ensure!(!changes.is_empty(), tr!("没有已校验的模组更新"));

    // Publish the journal and all verified downloads together before moving any originals.
    let missing: Vec<_> = changes
        .iter()
        .filter(|change| !before_manifest.contains(&change.before))
        .map(|change| change.before.clone())
        .collect();
    if !missing.is_empty() {
        let mut records = before_manifest;
        records.extend(missing);
        write_manifest(directory, &records)?;
    }
    let pending = pending_update(directory);
    let originals = pending.join(ORIGINALS);
    fs::create_dir(staged.directory.path().join(ORIGINALS))?;
    super::super::write(&staged.directory.path().join(JOURNAL), &changes)?;
    fs::rename(staged.directory.path(), &pending).context(tr!("准备替换模组文件"))?;
    let _ = staged.directory.keep();

    let commit = (|| -> Result<()> {
        for change in &changes {
            let original = active_path(directory, &change.before, change.enabled)?;
            fs::rename(original, originals.join(&change.before.filename))
                .with_context(|| tr_format!("备份「{}」", change.before.name))?;
            let replacement = active_path(directory, &change.after, change.enabled)?;
            TempPath::try_from_path(pending.join(&change.after.filename))?
                .persist_noclobber(replacement)
                .with_context(|| tr_format!("替换「{}」", change.before.name))?;
        }
        write_manifest(directory, &records)
    })();
    if let Err(error) = commit {
        return match recover_update(directory) {
            Ok(()) => Err(error),
            Err(recovery) => Err(error.context(format!("{recovery:#}"))),
        };
    }
    // A successful manifest write commits the batch. A later read can finish cleanup.
    let _ = clean_pending(&pending);
    Ok(changes)
}

#[cfg(test)]
#[path = "../../../../../test/ui/desktop/store/mods/update.rs"]
mod tests;
