use std::{
    collections::HashMap,
    fs::{self, File},
    io::{self, BufRead as _, BufReader},
    path::{Component, Path, PathBuf},
};

use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize};
use tempfile::TempPath;

use crate::minecraft::{
    game_directory,
    modrinth::{ModRecord, pack_file_hash},
    snapshots,
};

use super::{CONFIG_FILE, mods, real_directory, write};

const PENDING: &str = ".shared-pack-pending.json";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Merge {
    instance: String,
    before: Option<Vec<ModRecord>>,
    after: Vec<ModRecord>,
    directories: Vec<PathBuf>,
    files: Vec<(PathBuf, String)>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Journal {
    checksum: String,
    merge: Merge,
}

fn game_path(game: &Path, relative: &Path) -> Result<PathBuf> {
    let mut path = game.to_owned();
    ensure!(!relative.as_os_str().is_empty(), "Empty shared pack path");

    for part in relative.components() {
        ensure!(
            matches!(part, Component::Normal(_)),
            "Invalid shared pack path"
        );
        snapshots::directory(&path, false)?;
        path.push(part);
    }

    Ok(path)
}

impl Merge {
    fn rollback(&self, directory: &Path) -> Result<()> {
        let game = directory.join("game");
        let current = mods::read_manifest(directory)?;
        if current == self.after {
            if let Some(before) = &self.before {
                mods::write_manifest(directory, before)?;
            } else if snapshots::metadata(&directory.join(mods::MANIFEST))?.is_some() {
                fs::remove_file(directory.join(mods::MANIFEST))?;
            }
        } else {
            ensure!(
                Some(&current) == self.before.as_ref()
                    || self.before.is_none() && current.is_empty(),
                "Shared mod manifest changed"
            );
        }

        for (relative, expected) in &self.files {
            let path = game_path(&game, relative)?;
            if snapshots::metadata(&path)?.is_some_and(|entry| entry.is_file())
                && pack_file_hash(&path)? == *expected
            {
                fs::remove_file(&path)
                    .with_context(|| tr_format!("回滚共用文件 {}", path.display()))?;
            }
        }

        for relative in self.directories.iter().rev() {
            let _ = fs::remove_dir(game_path(&game, relative)?);
        }

        Ok(())
    }
}

pub(super) fn recover(directory: &Path) -> Result<()> {
    if snapshots::metadata(&directory.join(PENDING))?.is_none() {
        return Ok(());
    }

    let _directory = game_directory::lock(directory)?;
    let _running = game_directory::lock_if_present(directory)?;
    let _mods = mods::lock(directory)?;
    recover_locked(directory)
}

fn recover_locked(directory: &Path) -> Result<()> {
    let pending = directory.join(PENDING);
    if snapshots::metadata(&pending)?.is_none() {
        return Ok(());
    }

    let saved: Journal = serde_json::from_reader(BufReader::new(snapshots::file(&pending)?))?;
    let journal = saved.merge;
    ensure!(
        saved.checksum == snapshots::hash(&serde_json::to_vec(&journal)?),
        "Corrupt shared pack journal"
    );
    ensure!(
        journal.instance.starts_with("instance-")
            && Path::new(&journal.instance).components().count() == 1,
        "Invalid shared pack destination"
    );
    let instances = directory
        .parent()
        .context("Missing shared game root")?
        .join("instances");
    snapshots::directory(&instances, false)?;
    let target = instances.join(journal.instance.as_str());
    if !snapshots::directory(&target, false)?
        || snapshots::metadata(&target.join(CONFIG_FILE))?.is_none()
    {
        journal.rollback(directory)?;
    }

    fs::remove_file(pending)?;
    Ok(())
}

pub(super) fn install_pack(
    directory: &Path,
    source: &Path,
    mods: &[ModRecord],
    hashes: &HashMap<PathBuf, String>,
    destination: &Path,
    publish: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let _directory = game_directory::lock(directory)?;
    let _running = game_directory::lock_if_present(directory)?;
    let _mods = mods::lock(directory)?;
    recover_locked(directory)?;
    ensure!(
        destination.parent()
            == directory
                .parent()
                .map(|root| root.join("instances"))
                .as_deref(),
        "Invalid shared pack destination"
    );
    ensure!(!destination.try_exists()?, "目标实例目录已存在");
    let game = directory.join("game");

    ensure!(real_directory(&game)?, tr!("共用游戏目录不可用"));
    let before = snapshots::metadata(&directory.join(mods::MANIFEST))?
        .map(|_| mods::read_manifest(directory))
        .transpose()?;
    let mut records = before.clone().unwrap_or_default();
    for record in mods {
        ensure!(
            !game
                .join("mods")
                .join(format!("{}.disabled", record.filename))
                .try_exists()?,
            tr_format!("共用目录存在已停用的 {}，请处理后重试", record.filename)
        );

        if let Some(saved) = records.iter().find(|saved| {
            saved.project_id == record.project_id || saved.filename == record.filename
        }) {
            ensure!(
                saved.filename == record.filename && saved.version_id == record.version_id,
                tr_format!("共用目录已经有另一个版本的 {}", record.name)
            );
        } else {
            records.push(record.clone());
        }
    }

    let (directories, files) = plan_merge(source, &game)?;
    let instance = destination
        .file_name()
        .and_then(|name| name.to_str())
        .context("Missing instance directory name")?;
    let mut journal = Merge {
        instance: instance.to_owned(),
        before,
        after: records,
        directories: Vec::with_capacity(directories.len()),
        files: Vec::with_capacity(files.len()),
    };
    for path in &directories {
        journal
            .directories
            .push(path.strip_prefix(&game)?.to_owned());
    }

    for (file, target) in &files {
        let relative = target.strip_prefix(&game)?;
        // Android can add a small options.txt after staging.
        let hash = match hashes.get(relative) {
            Some(hash) => hash.clone(),
            None => pack_file_hash(file)?,
        };
        journal.files.push((relative.to_owned(), hash));
    }

    // Publishing the instance directory commits the merge, including across process exit.
    let pending = directory.join(PENDING);
    let saved = Journal {
        checksum: snapshots::hash(&serde_json::to_vec(&journal)?),
        merge: journal,
    };
    write(&pending, &saved)?;
    let mut journal = saved.merge;
    let mut created = 0;
    let mut published = 0;
    let result = (|| {
        for target in directories {
            fs::create_dir(&target)?;
            created += 1;
        }

        for (file, target) in files {
            TempPath::try_from_path(file)?
                .persist_noclobber(&target)
                .with_context(|| tr_format!("安装共用文件 {}", target.display()))?;
            published += 1;
        }

        mods::write_manifest(directory, &journal.after)?;
        publish()
    })();

    if let Err(error) = result {
        journal.files.truncate(published);
        journal.directories.truncate(created);
        journal.rollback(directory)?;
        fs::remove_file(pending)?;
        return Err(error);
    }

    if let Err(error) = fs::remove_file(pending) {
        log::warn!("Clear committed shared pack journal: {error:#}");
    }
    Ok(())
}

type MergePlan = (Vec<PathBuf>, Vec<(PathBuf, PathBuf)>);

fn plan_merge(source: &Path, target: &Path) -> Result<MergePlan> {
    let mut pending = vec![(source.to_owned(), target.to_owned())];
    let mut directories = Vec::new();
    let mut files = Vec::new();

    while let Some((source, target)) = pending.pop() {
        for entry in fs::read_dir(&source)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            let from = entry.path();
            let to = target.join(entry.file_name());
            let existing = match fs::symlink_metadata(&to) {
                Ok(metadata) => Some(metadata),
                Err(error) if error.kind() == io::ErrorKind::NotFound => None,
                Err(error) => {
                    return Err(error).with_context(|| tr_format!("检查 {}", to.display()));
                }
            };

            if kind.is_dir() {
                ensure!(
                    existing.as_ref().is_none_or(|file| file.is_dir()),
                    tr_format!("共用目录已有冲突文件 {}", to.display())
                );

                if existing.is_none() {
                    directories.push(to.clone());
                }

                pending.push((from, to));
            } else {
                ensure!(
                    kind.is_file(),
                    tr_format!("整合包包含非普通文件 {}", from.display())
                );

                if let Some(existing) = existing {
                    ensure!(
                        existing.is_file()
                            && entry.metadata()?.len() == existing.len()
                            && same_file(&from, &to)?,
                        tr_format!(
                            "共用目录已有不同内容的文件 {}。可清理冲突，或使用隔离目录重新安装。",
                            to.display()
                        )
                    );
                } else {
                    files.push((from, to));
                }
            }
        }
    }

    Ok((directories, files))
}

fn same_file(left: &Path, right: &Path) -> Result<bool> {
    let mut left = BufReader::new(File::open(left)?);
    let mut right = BufReader::new(File::open(right)?);

    loop {
        let a = left.fill_buf()?;
        let b = right.fill_buf()?;
        let len = a.len().min(b.len());

        if len == 0 {
            return Ok(a.is_empty() && b.is_empty());
        }

        if a[..len] != b[..len] {
            return Ok(false);
        }

        left.consume(len);
        right.consume(len);
    }
}

#[cfg(test)]
#[path = "../../../../test/ui/desktop/store/shared_game.rs"]
mod tests;
