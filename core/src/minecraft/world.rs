pub mod backup;
use std::{
    collections::HashSet,
    ffi::{OsStr, OsString},
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result, bail, ensure};
use flate2::read::GzDecoder;
use tempfile::TempDir;
use zip::ZipArchive;

use super::{Control, Stage, files};

const LEVEL_FILE: &str = "level.dat";
const COPY_BUFFER_SIZE: usize = 64 * 1024;

#[derive(Clone, serde::Deserialize, serde::Serialize)]
pub struct WorldRequest {
    pub instance: PathBuf,
    pub source: WorldSource,
}

#[derive(Clone, serde::Deserialize, serde::Serialize)]
pub struct WorldSource {
    path: PathBuf,
    #[cfg(target_os = "android")]
    #[serde(skip)]
    _import: Option<std::sync::Arc<WorldImportCache>>,
}

impl From<PathBuf> for WorldSource {
    fn from(path: PathBuf) -> Self {
        Self {
            path,
            #[cfg(target_os = "android")]
            _import: None,
        }
    }
}

impl WorldSource {
    pub fn path(&self) -> &Path {
        &self.path
    }

    #[cfg(target_os = "android")]
    pub fn from_document_picker(path: PathBuf) -> Result<Self> {
        let cache = super::private_data_dir()?
            .parent()
            .context("Android 应用数据目录无效")?
            .join("cache")
            .canonicalize()?;
        let directory = path
            .parent()
            .context("存档导入缓存路径无效")?
            .canonicalize()?;
        let owned = directory
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_prefix("gpui-import-"))
            .is_some_and(|id| uuid::Uuid::parse_str(id).is_ok());

        ensure!(
            owned && directory.parent() == Some(&cache),
            "存档导入缓存路径无效"
        );

        Ok(Self {
            path,
            _import: Some(std::sync::Arc::new(WorldImportCache {
                directory,
                keep: std::sync::atomic::AtomicBool::new(false),
            })),
        })
    }

    pub fn retain_for_download(&self) {
        #[cfg(target_os = "android")]
        if let Some(cache) = &self._import {
            cache.keep.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }

    pub fn release_after_download(&self) {
        #[cfg(target_os = "android")]
        if let Some(cache) = &self._import {
            cache
                .keep
                .store(false, std::sync::atomic::Ordering::Relaxed);
        } else if let Ok(cache) = Self::from_document_picker(self.path.clone()) {
            drop(cache);
        }
    }
}

#[cfg(target_os = "android")]
struct WorldImportCache {
    directory: PathBuf,
    keep: std::sync::atomic::AtomicBool,
}

#[cfg(target_os = "android")]
impl Drop for WorldImportCache {
    fn drop(&mut self) {
        if !self.keep.load(std::sync::atomic::Ordering::Relaxed) {
            let _ = fs::remove_dir_all(&self.directory);
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorldRecord {
    pub folder: String,
    pub name: String,
}

pub struct StagedWorld {
    pub directory: TempDir,
    pub name: String,
}

impl StagedWorld {
    pub fn world(&self) -> PathBuf {
        self.directory.path().join("world")
    }
}

enum Source {
    Folder(PathBuf),
    Zip(Box<ZipArchive<File>>),
}

struct Entry {
    path: PathBuf,
    size: u64,
    zip_index: usize,
}

pub fn has_level_file(path: &Path) -> bool {
    fs::symlink_metadata(path.join(LEVEL_FILE)).is_ok_and(|metadata| metadata.is_file())
}

fn excluded(path: &Path) -> bool {
    path == Path::new("session.lock") || path.file_name().is_some_and(|name| name == ".DS_Store")
}

fn folder_entries(source: &Path, control: &Control) -> Result<Vec<Entry>> {
    ensure!(
        has_level_file(source),
        "请选择包含 level.dat 的 Java 版存档文件夹"
    );
    let mut entries = Vec::new();
    let mut directories = vec![PathBuf::new()];

    while let Some(directory) = directories.pop() {
        control.checkpoint()?;

        for entry in fs::read_dir(source.join(&directory))? {
            control.checkpoint()?;
            let entry = entry?;
            let name = entry.file_name();
            let path = directory.join(&name);

            if excluded(&path) {
                continue;
            }

            ensure!(
                name.to_str().is_some_and(files::valid_path_component),
                "存档文件名不受支持 - {}",
                path.display()
            );
            let metadata = entry.metadata()?;
            if metadata.is_dir() {
                directories.push(path);
            } else {
                ensure!(
                    metadata.is_file(),
                    "存档包含非普通文件 - {}",
                    path.display()
                );
                entries.push(Entry {
                    path,
                    size: metadata.len(),
                    zip_index: 0,
                });
            }
        }
    }

    Ok(entries)
}

fn zip_entries(archive: &mut ZipArchive<File>, control: &Control) -> Result<(PathBuf, Vec<Entry>)> {
    let mut entries = Vec::new();
    let mut roots = Vec::new();

    for index in 0..archive.len() {
        control.checkpoint()?;
        let entry = archive.by_index_raw(index)?;
        let name = entry.name()?;

        if name.starts_with("__MACOSX/") {
            continue;
        }

        let path = files::archive_path(name.trim_end_matches('/'))?;
        if entry.is_dir() {
            continue;
        }

        ensure!(
            entry.is_file() && !entry.is_symlink(),
            "ZIP 包含非普通文件 - {}",
            path.display()
        );

        if path.file_name().is_some_and(|name| name == LEVEL_FILE) {
            roots.push(path.parent().expect("path has a filename").to_path_buf());
        }

        entries.push(Entry {
            path,
            size: entry.size(),
            zip_index: index,
        });
    }

    let root = match roots.as_slice() {
        [root] => root,
        [] => bail!("ZIP 中没有包含 level.dat 的 Java 版存档"),
        _ => bail!("ZIP 中包含多个世界，请分别导入每个存档"),
    };
    let mut seen = HashSet::new();
    let mut world_entries = Vec::new();

    for mut entry in entries {
        let Ok(path) = entry.path.strip_prefix(root) else {
            continue;
        };

        if excluded(path) {
            continue;
        }

        ensure!(
            seen.insert(path.to_string_lossy().to_lowercase()),
            "ZIP 包含重复的存档文件 - {}",
            path.display()
        );
        entry.path = path.to_path_buf();
        world_entries.push(entry);
    }

    Ok((root.clone(), world_entries))
}

fn copy_entry(
    mut source: impl Read,
    mut target: File,
    expected: u64,
    control: &Control,
    buffer: &mut [u8],
) -> Result<()> {
    let mut bytes = 0;
    loop {
        control.checkpoint()?;
        let size = source.read(buffer)?;
        if size == 0 {
            break;
        }

        bytes += size as u64;
        ensure!(bytes <= expected, "存档文件在导入时发生了变化");
        target.write_all(&buffer[..size])?;
        control.received(0, bytes);
    }

    ensure!(bytes == expected, "存档文件长度不符");
    control.end(0, Some(bytes));

    Ok(())
}

pub(super) fn is_java_level(level: &Path) -> Result<()> {
    let mut gzip = GzDecoder::new(File::open(level)?);
    let mut prefix = [0; 3];
    ensure!(
        gzip.read_exact(&mut prefix).is_ok() && prefix[0] == 10,
        "无法识别 level.dat，请选择 Minecraft Java 版存档"
    );
    Ok(())
}

pub(super) fn stage_world(request: WorldRequest, control: &Control) -> Result<StagedWorld> {
    control.checkpoint()?;
    let selected = request
        .source
        .path()
        .canonicalize()
        .context("打开所选世界存档")?;

    let (source, name, entries) = if selected.is_dir() {
        ensure!(
            !request.instance.canonicalize()?.starts_with(&selected),
            "请选择目标实例目录以外的存档文件夹"
        );
        let entries = folder_entries(&selected, control)?;
        let name = selected.file_name().map(OsStr::to_os_string);
        (Source::Folder(selected), name, entries)
    } else {
        ensure!(selected.is_file(), "请选择 ZIP 文件或世界存档文件夹");
        let mut archive = ZipArchive::new(File::open(&selected)?).context("打开世界存档 ZIP")?;
        let (root, entries) = zip_entries(&mut archive, control)?;
        let name = root
            .file_name()
            .or_else(|| selected.file_stem())
            .map(OsStr::to_os_string);

        (Source::Zip(Box::new(archive)), name, entries)
    };

    stage_entries(source, name, entries, request.instance, control)
}

fn stage_entries(
    mut source: Source,
    name: Option<OsString>,
    entries: Vec<Entry>,
    instance: PathBuf,
    control: &Control,
) -> Result<StagedWorld> {
    let name = name
        .and_then(|name| name.into_string().ok())
        .filter(|name| files::valid_path_component(name))
        .unwrap_or_else(|| "导入世界".into());
    let directory = tempfile::Builder::new()
        .prefix(".world-import-")
        .tempdir_in(instance)
        .context("创建世界存档临时目录")?;
    let staged = StagedWorld { directory, name };
    let downloaded = control.snapshot();
    let total = entries
        .iter()
        .try_fold(downloaded.bytes, |total, entry| {
            total.checked_add(entry.size)
        })
        .context("存档文件总大小无效")?;

    control.totals(entries.len() + downloaded.files, total);
    control.stage(Stage::WorldFiles, None);
    let mut buffer = vec![0; COPY_BUFFER_SIZE];
    let root = staged.world();

    for entry in entries {
        control.checkpoint()?;
        let label = entry.path.to_string_lossy();
        let target = root.join(&entry.path);
        fs::create_dir_all(target.parent().expect("world file has a parent"))?;
        let target = File::options().write(true).create_new(true).open(&target)?;
        control.begin(0, &label);
        match &mut source {
            Source::Zip(archive) => copy_entry(
                archive.by_index(entry.zip_index)?,
                target,
                entry.size,
                control,
                &mut buffer,
            ),
            Source::Folder(dir) => {
                let path = dir.join(&entry.path);
                ensure!(
                    fs::symlink_metadata(&path)?.is_file(),
                    "存档文件已更改 - {label}"
                );
                copy_entry(File::open(path)?, target, entry.size, control, &mut buffer)
            }
        }
        .with_context(|| format!("复制存档文件 {label}"))?;
    }

    is_java_level(&root.join(LEVEL_FILE))?;
    control.checkpoint()?;
    control.stage(Stage::Save, None);

    Ok(staged)
}

#[cfg(test)]
#[path = "../../../test/core/minecraft/world.rs"]
mod tests;
