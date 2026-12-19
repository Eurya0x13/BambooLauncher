use std::{
    collections::HashSet,
    fs::{self, File, TryLockError},
    io,
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

use anyhow::{Context as _, Result, ensure};

use super::{
    archive,
    catalog::{Checksum, Distribution, Release, releases, version_key},
    java_command, java_in, major_version,
    registry::Registry,
    run_java, system_paths,
};
use crate::minecraft::{Control, Stage, data_dir, files, settings::JavaChoice, transfer};

const ARCHIVE_LIMIT: u64 = 512 * 1024 * 1024;

#[derive(Clone, serde::Serialize)]
pub struct Runtime {
    pub(crate) executable: PathBuf,
    pub(crate) major: u8,
    pub(crate) version: String,
    pub(crate) vendor: String,
    #[serde(skip)]
    pub(crate) vm_name: String,
    pub arch: String,
}

impl Runtime {
    fn probe(path: PathBuf, control: &Control) -> Result<Self> {
        control.check_cancelled()?;
        let mut command = java_command(&path);
        command.args(["-XshowSettings:properties", "-version"]);
        let (status, output) = run_java(command, Duration::from_secs(8), control)?;
        ensure!(
            status.success(),
            "Java 检查失败（{status}）\n{}",
            output.trim()
        );
        let property = |key: &str| {
            output.lines().find_map(|line| {
                let (name, value) = line.split_once('=')?;
                (name.trim() == key).then(|| value.trim())
            })
        };
        let version = property("java.version").context("无法读取 Java 版本")?;
        let major = major_version(version).context("Java 版本号无效")?;
        let arch = property("os.arch").context("无法读取 Java 架构")?;
        let compatible = match std::env::consts::ARCH {
            "x86_64" => matches!(arch, "amd64" | "x86_64"),
            "aarch64" => matches!(arch, "aarch64" | "arm64"),
            "x86" => matches!(arch, "x86" | "i386" | "i486" | "i586" | "i686"),
            host => host == arch,
        };

        ensure!(compatible, "Java 架构 {arch} 与启动器架构不匹配");

        Ok(Self {
            executable: path,
            major,
            version: version.to_owned(),
            vm_name: property("java.vm.name").unwrap_or_default().to_owned(),
            vendor: property("java.vendor").unwrap_or_default().to_owned(),
            arch: arch.to_owned(),
        })
    }
}

#[derive(Clone, serde::Serialize)]
pub enum RuntimeOrigin {
    Managed(String),
    System,
    Custom,
}

impl RuntimeOrigin {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Managed(_) => tr!("启动器管理"),
            Self::System => tr!("本机检测"),
            Self::Custom => tr!("自定义路径"),
        }
    }

    fn major(&self) -> Option<u8> {
        match self {
            Self::Managed(installation) => managed_version(installation).map(|(major, _)| major),
            _ => None,
        }
    }

    fn registry_key<'a>(&'a self, executable: &'a Path) -> &'a Path {
        match self {
            Self::Managed(installation) => Path::new(installation),
            _ => executable,
        }
    }
}

#[derive(Clone, serde::Serialize)]
pub struct RuntimeEntry {
    pub executable: PathBuf,
    pub origin: RuntimeOrigin,
    pub enabled: bool,
    pub runtime: Option<Runtime>,
}

impl RuntimeEntry {
    pub fn major(&self) -> Option<u8> {
        self.runtime
            .as_ref()
            .map(|runtime| runtime.major)
            .or_else(|| self.origin.major())
    }

    pub fn available(&self) -> bool {
        self.enabled && self.runtime.is_some()
    }

    pub fn label(&self) -> String {
        if let RuntimeOrigin::Managed(installation) = &self.origin
            && let Some((_, Some((distribution, version)))) = managed_version(installation)
        {
            return format!("{} {version}", distribution.label());
        }

        self.runtime.as_ref().map_or_else(
            || tr!("无法检测版本").into(),
            |runtime| {
                format!("{} {}", runtime.vendor, runtime.version)
                    .trim()
                    .to_owned()
            },
        )
    }

    pub fn matches_release(&self, release: &Release) -> bool {
        let (RuntimeOrigin::Managed(installation), Some(runtime)) = (&self.origin, &self.runtime)
        else {
            return false;
        };

        installation == &release.installation()
            || (installation == &format!("java-{}", release.major)
                && release.distribution == Distribution::Zulu
                && runtime.vendor.starts_with("Azul")
                && runtime.version.replace("1.8.0_", "8.0.") == release.version)
    }
}

fn managed_version(name: &str) -> Option<(u8, Option<(Distribution, &str)>)> {
    let mut segments = name.strip_prefix("java-")?.splitn(3, '-');
    let major = segments
        .next()?
        .parse::<u8>()
        .ok()
        .filter(|&major| major > 0)?;

    let Some(distribution) = segments.next() else {
        return Some((major, None));
    };

    let distribution = Distribution::ALL
        .into_iter()
        .find(|vendor| vendor.key() == distribution)?;
    let version = segments
        .next()
        .filter(|version| version_key(version) && files::valid_path_component(version))?;

    Some((major, Some((distribution, version))))
}

fn runtime_root() -> Result<PathBuf> {
    Ok(data_dir()?.join("runtimes"))
}

pub fn discover() -> Result<Vec<RuntimeEntry>> {
    let root = runtime_root()?;
    discover_at(&root, &Control::default())
}

fn discover_at(root: &Path, control: &Control) -> Result<Vec<RuntimeEntry>> {
    let registry = Registry::load(root)?;
    let mut runtimes = Vec::new();

    for (executable, origin) in candidates(root, &registry)? {
        control.check_cancelled()?;
        let runtime = probe_candidate(&executable, &origin, control);
        runtimes.push(RuntimeEntry {
            enabled: !registry.disabled.contains(origin.registry_key(&executable)),
            executable,
            origin,
            runtime,
        });
    }

    runtimes.sort_by_key(|entry| entry.major().unwrap_or(u8::MAX));

    Ok(runtimes)
}

fn runtime_executable(directory: &Path) -> Option<PathBuf> {
    [
        java_in(directory),
        #[cfg(target_os = "macos")]
        java_in(&directory.join("Contents/Home")),
    ]
    .into_iter()
    .find(|path| path.is_file())
}

fn owned_executable(directory: &Path) -> Option<PathBuf> {
    if !directory.symlink_metadata().ok()?.is_dir() {
        return None;
    }

    let Some(executable) = runtime_executable(directory) else {
        return Some(java_in(directory));
    };

    let path = executable.canonicalize().ok()?;

    path.starts_with(directory.canonicalize().ok()?)
        .then_some(path)
}

fn candidates(root: &Path, registry: &Registry) -> Result<Vec<(PathBuf, RuntimeOrigin)>> {
    let mut managed = Vec::new();
    match fs::read_dir(root) {
        Ok(directories) => {
            for entry in directories.flatten() {
                let Ok(name) = entry.file_name().into_string() else {
                    continue;
                };

                if managed_version(&name).is_some()
                    && let Some(executable) = owned_executable(&entry.path())
                {
                    managed.push((name, executable));
                }
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error).context("读取已安装的 Java 运行时"),
    }

    // Keep the existing managed installation as the first compatible choice.
    managed.sort_by(|(left, _), (right, _)| {
        left.len().cmp(&right.len()).then_with(|| left.cmp(right))
    });
    let mut paths: Vec<_> = managed
        .into_iter()
        .map(|(name, executable)| (executable, RuntimeOrigin::Managed(name)))
        .collect();
    paths.extend(
        registry
            .custom
            .iter()
            .cloned()
            .map(|path| (path, RuntimeOrigin::Custom)),
    );
    paths.extend(system_paths().map(|path| (path, RuntimeOrigin::System)));
    let mut seen = HashSet::new();
    paths.retain(|(path, _)| seen.insert(path.clone()));

    Ok(paths)
}

fn probe_candidate(
    executable: &Path,
    origin: &RuntimeOrigin,
    control: &Control,
) -> Option<Runtime> {
    if !executable.is_file() {
        return None;
    }

    Runtime::probe(executable.to_owned(), control)
        .ok()
        .filter(|runtime| origin.major().is_none_or(|major| runtime.major == major))
}

pub fn add_custom(path: &Path) -> Result<()> {
    let filename = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    ensure!(
        path.is_absolute()
            && ["java", "java.exe"]
                .iter()
                .any(|name| filename.eq_ignore_ascii_case(name)),
        tr!("请选择 java 或 java.exe 的绝对路径")
    );
    let executable = path
        .canonicalize()
        .context(tr!("找不到所选 Java 可执行文件"))?;
    ensure!(executable.is_file(), tr!("所选路径不是 Java 可执行文件"));
    let root = runtime_root()?;
    let registry = Registry::load(&root)?;
    ensure!(
        !candidates(&root, &registry)?
            .iter()
            .any(|(path, _)| path == &executable),
        tr!("此路径已在运行时列表中")
    );
    Runtime::probe(executable.clone(), &Control::default()).context(tr!("验证自定义 Java"))?;

    Registry::update(&root, |registry| {
        ensure!(
            !registry.custom.contains(&executable),
            tr!("此路径已在运行时列表中")
        );
        registry.custom.push(executable);
        Ok(())
    })
}

pub fn set_runtime_enabled(entry: &RuntimeEntry, enabled: bool) -> Result<()> {
    set_enabled_at(&runtime_root()?, entry, enabled)
}

fn set_enabled_at(root: &Path, entry: &RuntimeEntry, enabled: bool) -> Result<()> {
    let key = entry.origin.registry_key(&entry.executable);

    Registry::update(root, |registry| {
        if enabled {
            registry.disabled.remove(key);
        } else {
            registry.disabled.insert(key.to_owned());
        }

        Ok(())
    })
}

pub fn remove_runtime(entry: &RuntimeEntry) -> Result<()> {
    remove_at(&runtime_root()?, entry)
}

fn remove_at(root: &Path, entry: &RuntimeEntry) -> Result<()> {
    let clear_registration = |registry: &mut Registry| {
        registry.custom.retain(|path| path != &entry.executable);
        registry
            .disabled
            .remove(entry.origin.registry_key(&entry.executable));
        Ok(())
    };
    let installation = match &entry.origin {
        RuntimeOrigin::System => anyhow::bail!("本机检测到的 Java 由系统管理"),
        RuntimeOrigin::Custom => return Registry::update(root, clear_registration),
        RuntimeOrigin::Managed(installation) => installation,
    };
    ensure!(managed_version(installation).is_some(), "Java 安装目录无效");
    let lock = installation_lock_file(root, installation)?;
    lock.try_lock()
        .context(tr!("Java 运行时正在使用或安装，请稍后重试"))?;
    let directory = root.join(installation);
    ensure!(
        owned_executable(&directory).as_ref() == Some(&entry.executable),
        tr!("Java 安装路径已变化，请重新检查")
    );
    let work = tempfile::Builder::new()
        .prefix(".java-remove-")
        .tempdir_in(root)?;
    let removed = work.path().join("runtime");
    fs::rename(&directory, &removed).context("移出启动器管理的 Java 运行时")?;

    if let Err(error) = Registry::update(root, clear_registration) {
        if let Err(restore) = fs::rename(&removed, &directory) {
            let original = work.keep().join("runtime");
            anyhow::bail!(
                "保存配置失败（{error:#}）。恢复失败（{restore}），原文件位于 {}",
                original.display()
            );
        }

        return Err(error);
    }

    work.close().context("清理已移出的 Java 运行时")
}

fn find_runtime(
    root: &Path,
    matches: impl Fn(u8) -> bool,
    control: &Control,
) -> Result<Option<Runtime>> {
    let registry = Registry::load(root)?;
    for (executable, origin) in candidates(root, &registry)? {
        control.checkpoint()?;

        if registry.disabled.contains(origin.registry_key(&executable))
            || origin.major().is_some_and(|major| !matches(major))
        {
            continue;
        }

        if let Some(runtime) = probe_candidate(&executable, &origin, control)
            && matches(runtime.major)
        {
            return Ok(Some(runtime));
        }
    }

    control.check_cancelled()?;
    Ok(None)
}

pub(in crate::minecraft) fn processor_java(
    root: &Path,
    preferred: &Runtime,
    minimum: u8,
    control: &Control,
) -> Result<PathBuf> {
    if preferred.major >= minimum {
        return Ok(preferred.executable.clone());
    }

    find_runtime(root, |major| major >= minimum, control)?
        .map(|runtime| runtime.executable)
        .with_context(|| {
            tr_format!(
                "加载器处理器需要 Java {minimum} 或更高版本。请在设置中启用或安装后重试。",
                minimum = minimum
            )
        })
}

pub(in crate::minecraft) fn resolve_runtime(
    root: &Path,
    choice: &JavaChoice,
    required: u8,
    control: &Control,
) -> Result<Runtime> {
    select_runtime(root, choice, required, control, true)
}

pub(in crate::minecraft) fn select_runtime(
    root: &Path,
    choice: &JavaChoice,
    required: u8,
    control: &Control,
    allow_install: bool,
) -> Result<Runtime> {
    let runtime = match choice {
        JavaChoice::Auto => ensure_runtime(root, required, control, allow_install)?,
        JavaChoice::Major(major) => {
            ensure!(
                *major >= required,
                "游戏需要 Java {required} 或更高版本，当前选择为 Java {major}"
            );
            ensure_runtime(root, *major, control, allow_install)?
        }
        JavaChoice::Runtime(path) => {
            control.stage(Stage::JavaCheck, Some(path.display().to_string()));
            let registry = Registry::load(root)?;
            let (path, origin) = candidates(root, &registry)?
                .into_iter()
                .find(|(executable, _)| executable == path)
                .context(tr!(
                    "所选 Java 路径已失效。可在 Java 运行时中重新检查，或改用自动选择。"
                ))?;
            ensure!(
                !registry.disabled.contains(origin.registry_key(&path)),
                tr!("所选 Java 运行时已禁用。可重新启用，或改用自动选择。")
            );

            Runtime::probe(path, control).context("验证所选 Java 运行时")?
        }
    };
    ensure!(
        runtime.major >= required,
        "游戏需要 Java {required} 或更高版本，当前选择为 Java {}",
        runtime.major
    );
    Ok(runtime)
}

fn ensure_runtime(
    root: &Path,
    major: u8,
    control: &Control,
    allow_install: bool,
) -> Result<Runtime> {
    control.stage(Stage::JavaCheck, Some(format!("Java {major}")));

    if let Some(runtime) = find_runtime(root, |version| version == major, control)? {
        return Ok(runtime);
    }

    ensure!(allow_install, tr_format!("未找到可用的 Java {}", major));
    let release = releases(Distribution::Zulu, major)?
        .into_iter()
        .next()
        .with_context(|| {
            tr_format!(
                "当前平台暂无可安装的 Java {major} JRE。可添加可用的本机 Java。",
                major = major
            )
        })?;
    ensure!(
        !Registry::load(root)?
            .disabled
            .contains(Path::new(&release.installation())),
        "Java {major} 的运行时已禁用，请在设置中启用或安装其他发行版"
    );

    install_release(root, &release, control)
}

fn installation_lock_file(root: &Path, installation: &str) -> Result<File> {
    fs::create_dir_all(root).context("创建 Java 运行时目录")?;

    File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join(format!(".{installation}.lock")))
        .context("打开 Java 安装目录锁")
}

pub(in crate::minecraft) fn hold_runtime(root: &Path, executable: &Path) -> Result<Option<File>> {
    let root = root.canonicalize().unwrap_or_else(|_| root.to_owned());
    let Some(installation) = executable
        .strip_prefix(&root)
        .ok()
        .and_then(|path| path.iter().next())
        .and_then(|part| part.to_str())
        .filter(|name| managed_version(name).is_some())
    else {
        return Ok(None);
    };

    let lock = installation_lock_file(&root, installation)?;

    lock.try_lock_shared()
        .context("Java 运行时正在安装或移除")?;
    ensure!(executable.is_file(), "所选 Java 运行时已移除");

    Ok(Some(lock))
}

fn lock_installation(root: &Path, installation: &str, control: &Control) -> Result<File> {
    let lock = installation_lock_file(root, installation)?;
    loop {
        control.checkpoint()?;

        match lock.try_lock() {
            Ok(()) => return Ok(lock),
            Err(TryLockError::WouldBlock) => thread::sleep(Duration::from_millis(120)),
            Err(TryLockError::Error(error)) => return Err(error).context("锁定 Java 安装目录"),
        }
    }
}

pub(in crate::minecraft) fn install_release(
    root: &Path,
    release: &Release,
    control: &Control,
) -> Result<Runtime> {
    control.stage(Stage::JavaCheck, Some(release.label()));
    let installation = release.installation();
    let destination = root.join(&installation);
    let _lock = lock_installation(root, &installation, control)?;

    if let Some(executable) = owned_executable(&destination)
        && let Some(runtime) =
            probe_candidate(&executable, &RuntimeOrigin::Managed(installation), control)
    {
        return Ok(runtime);
    }

    let work = tempfile::Builder::new()
        .prefix(".java-install-")
        .tempdir_in(root)?;
    let archive = release.download(&work.path().join("runtime-archive"), control)?;
    control.stage(
        Stage::JavaSetup,
        Some(format!("解压并检查 {}", release.label())),
    );
    let extracted = work.path().join("extracted");
    fs::create_dir(&extracted)?;
    archive::extract(archive, release.archive, &extracted, control)?;
    let mut directories = fs::read_dir(&extracted)?;
    let home = directories.next().context("JRE 归档为空")??;
    ensure!(
        home.file_type()?.is_dir() && directories.next().is_none(),
        "JRE 归档目录结构无效"
    );
    let home = home.path();
    let executable = runtime_executable(&home).context("JRE 归档中缺少 Java 可执行文件")?;
    let mut runtime = Runtime::probe(executable, control)
        .with_context(|| format!("验证下载的 Java {}", release.major))?;

    ensure!(
        runtime.major == release.major,
        "下载的 Java 版本与所选版本不一致"
    );
    runtime.executable = destination.join(runtime.executable.strip_prefix(&home)?);

    control.checkpoint()?;
    let backup = work.path().join("previous");
    let replaced = match destination.symlink_metadata() {
        Ok(_) => {
            fs::rename(&destination, &backup).context("暂存原 Java 运行时")?;
            true
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => false,
        Err(error) => return Err(error).context("检查 Java 安装目录"),
    };

    if let Err(error) = fs::rename(&home, &destination) {
        if replaced && let Err(restore) = fs::rename(&backup, &destination) {
            let original = work.keep().join("previous");
            anyhow::bail!(
                "发布 Java 运行时失败（{error}）。恢复失败（{restore}），原文件位于 {}",
                original.display()
            );
        }

        return Err(error).context("发布 Java 运行时");
    }

    Ok(runtime)
}

impl Release {
    fn download(&self, path: &Path, control: &Control) -> Result<File> {
        ensure!(self.valid(), "JRE 包地址或校验值无效");
        let digest = match &self.checksum {
            Checksum::Sha256(value) | Checksum::Sha1(value) => value,
        };
        let partial = control
            .download_cache
            .as_ref()
            .map(|cache| cache.join(format!("java-{digest}.part")));
        control.stage(Stage::JavaFiles, Some(self.filename.clone()));
        let previous = control.snapshot();
        let announced = std::cell::Cell::new(None);
        let in_plan = super::super::download::runtime_size(control, self.size);

        let worker = if in_plan {
            super::super::RUNTIME_WORKER
        } else {
            control.totals(
                previous.files + 1,
                self.size.map_or(0, |size| previous.bytes + size),
            );
            0
        };

        control.begin_in(worker, &self.filename, in_plan.then_some(Stage::JavaCheck));
        let digest = match &self.checksum {
            Checksum::Sha256(s) => transfer::Expected::Sha256(s),
            Checksum::Sha1(s) => transfer::Expected::Sha1(s, None),
        };
        let object = transfer::Object {
            size: self.size,
            limit: ARCHIVE_LIMIT,
            digest,
            split: true,
        };
        let trace = transfer::trace::begin(Stage::JavaFiles, self.size);
        let path = partial.as_deref().unwrap_or(path);

        let progress = |bytes, size: Option<u64>| {
            if announced.replace(size) != size {
                if in_plan {
                    super::super::download::runtime_size(control, size);
                } else {
                    control.totals(
                        previous.files + 1,
                        size.map_or(0, |size| previous.bytes + size),
                    );
                }
            }

            control.received(worker, bytes);
        };

        let package = transfer::run(async {
            tokio::fs::create_dir_all(path.parent().context("下载目录无效")?).await?;
            let endpoint = transfer::Endpoint {
                url: &self.url,
                policy: transfer::Policy::Source(&files::Repository::Java),
                sample: transfer::Sample {
                    file: trace,
                    ..Default::default()
                },
            };

            loop {
                control.ready().await?;
                let attempt = async {
                    let _lock = transfer::lock(path, control, None).await?;
                    let mut admission = transfer::FileAdmission::acquire(
                        control,
                        Stage::JavaFiles.into(),
                        self.size,
                        None,
                    )
                    .await?;
                    let verified =
                        transfer::retry(control, [3].into_iter(), Some(&mut admission), |_| {
                            object.fetch_verified(&endpoint, None, path, control, &progress, &|| {})
                        })
                        .await?;
                    let size = verified.bytes;

                    verified.sync(path, control, trace).await?;

                    Ok::<_, anyhow::Error>(size)
                }
                .await;

                match attempt {
                    Err(e) if e.is::<transfer::Paused>() => continue,
                    result => return result,
                }
            }
        });

        // Completion of the runtime stage also includes extraction and validation.
        control.end(worker, package.as_ref().ok().copied());
        transfer::trace::end(trace, package.as_ref().ok().copied());
        package.context("下载并校验 JRE")?;

        Ok(File::open(path)?)
    }
}

#[cfg(all(test, unix))]
#[path = "../../../../test/core/minecraft/java/managed.rs"]
mod tests;
