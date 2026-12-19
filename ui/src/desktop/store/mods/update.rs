use std::{
    fs::{self, File},
    io::{self, BufReader},
    path::{Path, PathBuf},
};

use crate::minecraft::modrinth::PreparedRepair;
use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize};
use tempfile::{TempDir, TempPath};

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

#[derive(Serialize, Deserialize)]
struct Addition {
    record: ModRecord,
    sha1: String,
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum Journal {
    Updates(Vec<ModReplacement>),
    Repair {
        replacements: Vec<ModReplacement>,
        additions: Vec<Addition>,
    },
}
impl Journal {
    fn parts(&self) -> (&[ModReplacement], &[Addition]) {
        match self {
            Self::Updates(changes) => (changes, &[]),
            Self::Repair {
                replacements,
                additions,
            } => (replacements, additions),
        }
    }
}

fn rollback_addition(directory: &Path, pending: &Path, item: &Addition) -> Result<()> {
    let path = active_path(directory, &item.record, true)?;

    // If the staged file still exists, no-clobber publication never consumed it.
    if path_exists(&pending.join(&item.record.filename))? || !path_exists(&path)? {
        return Ok(());
    }

    ensure!(
        fs::symlink_metadata(&path)?.is_file(),
        tr!("新文件已被替换")
    );
    verify_replacement(&path, &item.sha1)?;
    fs::remove_file(path)?;

    Ok(())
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
    let journal: Journal =
        serde_json::from_reader(BufReader::new(file)).context(tr!("解析模组更新记录"))?;
    let (changes, additions) = journal.parts();

    ensure!(
        !changes.is_empty() || !additions.is_empty(),
        tr!("模组更新记录为空")
    );
    let records = read_manifest(directory)?;
    if !changes.iter().all(|change| records.contains(&change.after))
        || !additions.iter().all(|item| records.contains(&item.record))
    {
        ensure!(
            changes
                .iter()
                .all(|change| records.contains(&change.before))
                && additions.iter().all(|item| !records.contains(&item.record)),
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
            for item in additions.iter().rev() {
                if let Err(error) = rollback_addition(directory, &pending, item) {
                    failure.get_or_insert(error);
                }
            }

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
            for change in changes {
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
    staged: &StagedModUpdates,
) -> Result<()> {
    let _game = crate::minecraft::game_directory::lock(directory)?;
    let _running = crate::minecraft::game_directory::lock_if_present(directory)?;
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
    let mut expected = staged.installed.clone();

    installed.sort_unstable_by(|a, b| a.record.filename.cmp(&b.record.filename));
    expected.sort_unstable_by(|a, b| a.record.filename.cmp(&b.record.filename));
    ensure!(
        installed == expected,
        tr!("实例模组已被修改，请重新打开启动器并检查更新")
    );
    let mut changes = Vec::new();
    for update in &staged.updates {
        let before = update.before.record.clone();
        let after = update.after.clone();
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
            sha1: update.sha1.clone(),
        });
    }

    ensure!(!changes.is_empty(), tr!("没有已校验的模组更新"));

    let journal = Journal::Updates(changes);
    publish(
        directory,
        &staged.directory,
        &journal,
        before_manifest,
        &records,
    )?;

    Ok(())
}

pub(in crate::desktop) fn commit_mod_repair(directory: &Path, plan: PreparedRepair) -> Result<()> {
    use crate::minecraft::game_directory;
    let _game = game_directory::lock(directory)?;
    let _legacy = game_directory::lock_if_present(directory)?;
    #[cfg(not(target_os = "android"))]
    game_directory::check_game_processes(directory)?;
    let _lock = lock(directory)?;
    let game = directory.join("game");
    ensure!(
        super::super::real_directory(&game)? && super::super::real_directory(&game.join("mods"))?,
        tr!("目标实例的模组目录不存在")
    );
    let installed = super::installed_with_lock_held(directory)?;
    let (staged, files, mut original) = plan.verify(directory, installed)?;
    let before_manifest = read_manifest(directory)?;
    let mut records = records_with_local(directory)?;
    let mut replacements = Vec::new();
    let mut additions = Vec::new();

    for file in files {
        let after = file.record;
        let (active, disabled) = mod_paths(directory, &after)?;
        let same = original
            .as_ref()
            .is_some_and(|(before, _)| before.filename == after.filename);

        ensure!(
            !path_exists(&disabled)? && (same || !path_exists(&active)?),
            tr_format!("目标实例已有文件 {}", active.display())
        );
        ensure!(
            !records
                .iter()
                .any(|r| original.as_ref().is_none_or(|(old, _)| r != old)
                    && (r.project_id == after.project_id
                        || r.filename.eq_ignore_ascii_case(&after.filename))),
            tr_format!("目标实例已有「{}」的模组或同名文件", after.name)
        );

        if let Some((before, original_sha1)) = original.take() {
            let record = records
                .iter_mut()
                .find(|r| **r == before)
                .context(tr!("模组记录已更改，请重新打开实例"))?;
            *record = after.clone();
            replacements.push(ModReplacement {
                before,
                after,
                enabled: true,
                original_sha1,
                sha1: file.sha1,
            });
        } else {
            records.push(after.clone());
            additions.push(Addition {
                record: after,
                sha1: file.sha1,
            });
        }
    }

    publish(
        directory,
        &staged,
        &Journal::Repair {
            replacements,
            additions,
        },
        before_manifest,
        &records,
    )
}

fn publish(
    directory: &Path,
    staged: &TempDir,
    journal: &Journal,
    before_manifest: Vec<ModRecord>,
    records: &[ModRecord],
) -> Result<()> {
    let (changes, additions) = journal.parts();
    use super::super::restore::{self, Operation};
    let mut paths = Vec::new();
    let path = |m: &ModRecord, enabled: bool| {
        Path::new("mods").join(if enabled {
            m.filename.clone()
        } else {
            format!("{}.disabled", m.filename)
        })
    };

    for change in changes {
        let old = path(&change.before, change.enabled);
        let new = path(&change.after, change.enabled);
        let sha = Some(change.original_sha1.clone());

        if old == new {
            paths.push((old, sha, Some(change.sha1.clone())));
        } else {
            paths.push((old, sha, None));
            paths.push((new, None, Some(change.sha1.clone())));
        }
    }

    for item in additions {
        paths.push((path(&item.record, true), None, Some(item.sha1.clone())));
    }

    let operation = if matches!(journal, Journal::Repair { .. }) {
        Operation::Repair
    } else {
        Operation::Mods
    };

    let point = restore::capture(
        directory,
        operation,
        paths,
        Some((&before_manifest, records)),
        None,
    )?;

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
    fs::create_dir(staged.path().join(ORIGINALS))?;
    super::super::write(&staged.path().join(JOURNAL), journal)?;
    fs::rename(staged.path(), &pending).context(tr!("准备替换模组文件"))?;

    let commit = (|| -> Result<()> {
        for change in changes {
            let original = active_path(directory, &change.before, change.enabled)?;
            fs::rename(original, originals.join(&change.before.filename))
                .with_context(|| tr_format!("备份「{}」", change.before.name))?;
            let replacement = active_path(directory, &change.after, change.enabled)?;
            TempPath::try_from_path(pending.join(&change.after.filename))?
                .persist_noclobber(replacement)
                .with_context(|| tr_format!("替换「{}」", change.before.name))?;
        }

        for item in additions {
            let destination = active_path(directory, &item.record, true)?;
            let mut source = TempPath::try_from_path(pending.join(&item.record.filename))?;

            // Recovery uses this file to distinguish failed publication from an installed addition.
            source.disable_cleanup(true);
            source.persist_noclobber(destination)?;
        }

        write_manifest(directory, records)
    })();

    if let Err(error) = commit {
        return match recover_update(directory) {
            Ok(()) => Err(error),
            Err(recovery) => Err(error.context(format!("{recovery:#}"))),
        };
    }

    point.complete();

    // A successful manifest write commits the batch. A later read can finish cleanup.
    let _ = clean_pending(&pending);

    Ok(())
}

#[cfg(test)]
#[path = "../../../../../test/ui/desktop/store/mods/update.rs"]
mod tests;
