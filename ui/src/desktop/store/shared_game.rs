use std::{
    fs::{self, File},
    io::{self, BufRead as _, BufReader},
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result, ensure};
use tempfile::TempPath;

use crate::minecraft::{game_directory, modrinth::ModRecord};

use super::{mods, real_directory};

pub(super) fn install_pack(directory: &Path, source: &Path, mods: &[ModRecord]) -> Result<()> {
    let _directory = game_directory::lock(directory)?;
    let _running = game_directory::lock_if_present(directory)?;
    let _mods = mods::lock(directory)?;
    let game = directory.join("game");

    ensure!(real_directory(&game)?, tr!("共用游戏目录不可用"));
    let mut records = mods::read_manifest(directory)?;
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
    let mut published_files = Vec::new();
    let mut published_directories = Vec::new();
    let result = (|| {
        for target in directories {
            fs::create_dir(&target)?;
            published_directories.push(target);
        }

        for (file, target) in files {
            TempPath::try_from_path(file)?
                .persist_noclobber(&target)
                .with_context(|| tr_format!("安装共用文件 {}", target.display()))?;
            published_files.push(target);
        }

        mods::write_manifest(directory, &records)
    })();

    if result.is_err() {
        for path in published_files {
            fs::remove_file(&path)
                .with_context(|| tr_format!("回滚共用文件 {}", path.display()))?;
        }

        for path in published_directories.into_iter().rev() {
            let _ = fs::remove_dir(path);
        }
    }

    result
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
