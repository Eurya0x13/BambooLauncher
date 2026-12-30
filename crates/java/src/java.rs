use std::{
    io::{Read, Seek as _, SeekFrom},
    path::Path,
    process::{Command, ExitStatus, Stdio},
    thread,
    time::{Duration, Instant},
};

#[cfg(not(target_os = "android"))]
use std::{collections::HashSet, fs, path::PathBuf};

use anyhow::{Context as _, Result, ensure};

use super::Control;

#[cfg(target_os = "android")]
mod android;
#[cfg(target_os = "android")]
pub use android::{
    BundledRuntime, android_runtime_health, android_runtimes, bundled_runtime,
    clear_android_runtime, java8_library_dir, processor_java, processor_java_command,
};

#[cfg(any(target_os = "android", test))]
pub const ANDROID_JAVA_VERSIONS: [u8; 4] = [8, 17, 21, 25];

#[cfg(any(target_os = "android", test))]
pub fn android_auto_java(required: u8) -> Option<u8> {
    ANDROID_JAVA_VERSIONS
        .into_iter()
        .find(|major| *major >= required)
}

#[cfg(any(target_os = "android", test))]
pub fn android_java_major(
    choice: &bamboo_instance::settings::JavaChoice,
    required: u8,
) -> Result<u8> {
    use bamboo_instance::settings::JavaChoice;

    let major = match choice {
        JavaChoice::Auto => android_auto_java(required).with_context(|| {
            tr_format!(
                "此 Android 应用未内置满足 Java {required} 要求的运行时。",
                required = required
            )
        })?,
        JavaChoice::Major(major) => {
            ensure!(
                *major >= required,
                tr_format!(
                    "此实例需要 Java {required} 或更高版本。",
                    required = required
                )
            );
            ensure!(
                ANDROID_JAVA_VERSIONS.contains(major),
                tr_format!("此 Android 应用未内置 Java {major}。", major = major)
            );
            *major
        }
        JavaChoice::Runtime(_) => anyhow::bail!(tr!(
            "Android 游戏使用应用内置的 Java。请选择自动或一个内置版本。"
        )),
    };

    Ok(major)
}

#[cfg(not(target_os = "android"))]
pub fn check_loader_java(
    loader: bamboo_instance::Loader,
    required: u8,
    selected: u8,
) -> Result<()> {
    use bamboo_instance::Loader;

    if required == 8 && matches!(loader, Loader::LiteLoader | Loader::OptiFine) {
        ensure!(selected == 8, tr!("此独立加载器需要使用 Java 8"));
    }

    Ok(())
}

#[cfg(any(target_os = "android", test))]
fn runtime_health(
    major: u8,
    installed: Option<String>,
    archive_size: impl FnOnce() -> Result<Option<usize>>,
) -> Result<String> {
    if let Some(version) = installed {
        return Ok(format!("Java {version}"));
    }

    ensure!(
        archive_size()?.is_some_and(|size| size > 0),
        tr_format!("APK 缺少 Java {major} 运行时归档。", major = major)
    );
    Ok(tr_format!("内置 Java {major}，启动时解包", major = major))
}

#[cfg(test)]
#[path = "../../../test/core/minecraft/runtime_health.rs"]
mod runtime_health_tests;

#[cfg(not(target_os = "android"))]
mod archive;
#[cfg(not(target_os = "android"))]
mod catalog;
#[cfg(not(target_os = "android"))]
mod managed;
#[cfg(not(target_os = "android"))]
mod registry;
#[cfg(not(target_os = "android"))]
pub use catalog::{Distribution, Release, releases};
#[cfg(not(target_os = "android"))]
pub use managed::{
    Runtime, RuntimeEntry, RuntimeOrigin, add_custom, discover, remove_runtime, set_runtime_enabled,
};
#[cfg(not(target_os = "android"))]
pub use managed::{hold_runtime, install_release, processor_java, resolve_runtime, select_runtime};

#[cfg(not(target_os = "android"))]
const JAVA_EXECUTABLE: &str = if cfg!(windows) { "java.exe" } else { "java" };

#[cfg(not(target_os = "android"))]
fn java_in(home: &Path) -> PathBuf {
    home.join("bin").join(JAVA_EXECUTABLE)
}

#[cfg(not(target_os = "android"))]
fn executables_in(directory: &Path) -> impl Iterator<Item = PathBuf> {
    fs::read_dir(directory)
        .into_iter()
        .flatten()
        .flatten()
        .flat_map(|entry| {
            let path = entry.path();

            [
                java_in(&path),
                #[cfg(target_os = "macos")]
                java_in(&path.join("Contents/Home")),
            ]
        })
}

#[cfg(not(target_os = "android"))]
fn system_paths() -> impl Iterator<Item = PathBuf> {
    let mut paths = Vec::new();
    if let Some(home) = std::env::var_os("JAVA_HOME") {
        paths.push(java_in(Path::new(&home)));
    }

    if let Some(path) = std::env::var_os("PATH") {
        paths.extend(std::env::split_paths(&path).map(|dir| dir.join(JAVA_EXECUTABLE)));
    }

    #[cfg(target_os = "linux")]
    for directory in ["/usr/lib/jvm", "/usr/lib64/jvm", "/usr/java"] {
        paths.extend(executables_in(Path::new(directory)));
    }

    #[cfg(target_os = "macos")]
    {
        // The system stub can open a Java-install prompt instead of reporting a JVM.
        paths.retain(|path| path != Path::new("/usr/bin/java"));
        paths.extend(executables_in(Path::new(
            "/Library/Java/JavaVirtualMachines",
        )));

        if let Some(home) = dirs::home_dir() {
            paths.extend(executables_in(
                &home.join("Library/Java/JavaVirtualMachines"),
            ));
        }

        for prefix in ["/opt/homebrew/opt", "/usr/local/opt"] {
            if let Ok(formulae) = fs::read_dir(prefix) {
                paths.extend(formulae.flatten().filter_map(|formula| {
                    let name = formula.file_name();
                    let name = name.to_str()?;

                    if name != "openjdk" && !name.starts_with("openjdk@") {
                        return None;
                    }

                    Some(java_in(
                        &formula.path().join("libexec/openjdk.jdk/Contents/Home"),
                    ))
                }));
            }
        }
    }

    #[cfg(windows)]
    for variable in ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"] {
        if let Some(program_files) = std::env::var_os(variable) {
            for vendor in [
                "Java",
                "Eclipse Adoptium",
                "Microsoft",
                "Zulu",
                "Azul Systems",
            ] {
                paths.extend(executables_in(&Path::new(&program_files).join(vendor)));
            }
        }
    }

    let mut seen = HashSet::new();

    paths
        .into_iter()
        .filter(|path| path.is_absolute())
        .filter_map(|path| path.canonicalize().ok())
        .filter(move |path| path.is_file() && seen.insert(path.clone()))
}

fn major_version(version: &str) -> Option<u8> {
    let version = version.strip_prefix("1.").unwrap_or(version);

    version
        .split(|c: char| !c.is_ascii_digit())
        .next()?
        .parse()
        .ok()
}

pub fn java_command(path: &Path) -> Command {
    let mut command = Command::new(path);
    command
        .env_remove("JAVA_TOOL_OPTIONS")
        .env_remove("JDK_JAVA_OPTIONS")
        .env_remove("_JAVA_OPTIONS");
    command
}

pub fn run_java(
    mut command: Command,
    limit: Duration,
    control: &Control,
) -> Result<(ExitStatus, String)> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        command.creation_flags(0x0800_0000);
    }
    let mut log = tempfile::tempfile()?;
    let mut process = command
        .stdin(Stdio::null())
        .stdout(Stdio::from(log.try_clone()?))
        .stderr(Stdio::from(log.try_clone()?))
        .spawn()
        .context("启动后台 Java 进程")?;
    let started = Instant::now();
    let status = loop {
        if let Some(status) = process.try_wait()? {
            break status;
        }

        if let Err(error) = control.check_cancelled().and_then(|()| {
            ensure!(started.elapsed() <= limit, "后台 Java 进程超时");
            Ok(())
        }) {
            let _ = process.kill();
            let _ = process.wait();
            return Err(error);
        }

        thread::sleep(Duration::from_millis(40));
    };
    let size = log.metadata()?.len();

    log.seek(SeekFrom::Start(size.saturating_sub(16 * 1024)))?;
    let mut tail = Vec::new();
    log.take(16 * 1024).read_to_end(&mut tail)?;

    Ok((status, String::from_utf8_lossy(&tail).into_owned()))
}
