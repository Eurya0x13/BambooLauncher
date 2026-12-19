use std::{
    fs, io,
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result, ensure};
use tempfile::TempDir;

use super::super::model::Instance;
use super::{CONFIG_FILE, Record, content as content_store, lock, mods, real_directory, write};
use crate::minecraft::{self, game_directory, migration};

#[derive(Clone, Copy)]
pub(in crate::desktop) struct CopyOptions {
    pub saves: bool,
    pub content: bool,
}

pub(in crate::desktop) fn copy_instance(
    copy: &Instance,
    source: &Path,
    content: &Path,
    options: CopyOptions,
) -> Result<PathBuf> {
    let _instance = game_directory::lock(source)?;
    let _shared = (content != source)
        .then(|| game_directory::lock(content))
        .transpose()?;
    let _active = game_directory::lock_if_present(content)?;

    #[cfg(not(target_os = "android"))]
    game_directory::check_game_processes(content)?;
    ensure!(
        real_directory(source)? && real_directory(content)?,
        tr!("找不到实例目录")
    );
    let _mods = mods::lock(content)?;
    let _content = lock(&content.join("content.lock"))?;

    let records = if options.content {
        mods::installed_with_lock_held(content)?
            .into_iter()
            .map(|item| item.record)
            .collect()
    } else {
        Vec::new()
    };

    let instances = minecraft::data_dir()?.join("instances");

    fs::create_dir_all(&instances)?;
    let staged = tempfile::tempdir_in(&instances)?;
    let destination = staged.path().join("game");
    fs::create_dir(&destination)?;
    let game = content.join("game");
    if real_directory(&game)? {
        migration::copy_managed_game(&game, &destination, options.saves, options.content)?;
    }

    if options.content {
        mods::write_manifest(staged.path(), &records)?;
    }

    if options.content || options.saves {
        let mut records = content_store::read_manifest(content)?;
        records.retain(|record| {
            if record.world.is_some() {
                options.saves
            } else {
                options.content
            }
        });

        if !records.is_empty() {
            write(&staged.path().join(content_store::MANIFEST), &records)?;
        }
    }

    if options.saves {
        copy_metadata(content, staged.path(), "world-names.json")?;
    }

    #[cfg(target_os = "android")]
    minecraft::launch::seed_android_options(&destination)?;

    publish(staged, copy)
}

fn copy_metadata(source: &Path, destination: &Path, name: &str) -> Result<()> {
    let path = source.join(name);
    match fs::symlink_metadata(&path) {
        Ok(metadata) => {
            ensure!(
                metadata.is_file(),
                "{} - {}",
                tr!("实例记录不是普通文件"),
                path.display()
            );
            fs::copy(path, destination.join(name))?;
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }

    Ok(())
}

pub(in crate::desktop) fn finish_migration(
    instance: &Instance,
    staged: TempDir,
    destination: &Path,
) -> Result<PathBuf> {
    #[cfg(target_os = "android")]
    minecraft::launch::seed_android_options(&staged.path().join("game"))?;
    write(&staged.path().join(CONFIG_FILE), &Record::new(instance))?;

    if destination.try_exists()? {
        anyhow::bail!("{}", tr!("目标实例目录已存在"));
    }

    fs::rename(staged.path(), destination).context(tr!("保存实例目录"))?;

    Ok(destination.to_owned())
}

fn publish(staged: TempDir, instance: &Instance) -> Result<PathBuf> {
    write(&staged.path().join(CONFIG_FILE), &Record::new(instance))?;
    let token = staged
        .path()
        .file_name()
        .context(tr!("实例暂存目录无效"))?
        .to_string_lossy();
    let destination = staged.path().with_file_name(format!("instance-{token}"));

    if destination.try_exists()? {
        anyhow::bail!("{}", tr!("目标实例目录已存在"));
    }

    fs::rename(staged.path(), &destination).context(tr!("保存实例目录"))?;

    Ok(destination)
}
