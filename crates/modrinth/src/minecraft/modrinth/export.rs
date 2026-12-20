use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs::{self, File, Metadata},
    io::{self, Read as _, Write as _},
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
    thread,
    time::SystemTime,
};

use anyhow::{Context as _, Result, ensure};
use sha1::{Digest as _, Sha1};
use sha2::Sha512;
use tempfile::NamedTempFile;
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

use super::{FileHashes, INDEX_LIMIT, INDEX_NAME, Index, IndexFile};
use crate::minecraft::{
    Control, Loader, files, game_directory,
    manifest::safe_name,
    modrinth::{VersionFile, post},
    pack::OVERRIDES_LIMIT,
};
use bamboo_modpack::{LOCAL_CONTENT, SAVES};

#[derive(Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExportSource {
    pub name: String,
    pub game: String,
    pub loader: Loader,
    pub build: Option<String>,
    pub directory: PathBuf,
    pub content: PathBuf,
}

#[derive(Clone, Copy, Default)]
pub struct ExportOptions {
    pub saves: bool,
    pub local: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ExportFileKind {
    Reference,
    Local,
    Save,
}

pub struct ExportFile {
    pub path: String,
    pub size: u64,
    modified: SystemTime,
    group: ExportFileKind,
    reference: Option<Reference>,
}

struct Reference {
    url: String,
    hashes: FileHashes,
}

pub struct ExportPlan {
    source: ExportSource,
    dependencies: BTreeMap<String, String>,
    files: Vec<ExportFile>,
    pub lookup_failed: bool,
    pub skipped_links: usize,
}

impl ExportFile {
    pub fn kind(&self) -> ExportFileKind {
        if self.reference.is_some() {
            ExportFileKind::Reference
        } else {
            self.group
        }
    }

    pub fn included(&self, options: ExportOptions) -> bool {
        match self.kind() {
            ExportFileKind::Reference => true,
            ExportFileKind::Local => options.local,
            ExportFileKind::Save => options.saves,
        }
    }

    fn unchanged(&self, metadata: &Metadata) -> Result<()> {
        ensure!(
            metadata.is_file()
                && metadata.len() == self.size
                && metadata.modified()? == self.modified,
            "{} - {}",
            tr!("文件已变更，请重新核对导出清单"),
            self.path
        );
        Ok(())
    }
}

impl ExportSource {
    fn with_game<T>(&self, action: impl FnOnce(&Path) -> Result<T>) -> Result<T> {
        let _instance_lock = game_directory::lock(&self.directory)?;
        let _shared_lock = (self.content != self.directory)
            .then(|| game_directory::lock(&self.content))
            .transpose()?;
        let _active_game = game_directory::lock_if_present(&self.content)?;

        #[cfg(not(target_os = "android"))]
        game_directory::check_game_processes(&self.content)?;
        let root = self.content.join("game");
        ensure!(
            fs::symlink_metadata(&self.content)?.is_dir() && fs::symlink_metadata(&root)?.is_dir(),
            tr!("找不到实例游戏目录")
        );

        action(&root)
    }

    fn dependencies(&self) -> Result<BTreeMap<String, String>> {
        let mut dependencies =
            BTreeMap::from([("minecraft".to_owned(), safe_name(&self.game)?.to_owned())]);
        let loader = match self.loader {
            Loader::Vanilla => return Ok(dependencies),
            Loader::Fabric => "fabric-loader",
            Loader::Forge => "forge",
            Loader::NeoForge => "neoforge",
            Loader::Quilt => "quilt-loader",
            Loader::OptiFine | Loader::LiteLoader => {
                anyhow::bail!(tr!("此加载器无法写入 Modrinth 整合包依赖"))
            }
        };
        let build = self.build.as_deref().context(tr!("实例缺少加载器版本"))?;

        dependencies.insert(loader.to_owned(), safe_name(build)?.to_owned());

        Ok(dependencies)
    }
}

impl ExportPlan {
    pub fn scan(source: ExportSource) -> Result<Self> {
        let control = Control::default();

        Self::scan_with(source, |hashes| {
            post(
                &control,
                "version_files",
                &serde_json::json!({
                    "hashes": hashes, "algorithm": "sha1",
                }),
            )
        })
    }

    fn scan_with(
        source: ExportSource,
        mut lookup: impl FnMut(&[&str]) -> Result<HashMap<String, VersionFiles>>,
    ) -> Result<Self> {
        let dependencies = source.dependencies()?;
        let (mut entries, mut candidates, skipped_links) = source.with_game(|root| {
            let mut entries = Vec::new();
            let mut skipped_links = 0;

            for (roots, group) in [
                (LOCAL_CONTENT, ExportFileKind::Local),
                (SAVES, ExportFileKind::Save),
            ] {
                for path in roots {
                    let metadata = match fs::symlink_metadata(root.join(path)) {
                        Ok(metadata) => metadata,
                        Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                        Err(error) => return Err(error.into()),
                    };
                    scan_entry(
                        root,
                        path,
                        group,
                        &metadata,
                        &mut entries,
                        &mut skipped_links,
                    )?;
                }
            }

            entries.sort_unstable_by(|a, b| a.path.cmp(&b.path));
            let mut paths = HashSet::new();
            let mut to_hash = Vec::new();

            for (index, entry) in entries.iter().enumerate() {
                ensure!(
                    paths.insert(entry.path.to_lowercase()),
                    "{} - {}",
                    tr!("文件路径存在大小写冲突"),
                    entry.path
                );

                if downloadable(entry) {
                    to_hash.push(index);
                }
            }

            let workers = thread::available_parallelism()
                .map(|count| count.get())
                .unwrap_or(1)
                .clamp(1, 8)
                .min(to_hash.len().max(1));

            let candidates = if workers <= 1 || to_hash.len() <= 1 {
                let mut candidates = Vec::with_capacity(to_hash.len());
                for index in to_hash {
                    let entry = &entries[index];
                    let mut file = source_file(root, entry)?;
                    let hashes = hash_file(&mut file, entry.size)?;

                    entry.unchanged(&file.metadata()?)?;
                    candidates.push((index, hashes));
                }

                candidates
            } else {
                let next = AtomicUsize::new(0);
                let entries_ref = &entries;
                let to_hash_ref = &to_hash;
                let chunks: Vec<Result<Vec<(usize, FileHashes)>>> = thread::scope(|scope| {
                    let mut handles = Vec::with_capacity(workers);
                    for _ in 0..workers {
                        handles.push(scope.spawn(|| -> Result<Vec<(usize, FileHashes)>> {
                            let mut local = Vec::new();
                            loop {
                                let slot = next.fetch_add(1, Ordering::Relaxed);
                                let Some(&index) = to_hash_ref.get(slot) else {
                                    break;
                                };

                                let entry = &entries_ref[index];
                                let mut file = source_file(root, entry)?;
                                let hashes = hash_file(&mut file, entry.size)?;

                                entry.unchanged(&file.metadata()?)?;
                                local.push((index, hashes));
                            }

                            Ok(local)
                        }));
                    }

                    handles
                        .into_iter()
                        .map(|handle| {
                            handle
                                .join()
                                .unwrap_or_else(|_| Err(anyhow::anyhow!("导出哈希线程异常退出")))
                        })
                        .collect()
                });
                let mut candidates = Vec::with_capacity(to_hash.len());

                for chunk in chunks {
                    candidates.extend(chunk?);
                }

                candidates.sort_unstable_by_key(|(index, _)| *index);
                candidates
            };

            Ok((entries, candidates, skipped_links))
        })?;

        candidates.sort_unstable_by(|(_, a), (_, b)| a.sha1.cmp(&b.sha1));
        let mut queried: Vec<_> = candidates
            .iter()
            .map(|(_, hashes)| hashes.sha1.as_str())
            .collect();
        queried.dedup();
        let mut lookup_failed = false;
        let mut versions = HashMap::new();

        for batch in queried.chunks(64) {
            match lookup(batch) {
                Ok(found) => versions.extend(found),
                Err(_) => {
                    lookup_failed = true;
                    break;
                }
            }
        }

        for (index, hashes) in candidates {
            let entry = &mut entries[index];
            let Some(file) = versions.get(&hashes.sha1).and_then(|version| {
                version.files.iter().find(|file| {
                    file.size == entry.size
                        && file.hashes.sha1.eq_ignore_ascii_case(&hashes.sha1)
                        && file
                            .hashes
                            .sha512
                            .as_deref()
                            .is_some_and(|sha512| sha512.eq_ignore_ascii_case(&hashes.sha512))
                        && files::modrinth_cdn(&file.url)
                })
            }) else {
                continue;
            };

            entry.reference = Some(Reference {
                url: file.url.clone(),
                hashes,
            });
        }

        Ok(Self {
            source,
            dependencies,
            files: entries,
            lookup_failed,
            skipped_links,
        })
    }

    pub fn files(&self) -> &[ExportFile] {
        &self.files
    }

    fn filename(&self) -> String {
        let base: String = self
            .source
            .name
            .chars()
            .map(|character| {
                if character.is_control() || "<>:\"/\\|?*".contains(character) {
                    '_'
                } else {
                    character
                }
            })
            .scan(0, |bytes, character| {
                *bytes += character.len_utf8();
                (*bytes <= 160).then_some(character)
            })
            .collect();
        let base = base.trim_matches(|c: char| c == '.' || c.is_whitespace());
        let filename = format!("{base}.mrpack");

        if !base.is_empty() && files::valid_path_component(&filename) {
            filename
        } else {
            "Minecraft.mrpack".to_owned()
        }
    }

    pub fn write(&self, directory: &Path, options: ExportOptions) -> Result<PathBuf> {
        let mut temporary = NamedTempFile::new_in(directory)?;
        self.source
            .with_game(|root| self.write_zip(root, temporary.as_file_mut(), options))?;
        temporary.as_file().sync_all()?;
        let name = self.filename();
        let stem = name
            .strip_suffix(".mrpack")
            .expect("filename has extension");

        for sequence in 1.. {
            let filename = if sequence == 1 {
                name.clone()
            } else {
                format!("{stem} ({sequence}).mrpack")
            };

            let path = directory.join(filename);

            match temporary.persist_noclobber(&path) {
                Ok(_) => return Ok(path),
                Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => {
                    temporary = error.file
                }
                Err(error) => return Err(error.error.into()),
            }
        }

        unreachable!()
    }

    fn write_zip(&self, root: &Path, output: &mut File, options: ExportOptions) -> Result<()> {
        let mut index = Index {
            name: self.source.name.clone(),
            version_id: export_version_id()?,
            format_version: 1,
            game: "minecraft".to_owned(),
            dependencies: self.dependencies.clone(),
            files: Vec::new(),
        };
        let mut zip = ZipWriter::new(output);
        let mut bundled_bytes = 0;

        for entry in self.files.iter().filter(|entry| entry.included(options)) {
            let mut file = source_file(root, entry)?;
            if let Some(reference) = &entry.reference {
                index.files.push(IndexFile {
                    path: entry.path.clone(),
                    hashes: reference.hashes.clone(),
                    env: None,
                    downloads: vec![reference.url.clone()],
                    file_size: entry.size,
                });
                continue;
            }

            ensure!(
                entry.size <= files::ARTIFACT_LIMIT,
                "{} - {}",
                tr!("整合包内嵌文件超出大小限制"),
                entry.path
            );
            bundled_bytes += entry.size;
            ensure!(bundled_bytes <= OVERRIDES_LIMIT, tr!("整合包配置总量过大"));

            let compression = if downloadable(entry) {
                CompressionMethod::Stored
            } else {
                CompressionMethod::Deflated
            };

            zip.start_file(
                format!("overrides/{}", entry.path),
                SimpleFileOptions::default().compression_method(compression),
            )?;
            let written = io::copy(&mut (&mut file).take(entry.size + 1), &mut zip)?;
            ensure!(
                written == entry.size,
                "{} - {}",
                tr!("文件已变更，请重新核对导出清单"),
                entry.path
            );
            entry.unchanged(&file.metadata()?)?;
        }

        let manifest = serde_json::to_vec(&index)?;
        ensure!(manifest.len() as u64 <= INDEX_LIMIT, tr!("整合包清单过大"));
        zip.start_file(INDEX_NAME, SimpleFileOptions::default())?;
        zip.write_all(&manifest)?;
        zip.finish()?;

        Ok(())
    }
}

fn export_version_id() -> Result<String> {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH)?;
    let sequence = NEXT.fetch_add(1, Ordering::Relaxed);

    Ok(format!(
        "{}-{}-{sequence}",
        now.as_nanos(),
        std::process::id()
    ))
}

#[derive(serde::Deserialize)]
struct VersionFiles {
    files: Vec<VersionFile>,
}

fn scan_entry(
    root: &Path,
    path: &str,
    group: ExportFileKind,
    metadata: &Metadata,
    entries: &mut Vec<ExportFile>,
    skipped_links: &mut usize,
) -> Result<()> {
    files::archive_path(path)?;

    if metadata.is_dir() {
        for child in fs::read_dir(root.join(path))? {
            let child = child?;
            let name = child
                .file_name()
                .into_string()
                .ok()
                .context(tr!("文件名含有无效字符"))?;

            if group == ExportFileKind::Save && name == "session.lock" {
                continue;
            }

            let child_path = format!("{path}/{name}");
            scan_entry(
                root,
                &child_path,
                group,
                &fs::symlink_metadata(child.path())?,
                entries,
                skipped_links,
            )
            .with_context(|| child_path)?;
        }
    } else if metadata.is_file() {
        entries.push(ExportFile {
            path: path.to_owned(),
            size: metadata.len(),
            modified: metadata.modified()?,
            group,
            reference: None,
        });
    } else {
        *skipped_links += 1;
    }

    Ok(())
}

fn downloadable(entry: &ExportFile) -> bool {
    if entry.group == ExportFileKind::Save || !(1..=files::ARTIFACT_LIMIT).contains(&entry.size) {
        return false;
    }

    let Some((folder, name)) = entry.path.split_once('/') else {
        return false;
    };

    if name.contains('/') {
        return false;
    }

    let name = name
        .strip_suffix(".disabled")
        .unwrap_or(name)
        .to_ascii_lowercase();

    match folder {
        "mods" => name.ends_with(".jar"),
        "resourcepacks" | "texturepacks" | "shaderpacks" | "datapacks" => name.ends_with(".zip"),
        _ => false,
    }
}

fn source_file(root: &Path, entry: &ExportFile) -> Result<File> {
    let mut path = root.to_owned();
    let mut parts = entry.path.split('/').peekable();

    while let Some(part) = parts.next() {
        path.push(part);
        let metadata = fs::symlink_metadata(&path).with_context(|| entry.path.clone())?;
        if parts.peek().is_none() {
            entry.unchanged(&metadata)?;
            let file = File::open(&path)?;
            entry.unchanged(&file.metadata()?)?;
            return Ok(file);
        }

        ensure!(
            metadata.is_dir(),
            "{} - {}",
            tr!("导出路径已变更"),
            entry.path
        );
    }

    unreachable!("validated nonempty path")
}

fn hash_file(file: &mut File, size: u64) -> Result<FileHashes> {
    let mut sha1 = Sha1::new();
    let mut sha512 = Sha512::new();
    let mut remaining = file.take(size + 1);
    let mut buffer = vec![0; 64 * 1024];
    let mut bytes = 0;

    loop {
        let read = remaining.read(&mut buffer)?;
        if read == 0 {
            break;
        }

        bytes += read as u64;
        sha1.update(&buffer[..read]);
        sha512.update(&buffer[..read]);
    }

    ensure!(bytes == size, tr!("文件已变更，请重新核对导出清单"));

    Ok(FileHashes {
        sha1: hex::encode(sha1.finalize()),
        sha512: hex::encode(sha512.finalize()),
    })
}

#[cfg(test)]
#[path = "../../../../../test/core/minecraft/modrinth/export.rs"]
mod tests;
