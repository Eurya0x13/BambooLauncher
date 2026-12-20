use std::{
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

use anyhow::{Context as _, Result, ensure};

use super::{
    Control, HostOptions, Request,
    graphics::{
        Device, NativeRequirements, accepts_graphics_backend, enumerate, native_requirements,
        prefers_vulkan, set_backend,
    },
};
use crate::minecraft::settings::{OpenGlRenderer, VulkanDriver};

pub mod gpu;

pub const PROBE_ARGUMENT: &str = "--bamboo-vulkan-probe";
const RESULT_PREFIX: &str = "BAMBOO_VULKAN_RESULT ";
const PROBE_TIMEOUT: Duration = Duration::from_secs(3);
type Devices = std::result::Result<Vec<Device>, String>;

struct Candidate {
    path: PathBuf,
    devices: Devices,
}

struct Catalog {
    system: Devices,
    candidates: Vec<Candidate>,
}

impl Catalog {
    fn read(paths: &[PathBuf], control: &Control) -> Result<Self> {
        let system = run_probe(None, control).map_err(|error| format!("{error:#}"));
        let mut candidates = Vec::with_capacity(paths.len());

        for path in paths {
            control.check_cancelled()?;
            let devices = run_probe(Some(path), control).map_err(|error| format!("{error:#}"));
            candidates.push(Candidate {
                path: path.clone(),
                devices,
            });
        }

        control.check_cancelled()?;

        Ok(Self { system, candidates })
    }

    fn diagnostics(&self, requirements: Option<NativeRequirements>) -> Vec<String> {
        let display = |name: &str, devices: &Devices| match devices {
            Ok(devices) => format!(
                "{name} - {}",
                devices
                    .iter()
                    .map(|device| device.diagnostic(requirements))
                    .collect::<Vec<_>>()
                    .join(" / ")
            ),
            Err(error) => format!("{name} - {error}"),
        };

        std::iter::once(display(tr!("系统默认"), &self.system))
            .chain(self.candidates.iter().map(|candidate| {
                display(&candidate.path.display().to_string(), &candidate.devices)
            }))
            .collect()
    }

    fn pick(
        &self,
        driver: &VulkanDriver,
        requirements: Option<NativeRequirements>,
        warnings: &mut Vec<String>,
    ) -> Option<Pick<'_>> {
        let usable = |devices: &Devices| -> bool {
            devices.as_ref().is_ok_and(|devices| {
                devices.iter().any(|device| {
                    requirements.is_none_or(|requirements| {
                        device.verifies_native_requirements(requirements)
                    })
                })
            })
        };

        if let VulkanDriver::Manifest(path) = driver {
            if let Some(candidate) = self
                .candidates
                .iter()
                .find(|candidate| &candidate.path == path)
                && usable(&candidate.devices)
            {
                return Some(Pick {
                    manifest: Some(&candidate.path),
                    devices: candidate.devices.as_ref().ok()?,
                });
            }

            warnings.push(
                if usable(&self.system) {
                    tr!("所选 Vulkan 驱动未通过检查，改用系统默认 Vulkan 驱动。")
                } else {
                    tr!("所选 Vulkan 驱动和系统默认 Vulkan 驱动均未通过检查。")
                }
                .into(),
            );
        }

        usable(&self.system).then_some(())?;

        Some(Pick {
            manifest: None,
            devices: self.system.as_ref().ok()?,
        })
    }
}

#[derive(Clone, Copy)]
struct Pick<'a> {
    manifest: Option<&'a Path>,
    devices: &'a [Device],
}

/// Read the available driver/device labels off the UI thread. The startup check
/// performs its own scan so that it sees changes made since settings were opened.
pub fn menu_drivers(paths: &[PathBuf]) -> Vec<(PathBuf, String)> {
    let control = Control::default();

    paths
        .iter()
        .filter_map(|path| {
            let devices = run_probe(Some(path), &control).ok()?;
            let labels = devices
                .iter()
                .map(Device::label)
                .collect::<Vec<_>>()
                .join(" / ");
            Some((path.clone(), labels))
        })
        .collect()
}

fn manifest_environment(command: &mut Command, path: &Path) {
    command
        .env("VK_DRIVER_FILES", path)
        .env("VK_ICD_FILENAMES", path);
}

fn run_probe(path: Option<&Path>, control: &Control) -> Result<Vec<Device>> {
    control.check_cancelled()?;
    let mut output = tempfile::tempfile()?;

    // A rebuild can unlink the running binary. Linux can still execute its inode
    // through procfs, while current_exe() may return a stale "(deleted)" path.
    #[cfg(target_os = "linux")]
    let mut command = Command::new("/proc/self/exe");
    #[cfg(not(target_os = "linux"))]
    let mut command = Command::new(std::env::current_exe()?);

    command
        .arg(PROBE_ARGUMENT)
        .stdin(Stdio::null())
        .stdout(output.try_clone()?)
        .stderr(Stdio::null());

    if let Some(path) = path {
        manifest_environment(&mut command, path);
    }

    let mut child = command.spawn().context(tr!("无法启动 Vulkan 探测进程"))?;
    let deadline = Instant::now() + PROBE_TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline && control.check_cancelled().is_ok() => {
                std::thread::sleep(Duration::from_millis(15));
            }
            outcome => {
                let _ = child.kill();
                let _ = child.wait();
                control.check_cancelled()?;
                outcome?;
                anyhow::bail!(tr!("Vulkan 驱动探测超时"));
            }
        }
    };

    ensure!(
        status.success(),
        "{}",
        tr_format!("Vulkan 探测进程异常退出 - {}", status)
    );
    output.seek(SeekFrom::Start(0))?;
    let mut bytes = Vec::new();
    output.take(128 * 1024).read_to_end(&mut bytes)?;
    let payload = bytes
        .split(|byte| *byte == b'\n')
        .filter_map(|line| line.strip_prefix(RESULT_PREFIX.as_bytes()))
        .last()
        .context(tr!("Vulkan 探测进程未返回结果"))?;
    let devices: Devices = serde_json::from_slice(payload)?;
    let devices = devices.map_err(anyhow::Error::msg)?;

    ensure!(
        !devices.is_empty(),
        "{}",
        tr!("未检测到可用于图形渲染的 Vulkan 设备")
    );

    Ok(devices)
}

/// Entry point for the launcher binary's isolated, headless probe.
pub fn write_probe_result() -> Result<()> {
    let result: Devices = enumerate().map_err(|error| format!("{error:#}"));
    writeln!(
        std::io::stdout().lock(),
        "\n{RESULT_PREFIX}{}",
        serde_json::to_string(&result)?
    )?;
    Ok(())
}

fn java_matches_host(arch: &str) -> bool {
    match (std::env::consts::ARCH, arch) {
        ("x86_64", "amd64") | ("aarch64", "arm64") | ("x86", "i386" | "i686") => true,
        (host, java) => java == host,
    }
}

fn needs_vulkan_probe(host: &HostOptions, request: &Request, java_arch: &str) -> bool {
    java_matches_host(java_arch)
        && ((prefers_vulkan(request.game.api, native_requirements(&request.version))
            && accepts_graphics_backend(&request.version))
            || (host.zink && request.game.requested_opengl() == OpenGlRenderer::Zink))
}

pub(super) fn configure(
    host: &HostOptions,
    command: &mut Command,
    args: &mut Vec<String>,
    request: &Request,
    java_arch: &str,
    control: &Control,
    warnings: &mut Vec<String>,
) -> Result<(&'static str, Vec<String>)> {
    let catalog = needs_vulkan_probe(host, request, java_arch)
        .then(|| Catalog::read(&host.vulkan_drivers, control))
        .transpose()?;

    Ok(configure_from_catalog(
        host,
        command,
        args,
        request,
        java_arch,
        catalog.as_ref(),
        warnings,
    ))
}

fn configure_from_catalog(
    host: &HostOptions,
    command: &mut Command,
    args: &mut Vec<String>,
    request: &Request,
    java_arch: &str,
    catalog: Option<&Catalog>,
    warnings: &mut Vec<String>,
) -> (&'static str, Vec<String>) {
    let version_requirements = native_requirements(&request.version);
    let backend_option = version_requirements.is_some();
    let game = &request.game;
    let native = prefers_vulkan(game.api, version_requirements);
    let requirements = version_requirements.filter(|_| native);
    let mut diagnostics = catalog
        .map(|catalog| catalog.diagnostics(requirements))
        .unwrap_or_default();
    let opengl = game.requested_opengl();
    let compatible = java_matches_host(java_arch);
    let zink = opengl == OpenGlRenderer::Zink && host.zink && compatible;

    let pick = if native && backend_option && compatible {
        catalog.and_then(|catalog| catalog.pick(&game.vulkan, requirements, warnings))
    } else {
        None
    };

    let use_native = pick.is_some();

    if native && !backend_option {
        warnings
            .push(tr!("原生 Vulkan 检查从 Minecraft 26.2 正式版起生效，本次使用 OpenGL。").into());
    } else if (native || zink) && !compatible {
        warnings.push(tr!("Java 与启动器架构不同，无法验证 Vulkan 驱动，已回退到 OpenGL。").into());
    } else if native && !use_native {
        warnings.push(
            if catalog.is_some_and(|catalog| catalog.system.is_ok()) {
                tr!("Vulkan 设备未满足 Minecraft 的启动要求，已回退到 OpenGL。")
            } else {
                tr!("Vulkan 探测失败，无法确认设备兼容性，已回退到 OpenGL。详情请查看启动日志。")
            }
            .into(),
        );
    }

    // Zink can work even when the ICD lacks Minecraft's native extensions.
    let pick = pick.or_else(|| {
        if !zink {
            return None;
        }

        let mut gl_warnings = Vec::new();
        let choice = catalog?.pick(&game.vulkan, None, &mut gl_warnings);

        if !native || !backend_option {
            warnings.extend(gl_warnings);
        }

        choice
    });
    let requirements = requirements.filter(|_| use_native);

    if let Some(pick) = pick {
        if let Some(path) = pick.manifest {
            manifest_environment(command, path);
        }

        diagnostics.push(tr_format!(
            "启动选用的 Vulkan ICD - {} - {}",
            pick.manifest
                .map_or_else(|| tr!("系统默认").into(), |path| path.display().to_string()),
            pick.devices
                .iter()
                .filter(|device| requirements
                    .is_none_or(|requirements| device.verifies_native_requirements(requirements)))
                .map(Device::label)
                .collect::<Vec<_>>()
                .join(" / ")
        ));
    }

    if backend_option {
        set_backend(args, if use_native { "vulkan" } else { "opengl" });
    }

    let renderer = if opengl == OpenGlRenderer::Zink && (!zink || pick.is_none()) {
        warnings.push(
            tr!("当前宿主没有检测到 Mesa Zink 与可用 Vulkan 驱动，已回退到系统 OpenGL。").into(),
        );
        OpenGlRenderer::System
    } else {
        opengl
    };

    // Minecraft retries OpenGL inside the same JVM after vkCreateDevice fails.
    let label = host.apply_opengl(command, renderer, warnings);

    if use_native {
        diagnostics.push(tr_format!("备用 OpenGL 渲染器 - {}", label));
        gpu::configure(
            command,
            &game.gpu,
            gpu::Backend::Vulkan,
            &mut diagnostics,
            warnings,
        );
        return (tr!("原生 Vulkan 优先"), diagnostics);
    }

    let backend = match renderer {
        OpenGlRenderer::LlvmPipe if host.software_gl => gpu::Backend::Software,
        OpenGlRenderer::Zink if host.zink => gpu::Backend::Zink,
        _ => gpu::Backend::OpenGl,
    };
    gpu::configure(command, &game.gpu, backend, &mut diagnostics, warnings);

    (label, diagnostics)
}

#[cfg(test)]
#[path = "../../../../../test/core/minecraft/launch_vulkan.rs"]
mod tests;
