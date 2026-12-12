//! Offline migration of one isolated instance. Shared-game data stays in place.
use super::game_directory;
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    ffi::CString,
    fs::{self, File},
    io::{self, Read},
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
};

fn available(directory: &Path) -> Result<u64> {
    let path = CString::new(directory.as_os_str().as_bytes())?;
    let mut stats = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAF document URIs are only used for imports/exports. Minecraft and the
    // JVM need a filesystem with real paths, locking and atomic renames.
    if unsafe { libc::statvfs(path.as_ptr(), stats.as_mut_ptr()) } != 0 {
        return Err(io::Error::last_os_error().into());
    }
    let stats = unsafe { stats.assume_init() };
    Ok((stats.f_bavail as u64).saturating_mul(stats.f_frsize as u64))
}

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
    ensure!(
        fs::symlink_metadata(&dest).is_err_and(|e| e.kind() == io::ErrorKind::NotFound),
        tr!("目标存储已有同名实例，未覆盖。")
    );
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
        ensure!(
            io::copy(&mut file, &mut out)? == *bytes,
            tr!("迁移期间文件发生变化。")
        );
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
#[path = "../../../test/core/minecraft/android_storage.rs"]
mod tests;
