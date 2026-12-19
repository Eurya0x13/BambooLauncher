use std::{
    ffi::{CString, OsStr},
    fs::{self, File, OpenOptions},
    io::{self, Read as _},
    path::{Path, PathBuf},
    process::Command,
};

use crate::minecraft::{Control, Stage, private_data_dir, settings::JavaChoice};
use anyhow::{Context as _, Result, bail, ensure};

pub const ANDROID_JAVA_VERSIONS: [u8; 4] = [8, 17, 21, 25];

#[cfg(not(target_arch = "aarch64"))]
compile_error!("Android game runtimes require ARM64");

pub(in crate::minecraft) fn java8_library_dir(home: &Path) -> PathBuf {
    home.join("lib/aarch64")
}

#[derive(serde::Serialize)]
pub struct BundledRuntime {
    pub major: u8,
    pub version: Option<String>,
}

struct Archive {
    name: String,
    root: PathBuf,
    home: PathBuf,
}

impl Archive {
    fn new(major: u8, catalog: &str, store: &Path) -> Result<Self> {
        let name = format!("jre{major}-android-arm64.tar.xz");
        let revision = catalog
            .lines()
            .filter_map(|line| line.split_once("  "))
            .find_map(|(hash, asset)| (asset == name).then_some(hash))
            .filter(|hash| hash.len() == 64 && hash.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .with_context(|| tr_format!("APK 缺少 Java {major} 运行时归档。", major = major))?;
        let root = store.join(format!("java-{major}"));
        let home = root.join(revision);

        Ok(Self { name, root, home })
    }

    fn lock(&self) -> Result<File> {
        fs::create_dir_all(&self.root)?;
        let file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.root.join(".lock"))?;
        file.try_lock()
            .context(tr!("Java 运行时正在使用或安装，请稍后重试"))?;
        Ok(file)
    }
}

fn runtime_catalog() -> Result<String> {
    let mut catalog = String::new();
    crate::android::app()?
        .asset_manager()
        .open(c"runtimes/runtimes.sha256")
        .context(tr!("APK 缺少 Android Java 运行时目录。"))?
        .read_to_string(&mut catalog)?;
    Ok(catalog)
}

pub fn android_runtimes() -> Result<Vec<BundledRuntime>> {
    let catalog = runtime_catalog()?;
    let store = private_data_dir()?.join("runtimes");

    ANDROID_JAVA_VERSIONS
        .into_iter()
        .map(|major| {
            let archive = Archive::new(major, &catalog, &store)?;

            Ok(BundledRuntime {
                major,
                version: complete_runtime(&archive.home, major),
            })
        })
        .collect()
}

pub(in crate::minecraft) fn android_runtime_health(major: u8) -> Result<String> {
    let archive = Archive::new(
        major,
        &runtime_catalog()?,
        &private_data_dir()?.join("runtimes"),
    )?;

    super::runtime_health(major, complete_runtime(&archive.home, major), || {
        let path = CString::new(format!("runtimes/{}", archive.name))?;

        Ok(crate::android::app()?
            .asset_manager()
            .open(&path)
            .map(|asset| asset.length()))
    })
}

pub fn clear_android_runtime(major: u8) -> Result<()> {
    let archive = Archive::new(
        major,
        &runtime_catalog()?,
        &private_data_dir()?.join("runtimes"),
    )?;
    let _lock = archive.lock()?;

    if archive.home.try_exists()? {
        fs::remove_dir_all(archive.home)?;
    }

    Ok(())
}

pub fn android_auto_java(required: u8) -> Option<u8> {
    ANDROID_JAVA_VERSIONS
        .into_iter()
        .find(|major| *major >= required)
}

pub(in crate::minecraft) fn processor_java(
    preferred: Option<u8>,
    minimum: u8,
    control: &Control,
) -> Result<PathBuf> {
    let choice = preferred
        .filter(|major| *major >= minimum && ANDROID_JAVA_VERSIONS.contains(major))
        .map_or(JavaChoice::Auto, JavaChoice::Major);
    prepare_bundled_runtime(&choice, minimum, control, false)
}

pub(in crate::minecraft) fn processor_java_command(
    runtime: &Path,
    stage: &Path,
    classpath: &OsStr,
    main: &str,
) -> Result<Command> {
    let executable = crate::android::processor_executable()?;
    let libraries = executable
        .parent()
        .context("Android APK native library directory")?;
    let mut command = super::java_command(&executable);

    command
        .env("LD_LIBRARY_PATH", libraries)
        .arg(runtime)
        .arg(libraries)
        .arg(stage)
        .arg(classpath)
        .arg(main.replace('.', "/"));

    Ok(command)
}

pub(in crate::minecraft) fn bundled_runtime(
    choice: &JavaChoice,
    required: u8,
    control: &Control,
) -> Result<PathBuf> {
    prepare_bundled_runtime(choice, required, control, true)
}

fn prepare_bundled_runtime(
    choice: &JavaChoice,
    required: u8,
    control: &Control,
    report_java_download: bool,
) -> Result<PathBuf> {
    if report_java_download {
        control.stage(Stage::JavaCheck, None);
    }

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
        JavaChoice::Runtime(_) => bail!(tr!(
            "Android 游戏使用应用内置的 Java。请选择自动或一个内置版本。"
        )),
    };

    let app = crate::android::app()?;
    let assets = app.asset_manager();
    let archive = Archive::new(
        major,
        &runtime_catalog()?,
        &private_data_dir()?.join("runtimes"),
    )?;
    let _lock = archive.lock()?;

    control.checkpoint()?;

    if complete_runtime(&archive.home, major).is_some() {
        return Ok(archive.home);
    }

    let asset = assets
        .open(&CString::new(format!("runtimes/{}", archive.name))?)
        .with_context(|| tr_format!("APK 缺少 Java {major} 运行时归档。", major = major))?;
    let staging = tempfile::Builder::new()
        .prefix(".extract-")
        .tempdir_in(&archive.root)?;

    let unpack = || -> Result<()> {
        let size = asset.length() as u64;
        if report_java_download {
            control.stage(Stage::JavaFiles, Some(archive.name.clone()));
            control.totals(0, size);
            control.begin(0, &archive.name);
        } else {
            control.stage(Stage::Processors, Some(archive.name.clone()));
        }

        let source = ExtractReader {
            source: asset,
            control,
            bytes: 0,
            report_bytes: report_java_download,
        };
        let mut contents = tar::Archive::new(xz2::read::XzDecoder::new(source));

        for entry in contents.entries()? {
            control.checkpoint()?;
            ensure!(
                entry?.unpack_in(staging.path())?,
                "Invalid path in runtime archive"
            );
        }

        io::copy(&mut contents.into_inner(), &mut io::sink())?;

        if report_java_download {
            control.end(0, Some(size));
            control.stage(Stage::JavaSetup, Some(archive.name.clone()));
        }

        ensure!(
            complete_runtime(staging.path(), major).is_some(),
            "Incomplete Android Java {major} image"
        );
        control.checkpoint()?;

        if archive.home.try_exists()? {
            fs::remove_dir_all(&archive.home)?;
        }

        fs::rename(staging.path(), &archive.home)?;

        Ok(())
    };

    unpack()
        .with_context(|| tr_format!("无法解包 Android Java {major} 运行时。", major = major))?;

    Ok(archive.home)
}

struct ExtractReader<'a, R> {
    source: R,
    control: &'a Control,
    bytes: u64,
    report_bytes: bool,
}

impl<R: io::Read> io::Read for ExtractReader<'_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.control.checkpoint().map_err(io::Error::other)?;
        let read = self.source.read(buffer)?;
        if self.report_bytes {
            self.bytes += read as u64;
            self.control.received(0, self.bytes);
        }

        Ok(read)
    }
}

fn complete_runtime(home: &Path, major: u8) -> Option<String> {
    let release = fs::read_to_string(home.join("release")).ok()?;
    let version = release
        .lines()
        .find_map(|line| line.strip_prefix("JAVA_VERSION="))?
        .trim_matches('"');

    let (lib, classes) = if major == 8 {
        (java8_library_dir(home), "lib/rt.jar")
    } else {
        (home.join("lib"), "lib/modules")
    };

    (super::major_version(version) == Some(major)
        && home.join(classes).is_file()
        && lib.join("server/libjvm.so").is_file()
        && lib.join("libjava.so").is_file())
    .then(|| version.to_owned())
}
