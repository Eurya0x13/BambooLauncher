use std::{
    fs::File,
    io::{BufRead, BufReader, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};

use anyhow::{Context as _, Result, ensure};

#[cfg(any(target_os = "linux", target_os = "macos"))]
use super::game_directory;
#[cfg(any(target_os = "linux", windows))]
use super::scheduler;
#[cfg(target_os = "linux")]
use super::vulkan;
use super::{
    ArtifactChecker, Control, Event, ExecutionInputs, HostOptions, LaunchControl, LaunchLocks,
    Phase, Request, automation, graphics_runtime, host, java, log_path, process,
    settings::WindowMode,
};

pub(super) struct Runtime {
    pub(super) runtime: java::Runtime,
    lock: Option<File>,
}

impl Runtime {
    pub(super) fn resolve(
        request: &Request,
        required: u8,
        control: &Control,
        report: &impl Fn(Event),
    ) -> Result<Self> {
        let runtimes = request.root.join("runtimes");
        let runtime = java::resolve_runtime(&runtimes, &request.game.java, required, control)
            .context(tr!("选择游戏 Java"))?;

        java::check_loader_java(request.loader, required, runtime.major)?;

        let lock = java::hold_runtime(&runtimes, &runtime.executable)?;
        report(Event::PhaseFinished(
            Phase::Java,
            format!("Java {} - {}", runtime.version, runtime.arch),
        ));

        Ok(Self { runtime, lock })
    }

    pub(super) fn unified_gc(&self) -> bool {
        self.runtime.major >= 9
            && (self.runtime.vm_name.starts_with("OpenJDK ")
                || self.runtime.vm_name.starts_with("Java HotSpot("))
    }
}

pub(super) fn natives_parent(request: &Request) -> Result<PathBuf> {
    Ok(request.instance.clone())
}

pub(super) struct PreparedExecution {
    command: Command,
    mode: WindowMode,
    #[cfg(any(target_os = "linux", windows))]
    policy: Option<scheduler::Policy>,
    _runtime_lock: Option<File>,
    _locks: LaunchLocks,
    _natives: tempfile::TempDir,
}

impl PreparedExecution {
    pub(super) fn prepare(
        inputs: ExecutionInputs<'_>,
        _checker: &mut ArtifactChecker<'_>,
        log: &mut File,
        report: &impl Fn(Event),
    ) -> Result<(Self, Vec<String>)> {
        let ExecutionInputs {
            request,
            game,
            main,
            account_agent,
            mut jvm,
            #[cfg_attr(not(target_os = "linux"), allow(unused_mut))]
            mut args,
            runtime,
            locks,
            natives,
            control,
            ..
        } = inputs;

        if let Some(agent) = account_agent {
            jvm.push(agent.option(None)?);
            jvm.extend(agent.properties);
        }

        let host = HostOptions::read();
        let mut warnings = Vec::new();
        let mut command = java::java_command(&runtime.runtime.executable);

        #[cfg(target_os = "linux")]
        let (renderer, diagnostics) = vulkan::configure(
            &host,
            &mut command,
            &mut args,
            request,
            &runtime.runtime.arch,
            control,
            &mut warnings,
        )?;

        #[cfg(target_os = "linux")]
        {
            for detail in &diagnostics {
                writeln!(log, "Vulkan - {detail}")?;
            }

            let mut details = diagnostics;
            details.extend(warnings.iter().cloned());
            report(Event::GraphicsDiagnostics(details));
        }

        #[cfg(not(target_os = "linux"))]
        let renderer = {
            let _ = control;
            let opengl = request.game.requested_opengl();
            host.apply_opengl(&mut command, opengl, &mut warnings)
        };

        #[cfg(any(target_os = "linux", windows))]
        let policy = scheduler::prepare(
            request.game.java_scheduling,
            &runtime.runtime,
            &mut jvm,
            log,
        );
        command
            .current_dir(game)
            .args(&jvm)
            .arg(main)
            .args(args)
            .stdin(Stdio::null())
            .stdout(log.try_clone()?)
            .stderr(log.try_clone()?);

        #[cfg(any(target_os = "linux", target_os = "macos"))]
        for lock in std::iter::once(&locks.instance).chain(locks.content.as_ref()) {
            game_directory::inherit(&mut command, lock);
        }

        report(Event::PhaseFinished(Phase::Graphics, renderer.to_owned()));
        host::configure_priority(&mut command, request.game.priority);

        let mode = if request.window_mode == WindowMode::Borderless && !host.borderless {
            warnings.push(tr!("当前窗口系统无法设为全屏窗口，已跟随游戏。").into());
            WindowMode::FollowGame
        } else {
            request.window_mode
        };

        let heap = jvm
            .iter()
            .rev()
            .find(|arg| arg.starts_with("-Xmx"))
            .map(String::as_str)
            .unwrap_or("JVM 默认");
        writeln!(
            log,
            "Java {} - {}",
            runtime.runtime.version,
            runtime.runtime.executable.display()
        )?;
        writeln!(
            log,
            "游戏目录 {} - {heap} - 完整性检查 {}",
            game.display(),
            request.check_integrity
        )?;
        writeln!(
            log,
            "窗口 {:?} - 进程优先级 {:?} - 渲染器 {renderer}",
            mode, request.game.priority
        )?;

        Ok((
            Self {
                command,
                mode,
                #[cfg(any(target_os = "linux", windows))]
                policy,
                _runtime_lock: runtime.lock,
                _locks: locks,
                _natives: natives,
            },
            warnings,
        ))
    }

    pub(super) fn before_launch(
        &self,
        job: &LaunchControl,
        request: &Request,
        game: &Path,
        log: &mut File,
        report: &impl Fn(Event),
    ) -> Result<()> {
        if !job.0.commands.before.trim().is_empty() {
            report(Event::BeforeCommand);
            let _ = writeln!(log, "{}", tr!("正在执行启动前命令"));
            automation::execute(&job.0.commands.before, request, game, &job.0.control)
                .context(tr!("启动前命令失败"))?;
        }

        Ok(())
    }

    pub(super) fn execute(
        self,
        job: &LaunchControl,
        request: &Request,
        game: &Path,
        log: &mut File,
        report: &impl Fn(Event),
    ) -> Result<()> {
        let Self {
            command,
            mode,
            #[cfg(any(target_os = "linux", windows))]
            policy,
            _runtime_lock,
            _locks,
            _natives,
        } = self;

        spawn_and_wait(
            job,
            command,
            game,
            mode,
            request,
            log,
            #[cfg(any(target_os = "linux", windows))]
            policy,
            report,
        )
    }
}

#[allow(clippy::too_many_arguments)]
fn spawn_and_wait(
    job: &LaunchControl,
    mut command: Command,
    game: &Path,
    mode: WindowMode,
    request: &Request,
    log: &mut File,
    #[cfg(any(target_os = "linux", windows))] policy: Option<scheduler::Policy>,
    report: &impl Fn(Event),
) -> Result<()> {
    let process = &job.0.process;
    let mut spawned = false;
    let fullscreen = host::FullscreenOption::apply(game, mode)?;
    let result = (|| {
        let mut startup_output = File::open(log_path(&request.instance))?;
        startup_output.seek(SeekFrom::End(0))?;
        let mut child = command.spawn().context("创建 Minecraft 进程")?;
        spawned = true;
        let _attached = process.attach(child.id());
        report(Event::ProcessSpawned);

        if let Some(warning) = host::apply_child_priority(&child, request.game.priority) {
            let _ = writeln!(log, "{warning}");
            report(Event::Warning(warning));
        }

        #[cfg(any(target_os = "linux", windows))]
        let monitor =
            policy.and_then(
                |policy| match scheduler::Monitor::start(&child, policy, log) {
                    Ok(monitor) => Some(monitor),
                    Err(error) => {
                        let _ = writeln!(
                            log,
                            "Java scheduling - thread monitoring unavailable ({error})"
                        );
                        None
                    }
                },
            );

        if mode == WindowMode::Borderless
            && let Err(error) = host::apply_borderless(&mut child)
        {
            let warning = tr_format!("无法设置全屏窗口 - {error:#}", error = error);
            let _ = writeln!(log, "{warning}");
            report(Event::Warning(warning));
        }

        let mut graphics = graphics_runtime::RuntimeGraphics::default();
        let started = wait_for_game_start(
            &mut child,
            BufReader::new(startup_output),
            process,
            report,
            &mut graphics,
        );

        if graphics.has_evidence() {
            let details = graphics.details();
            for detail in &details {
                let _ = writeln!(log, "Minecraft - {detail}");
            }

            report(Event::GraphicsRuntime(details));
        }

        started?;

        #[cfg(any(target_os = "linux", windows))]
        if let Some(monitor) = &monitor {
            monitor.game_ready();
        }

        report(Event::Started);
        let exit = process
            .wait(&mut child, report)
            .context("获取 Minecraft 退出状态")?;
        ensure!(exit.success(), "Minecraft 异常退出（{exit}）");

        Ok(())
    })();

    if let Some(fullscreen) = fullscreen
        && let Err(error) = fullscreen.restore()
    {
        let warning = tr_format!("恢复游戏全屏选项失败 - {error:#}", error = error);
        let _ = writeln!(log, "{warning}");
        report(Event::Warning(warning));
    }

    if spawned && job.has_exit_command() {
        report(Event::AfterCommand);
        let _ = writeln!(log, "{}", tr!("正在执行退出后命令"));
        if let Err(error) =
            automation::execute(&job.0.commands.after, request, game, &job.0.control)
        {
            let warning = tr_format!("退出后命令失败 - {error:#}", error = error);
            let _ = writeln!(log, "{warning}");
            report(Event::Warning(warning));
        }
    }

    result
}

fn wait_for_game_start(
    child: &mut std::process::Child,
    mut output: impl BufRead,
    process: &process::Controller,
    report: &impl Fn(Event),
    graphics: &mut graphics_runtime::RuntimeGraphics,
) -> Result<()> {
    let mut line = Vec::new();
    loop {
        if let Some(status) = process
            .poll(child, report)
            .context("获取 Minecraft 退出状态")?
        {
            anyhow::bail!(tr_format!(
                "Minecraft 在完成启动前退出（{status}）。",
                status = status
            ));
        }

        if output.read_until(b'\n', &mut line)? == 0 {
            std::thread::sleep(Duration::from_millis(100));
            continue;
        }

        if line.ends_with(b"\n") {
            let message = String::from_utf8_lossy(&line);
            if line.len() <= 1024 {
                graphics.read_line(message.trim());
            }

            // Modern and legacy clients log texture atlas creation after renderer initialization.
            if message.contains("Created: ") && message.contains("atlas") {
                return Ok(());
            }

            line.clear();
        }
    }
}
