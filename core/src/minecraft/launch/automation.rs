//! Desktop-only, opt-in programs configured in local launcher settings.
//! These are never deserialized from a launch request, pack or instance.
use super::Request;
use crate::minecraft::{Control, settings::LaunchCommands};
use anyhow::{Context as _, Result, ensure};
use std::{
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

fn argv(line: &str) -> Result<Option<Vec<String>>> {
    let line = line.trim();
    if line.is_empty() {
        return Ok(None);
    }

    ensure!(
        line.len() <= 8192 && !line.contains(['\n', '\r', '\0']),
        tr!("请填写一行有效的命令。")
    );

    // Accept native Windows paths without requiring double escaping.
    #[cfg(windows)]
    let line = &line.replace('\\', "\\\\");
    let args = shlex::split(line).context(tr!("命令中的引号未闭合。"))?;
    let path = args
        .first()
        .map(Path::new)
        .context(tr!("请填写可执行文件的绝对路径。"))?;

    ensure!(path.is_absolute(), tr!("请填写可执行文件的绝对路径。"));
    #[cfg(windows)]
    ensure!(
        path.extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe")),
        tr!("请选择 .exe 可执行文件。")
    );

    Ok(Some(args))
}

impl LaunchCommands {
    pub fn validate(&self) -> Result<()> {
        argv(&self.before).context(tr!("启动前命令"))?;
        argv(&self.after).context(tr!("退出后命令"))?;
        Ok(())
    }

    pub fn is_empty(&self) -> bool {
        self.before.trim().is_empty() && self.after.trim().is_empty()
    }
}

pub(super) fn execute(line: &str, request: &Request, game: &Path, control: &Control) -> Result<()> {
    let Some(args) = argv(line)? else {
        return Ok(());
    };

    let mut program = Command::new(&args[0]);
    program
        .args(&args[1..])
        .current_dir(
            Path::new(&args[0])
                .parent()
                .context(tr!("请填写可执行文件的绝对路径。"))?,
        )
        .env("BAMBOO_GAME_DIR", game)
        .env("BAMBOO_INSTANCE_DIR", &request.instance)
        .env("BAMBOO_GAME_VERSION", &request.version);
    run(&mut program, control, Duration::from_secs(60))
}

fn run(program: &mut Command, control: &Control, timeout: Duration) -> Result<()> {
    control.check_cancelled()?;
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        program.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    let mut child = program
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context(tr!("无法启动指定程序。"))?;
    let start = Instant::now();
    let status = (|| -> Result<_> {
        loop {
            if let Some(status) = child.try_wait()? {
                return Ok(status);
            }

            control.check_cancelled()?;
            ensure!(start.elapsed() < timeout, tr!("命令执行超时。"));
            std::thread::sleep(Duration::from_millis(30));
        }
    })();

    if status.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }

    let status = status?;
    ensure!(status.success(), tr_format!("程序退出异常 - {}", status));

    Ok(())
}

#[cfg(test)]
#[path = "../../../../test/core/minecraft/automation.rs"]
mod tests;
