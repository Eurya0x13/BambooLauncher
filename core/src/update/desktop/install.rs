use super::*;
use std::{
    io::{BufRead, BufReader},
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

pub const READY_ARGUMENT: &str = "--bamboo-update-started";
const READY: &str = "BAMBOO_WINDOW_READY";

pub fn announce_ready() {
    // The old launcher reads only this child's stdout. No files, environment
    // variables or system-wide endpoints are used to signal readiness.
    let mut out = io::stdout().lock();
    let _ = writeln!(out, "{READY} {}", super::super::current_version());
    let _ = out.flush();
}

fn restart(target: &Path, version: &str, timeout: Duration) -> Result<()> {
    let mut child = Command::new(target)
        .arg(READY_ARGUMENT)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .context(tr!("无法启动新版本"))?;
    let pipe = child.stdout.take().expect("piped child stdout");
    let expected = format!("{READY} {version}");
    let (tx, rx) = mpsc::sync_channel(1);
    let reader = thread::Builder::new()
        .name("launcher-ready".into())
        .spawn(move || {
            for line in BufReader::new(pipe.take(65536))
                .lines()
                .map_while(Result::ok)
            {
                if line == expected {
                    let _ = tx.send(());
                    break;
                }
            }
        });
    let ready = (|| {
        reader?;
        rx.recv_timeout(timeout)
            .context(tr!("新版窗口未能在规定时间内就绪"))?;
        ensure!(child.try_wait()?.is_none(), tr!("新版启动器提前退出"));
        Ok(())
    })();

    if ready.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }

    ready
}

pub(super) fn apply(package: &Package, archive: &Path, target: &Path) -> Result<()> {
    #[cfg(all(target_os = "linux", not(test)))]
    {
        use std::os::unix::fs::MetadataExt;
        let this = fs::metadata("/proc/self/exe")?;
        let now = fs::metadata(target)?;
        ensure!(
            this.ino() == now.ino() && this.dev() == now.dev(),
            tr!("启动器文件已变化，请重启后检查更新。")
        );
    }

    replace(package, archive, target, |file| {
        restart(file, package.version(), Duration::from_secs(45))
    })
}

pub(super) fn replace(
    package: &Package,
    archive: &Path,
    target: &Path,
    launch: impl FnOnce(&Path) -> Result<()>,
) -> Result<()> {
    ensure!(
        fs::symlink_metadata(target)?.is_file(),
        tr!("无法定位启动器文件")
    );
    let dir = target.parent().context(tr!("无法定位启动器文件"))?;
    let stage = tempfile::Builder::new()
        .prefix(".bamboo-update-")
        .tempdir_in(dir)
        .context(tr!("无法写入启动器目录，请手动安装。"))?;
    let candidate = stage.path().join("candidate");
    let backup = stage.path().join("previous");

    package.extract(archive, &candidate)?;

    // Retain the original inode while replacing the path atomically on Linux.
    #[cfg(not(windows))]
    if fs::hard_link(target, &backup).is_err() {
        fs::copy(target, &backup)?;
        File::open(&backup)?.sync_all()?;
    }

    // Windows can move a running executable but cannot overwrite its image.
    #[cfg(windows)]
    fs::rename(target, &backup).context(tr!("无法备份当前启动器"))?;

    let published = fs::rename(&candidate, target);
    #[cfg(not(windows))]
    if let Err(e) = published {
        return Err(e).context(tr!("无法替换启动器文件"));
    }

    let result = published
        .context(tr!("无法替换启动器文件"))
        .and_then(|()| launch(target));

    if let Err(error) = result {
        if let Err(restore) = fs::rename(&backup, target) {
            let path = stage.keep().join("previous");
            return Err(error.context(tr_format!(
                "自动回滚失败，请从 {} 恢复 - {}",
                path.display(),
                restore
            )));
        }

        return Err(error.context(tr!("新版未就绪，已恢复旧版启动器。")));
    }

    // A running Windows image can stay mapped until this process exits.
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const DELETE_ON_CLOSE: u32 = 0x04000000;
        let _ = fs::OpenOptions::new()
            .read(true)
            .custom_flags(DELETE_ON_CLOSE)
            .open(&backup);
    }

    Ok(())
}
