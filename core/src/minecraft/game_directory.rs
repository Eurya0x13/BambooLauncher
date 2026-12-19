use std::{
    fs::{self, File, OpenOptions, TryLockError},
    io::ErrorKind,
    path::Path,
    time::{Duration, Instant},
};

use anyhow::{Context as _, Result};

use super::settings::GAME_USE_LOCK;

/// Coordinate launcher operations even while the instance directory is being removed.
pub fn lock(directory: &Path) -> Result<File> {
    let parent = directory.parent().context("游戏目录缺少上级目录")?;
    let name = directory.file_name().context("游戏目录缺少名称")?;
    let locks = parent.join(".game-use-locks");

    fs::create_dir_all(&locks).context("创建实例锁目录")?;
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(locks.join(name))?;
    try_lock_transient(&file)
        .context(tr!("游戏目录正在使用，请关闭对应游戏或等待整合包安装完成"))?;

    Ok(file)
}

/// The Android game host (and previous launcher builds) holds this lock while using the game.
pub fn lock_if_present(directory: &Path) -> Result<Option<File>> {
    let file = match OpenOptions::new()
        .read(true)
        .write(true)
        .open(directory.join(GAME_USE_LOCK))
    {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    try_lock_transient(&file)
        .context(tr!("游戏目录正在使用，请关闭对应游戏或等待整合包安装完成"))?;
    Ok(Some(file))
}

fn try_lock_transient(file: &File) -> Result<(), TryLockError> {
    // A concurrent fork can keep an otherwise released lock alive until exec
    // closes the inherited descriptor. Preserve exclusion while it clears.
    let deadline = Instant::now() + Duration::from_millis(250);
    loop {
        match file.try_lock() {
            Err(TryLockError::WouldBlock) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(10));
            }
            result => return result,
        }
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(super) fn inherit(command: &mut std::process::Command, lock: &File) {
    use std::{os::fd::AsRawFd, os::unix::process::CommandExt as _};

    let fd = lock.as_raw_fd();

    // The caller retains the file through spawn. Only the child changes its descriptor flags.
    unsafe {
        command.pre_exec(move || {
            let flags = libc::fcntl(fd, libc::F_GETFD);
            if flags == -1 || libc::fcntl(fd, libc::F_SETFD, flags & !libc::FD_CLOEXEC) == -1 {
                return Err(std::io::Error::last_os_error());
            }

            Ok(())
        });
    }
}

#[cfg(not(target_os = "android"))]
pub fn check_game_processes(directory: &Path) -> Result<()> {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

    let game = directory.join("game");
    if !game.try_exists()? {
        return Ok(());
    }

    let resolved_game = game.canonicalize()?;
    let mut system = System::new()?;
    system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_cwd(UpdateKind::Always),
    );
    anyhow::ensure!(
        !system
            .processes()
            .values()
            .filter_map(|process| process.cwd())
            .any(|cwd| {
                if cwd.starts_with(&game) || cwd.starts_with(&resolved_game) {
                    return true;
                }
                // Canonical Windows paths may use a verbatim prefix absent from a process's cwd.
                #[cfg(windows)]
                return cwd
                    .canonicalize()
                    .is_ok_and(|path| path.starts_with(&resolved_game));
                #[cfg(not(windows))]
                false
            }),
        tr!("游戏目录正在使用，请关闭对应游戏或等待整合包安装完成")
    );

    Ok(())
}

#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
#[path = "../../../test/core/minecraft/game_directory.rs"]
mod tests;
