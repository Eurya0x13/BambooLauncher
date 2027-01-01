//! Offline migration of one isolated instance. Shared-game data stays in place.
use super::game_directory;
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Read},
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
};

fn inventory(root: &Path) -> Result<Vec<(PathBuf, u64, bool)>> {
    let mut pending = vec![PathBuf::new()];
    let mut items = Vec::new();

    while let Some(dir) = pending.pop() {
        for item in fs::read_dir(root.join(&dir))? {
            let item = item?;
            let relative = dir.join(item.file_name());
            let kind = item.file_type()?;

            ensure!(
                kind.is_file() || kind.is_dir(),
                tr!("实例包含链接或特殊文件，无法安全迁移。")
            );

            if kind.is_dir() {
                pending.push(relative.clone());
            }

            items.push((
                relative,
                if kind.is_dir() {
                    0
                } else {
                    item.metadata()?.len()
                },
                kind.is_dir(),
            ));
        }
    }

    items.sort_unstable();

    Ok(items)
}

fn digest(path: &Path) -> Result<[u8; 32]> {
    let mut hash = Sha256::new();
    let mut buf = [0; 65536];
    let mut file = File::open(path)?;

    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }

        hash.update(&buf[..n]);
    }

    Ok(hash.finalize().into())
}

pub fn relocate(source: &Path, destination_root: &Path) -> Result<PathBuf> {
    relocate_inner(source, destination_root, |path| {
        Ok(super::storage::capacity(path)?.available)
    })
    .map_err(
        |error| match error.downcast_ref::<io::Error>().map(io::Error::kind) {
            Some(io::ErrorKind::PermissionDenied) => {
                error.context(tr!("无法访问实例或目标存储，请检查存储权限后重试。"))
            }
            Some(io::ErrorKind::StorageFull) => error.context(tr!("目标存储空间不足。")),
            _ => error,
        },
    )
}

fn relocate_inner(
    source: &Path,
    destination_root: &Path,
    available: impl FnOnce(&Path) -> io::Result<u64>,
) -> Result<PathBuf> {
    let name = source.file_name().context("Missing instance name")?;
    ensure!(
        name.as_bytes().starts_with(b"instance-")
            && fs::symlink_metadata(source)?.is_dir()
            && fs::symlink_metadata(source.join("instance.json"))?.is_file(),
        tr!("找不到实例目录")
    );
    let instances = destination_root.join("instances");
    fs::create_dir_all(&instances)?;
    ensure!(
        fs::symlink_metadata(&instances)?.is_dir(),
        tr!("找不到实例目录")
    );
    let dest = instances.join(name);
    let _source = game_directory::lock(source)?;
    let _active = game_directory::lock_if_present(source)?;
    let _target = game_directory::lock(&dest)?;

    match fs::symlink_metadata(&dest) {
        Ok(_) => anyhow::bail!(tr!("目标存储已有同名实例，未覆盖。")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }

    let items = inventory(source)?;
    let required = items
        .iter()
        .fold(0u64, |n, (_, bytes, _)| n.saturating_add(*bytes));
    ensure!(
        available(&instances)? >= required,
        tr!("目标存储空间不足。")
    );
    let staging = tempfile::tempdir_in(&instances)?;
    for (relative, bytes, dir) in &items {
        let target = staging.path().join(relative);
        if *dir {
            fs::create_dir(target)?;
            continue;
        }

        let input = source.join(relative);
        let mut out = File::create_new(&target)?;
        let mut file = File::open(&input)?;

        #[cfg(not(test))]
        let copied = io::copy(&mut file, &mut out)?;
        #[cfg(test)]
        let copied = io::copy(
            &mut faults::reader(&input, &mut file),
            &mut faults::writer(&target, &mut out),
        )?;

        ensure!(copied == *bytes, tr!("迁移期间文件发生变化。"));
        out.sync_all()?;
    }

    ensure!(inventory(source)? == items, tr!("迁移期间文件发生变化。"));

    for (relative, _, dir) in items {
        if !dir {
            ensure!(
                digest(&source.join(&relative))? == digest(&staging.path().join(&relative))?,
                tr!("迁移期间文件发生变化。")
            );
        }
    }

    // Publish before retiring the original. If either filesystem disappears
    // between renames the original is still present or the new copy is complete.
    let retired = tempfile::tempdir_in(source.parent().context("Missing parent")?)?;
    fs::rename(staging.path(), &dest)?;

    if let Err(error) = fs::rename(source, retired.path().join("original")) {
        // Only remove the staged copy if the original still exists and is accessible.
        if source.join("instance.json").is_file() {
            let _ = fs::rename(&dest, staging.path());
        }

        return Err(error.into());
    }

    Ok(dest)
}

#[cfg(test)]
#[path = "../../../../test/support/storage_fault.rs"]
mod faults;

#[cfg(test)]
#[path = "../../../../test/core/minecraft/android_storage.rs"]
mod tests;
