use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fs::{self, File},
    io::{self, Read},
    path::{Component, Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context as _, Result, ensure};
use sha1::{Digest as _, Sha1};
use tempfile::TempDir;
use url::Url;
use zip::ZipArchive;

use super::{
    INDEX_NAME, Index, PackTarget, StageFiles, StagedPack, fetch_pack_archive, stage_archive,
    staging_dir,
};
use crate::minecraft::{
    Control, LoaderSelection, Stage, files, game_directory,
    modrinth::{self, API, PackRecord, ProjectType, Version, api, checked_id, valid_filename},
    pack::Overrides,
    settings::GameLocation,
};

#[derive(serde::Serialize, serde::Deserialize)]
struct PackFile {
    hash: String,
    project: Option<String>,
}

type Manifest = BTreeMap<PathBuf, PackFile>;

#[derive(serde::Serialize)]
pub struct PackUpdateCatalog {
    pub current: Version,
    pub releases: Vec<Arc<Version>>,
}

pub fn is_modrinth_pack(pack: &PackRecord) -> bool {
    checked_id(&pack.project_id).is_ok() && checked_id(&pack.version_id).is_ok()
}

pub fn pack_update_catalog(pack: &PackRecord) -> Result<PackUpdateCatalog> {
    ensure!(
        is_modrinth_pack(pack),
        tr!("此实例没有 Modrinth 发行版本记录")
    );
    let url = Url::parse(&format!("{API}/version/{}", pack.version_id))?;
    let current: Version = api(&url).context(tr!("无法读取当前整合包版本"))?;
    ensure!(
        current.id == pack.version_id && current.project_id == pack.project_id,
        tr!("整合包版本与实例记录不匹配")
    );
    let releases = modrinth::versions(ProjectType::Pack, &pack.project_id, None, None)?
        .into_iter()
        .filter(|release| {
            release.id != current.id && release.date_published > current.date_published
        })
        .collect();

    Ok(PackUpdateCatalog { current, releases })
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PackFileChange {
    pub path: PathBuf,
    pub before: Option<String>,
    pub after: Option<String>,
    pub incoming: Option<PathBuf>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum PackConflictKind {
    LocalEdit,
    LocalDeletion,
    LocalAddition,
    BlockedPath,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PackConflict {
    pub path: PathBuf,
    pub incoming: Option<PathBuf>,
    pub kind: PackConflictKind,
    changes: Vec<PackFileChange>,
}

impl PackConflict {
    pub fn can_use_pack(&self) -> bool {
        self.kind != PackConflictKind::BlockedPath
    }
}

#[derive(Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PackFileReview {
    pub automatic: Vec<PackFileChange>,
    pub conflicts: Vec<PackConflict>,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct PackUpdatePlan {
    pub current: PackRecord,
    pub target: Arc<Version>,
    pub game: String,
    pub loader: Option<LoaderSelection>,
    pub review: PackFileReview,
    #[serde(skip)]
    archive: Option<TempDir>,
    old: Manifest,
    new: Manifest,
}

impl PackUpdatePlan {
    pub fn preview(
        current: PackRecord,
        old_release: &Version,
        target: Arc<Version>,
        directory: &Path,
        root: &Path,
    ) -> Result<Self> {
        ensure!(
            old_release.id == current.version_id
                && old_release.project_id == current.project_id
                && target.project_id == current.project_id
                && target.id != current.version_id,
            tr!("整合包版本与实例记录不匹配")
        );
        let control = Control::default();
        let (_old_archive, mut old_archive) = fetch_pack_archive(old_release, root, &control)
            .context(tr!("无法读取当前整合包清单"))?;
        let (_, _, old) = archive_manifest(&mut old_archive)?;
        let (archive, mut target_archive) = fetch_pack_archive(&target, root, &control)?;
        let (game, loader, new) = archive_manifest(&mut target_archive)?;

        let _lock = game_directory::lock(directory)?;
        let _running = game_directory::lock_if_present(directory)?;

        #[cfg(not(target_os = "android"))]
        game_directory::check_game_processes(directory)?;
        let review = review_files(&directory.join("game"), &old, &new)?;

        Ok(Self {
            current,
            target,
            game,
            loader,
            review,
            archive: Some(archive),
            old,
            new,
        })
    }

    pub fn changes(&self, game: &Path, use_pack: &BTreeSet<usize>) -> Result<Vec<PackFileChange>> {
        ensure!(
            self.review == review_files(game, &self.old, &self.new)?,
            tr!("实例文件已变更，请重新核对整合包更新")
        );
        self.review.changes(use_pack)
    }

    pub fn stage(
        &self,
        root: &Path,
        choices: Option<&BTreeSet<usize>>,
        #[cfg(not(target_os = "android"))] java: crate::minecraft::settings::JavaChoice,
        control: &Control,
    ) -> Result<StagedPack> {
        let files = match choices {
            Some(choices) => StageFiles::SelectedUpdate(self.review.incoming(choices)?),
            None => StageFiles::FullUpdate,
        };
        control.stage(Stage::Metadata, Some(INDEX_NAME.into()));
        let _downloaded;
        let mut archive = if let Some(archive) = &self.archive {
            ZipArchive::new(File::open(archive.path().join("pack.mrpack"))?)?
        } else {
            let (directory, archive) = fetch_pack_archive(&self.target, root, control)?;
            _downloaded = directory;
            archive
        };

        let index = Index::read(&mut archive)?;
        let target = PackTarget {
            record: PackRecord {
                project_id: self.current.project_id.clone(),
                version_id: self.target.id.clone(),
                title: self.current.title.clone(),
                version: self.target.version_number.clone(),
            },
            location: GameLocation::Isolated,
            icon_url: None,
            #[cfg(not(target_os = "android"))]
            java,
        };

        stage_archive(
            archive,
            index,
            staging_dir(root)?,
            root,
            target,
            files,
            control,
        )
    }
}

impl PackFileReview {
    fn incoming(&self, choices: &BTreeSet<usize>) -> Result<HashSet<PathBuf>> {
        // Disabled mods use the original JAR path in the archive. Deletions have no source.
        Ok(self
            .changes(choices)?
            .into_iter()
            .filter_map(|file| file.incoming)
            .collect())
    }

    fn changes(&self, use_pack: &BTreeSet<usize>) -> Result<Vec<PackFileChange>> {
        let mut changes = self.automatic.clone();
        for &index in use_pack {
            let conflict = self
                .conflicts
                .get(index)
                .filter(|item| item.can_use_pack())
                .context(tr!("整合包冲突处理选项已过期"))?;
            changes.extend(conflict.changes.iter().cloned());
        }

        Ok(changes)
    }
}

fn archive_manifest(
    archive: &mut ZipArchive<File>,
) -> Result<(String, Option<LoaderSelection>, Manifest)> {
    let index = Index::read(archive)?;
    let (game, loader) = index.runtime()?;
    let game = game.to_owned();
    let mut files = Manifest::new();
    let projects: HashMap<_, _> = index
        .files
        .iter()
        .filter(|file| Index::includes(file))
        .filter_map(|file| {
            let project = file.downloads.iter().find_map(|url| {
                let url = Url::parse(url).ok()?;
                if url.host_str() != Some("cdn.modrinth.com") {
                    return None;
                }

                let mut parts = url.path_segments()?;
                (parts.next()? == "data").then_some(())?;
                let project = checked_id(parts.next()?).ok()?;

                (parts.next()? == "versions").then(|| project.to_owned())
            })?;
            Some((file.path.clone(), project))
        })
        .collect();

    for file in index.client_files()? {
        if protected_path(&file.path) {
            continue;
        }

        let project = if mod_path(&file.path) {
            projects.get(&file.label).cloned()
        } else {
            None
        };

        files.insert(
            file.path,
            PackFile {
                hash: file.sha1.to_ascii_lowercase(),
                project,
            },
        );
    }

    let overrides = Overrides::read(archive, "overrides", Some("client-overrides"))?;
    for (entry, path) in overrides.entries() {
        if protected_path(path) {
            continue;
        }

        let mut file = archive.by_index(entry)?;
        let expected = file.size();
        let mut hasher = Sha1::new();
        let mut bytes = 0;
        let mut buffer = [0; 64 * 1024];

        loop {
            let read = file.read(&mut buffer)?;
            if read == 0 {
                break;
            }

            bytes += read as u64;
            ensure!(bytes <= expected, tr!("整合包覆盖文件校验失败"));
            hasher.update(&buffer[..read]);
        }

        ensure!(bytes == expected, tr!("整合包覆盖文件校验失败"));
        files.insert(
            path.to_owned(),
            PackFile {
                hash: hex::encode(hasher.finalize()),
                project: None,
            },
        );
    }

    let mut names = BTreeSet::new();
    for path in files.keys() {
        ensure!(
            names.insert(path.to_string_lossy().to_lowercase()),
            tr!("整合包存在大小写冲突的文件路径")
        );
    }

    for path in &names {
        ensure!(
            !path
                .match_indices(std::path::MAIN_SEPARATOR)
                .any(|(i, _)| names.contains(&path[..i])),
            tr!("整合包存在文件与目录冲突")
        );
    }

    Ok((game, loader, files))
}

fn protected_path(path: &Path) -> bool {
    path.iter()
        .next()
        .and_then(|name| name.to_str())
        .is_some_and(|name| {
            ["saves", "logs", "crash-reports"]
                .iter()
                .any(|protected| name.eq_ignore_ascii_case(protected))
        })
}

pub fn safe_pack_update_path(path: &Path) -> Result<()> {
    ensure!(
        !path.as_os_str().is_empty()
            && !protected_path(path)
            && path.components().all(|part| {
                matches!(part, Component::Normal(value)
                if value.to_str().is_some_and(files::valid_path_component))
            }),
        tr!("整合包更新文件路径无效")
    );
    Ok(())
}

fn mod_path(path: &Path) -> bool {
    path.parent() == Some(Path::new("mods"))
        && path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(valid_filename)
}

fn disabled_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".disabled");
    name.into()
}

enum LocalFile {
    Missing(PathBuf),
    Present(PathBuf, String),
    Blocked,
}

impl LocalFile {
    fn sha1(&self) -> Option<&str> {
        match self {
            Self::Present(_, hash) => Some(hash),
            _ => None,
        }
    }

    fn path(&self) -> Option<&Path> {
        match self {
            Self::Missing(path) | Self::Present(path, _) => Some(path),
            Self::Blocked => None,
        }
    }
}

pub fn pack_file_hash(path: &Path) -> Result<String> {
    let mut file = File::open(path)?;
    let before = file.metadata()?;
    ensure!(before.is_file(), tr!("整合包更新目标不是普通文件"));
    let hash = files::file_sha1(&mut file, before.len(), &Control::default())?;
    let after = file.metadata()?;
    ensure!(
        before.len() == after.len() && before.modified()? == after.modified()?,
        tr!("实例文件已变更，请重新核对整合包更新")
    );

    Ok(hash)
}

fn observe_one(root: &Path, path: &Path) -> Result<LocalFile> {
    let mut full = root.to_owned();
    let mut parts = path.iter().peekable();

    while let Some(part) = parts.next() {
        full.push(part);

        match fs::symlink_metadata(&full) {
            Ok(meta) if parts.peek().is_none() && meta.is_file() => {
                return Ok(LocalFile::Present(path.to_owned(), pack_file_hash(&full)?));
            }
            Ok(meta) if parts.peek().is_some() && meta.is_dir() => {}
            Ok(_) => return Ok(LocalFile::Blocked),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let parent = full.parent().expect("path rooted in the game directory");
                let name = part.to_string_lossy().to_lowercase();

                for entry in fs::read_dir(parent)? {
                    if entry?.file_name().to_string_lossy().to_lowercase() == name {
                        return Ok(LocalFile::Blocked);
                    }
                }

                return Ok(LocalFile::Missing(path.to_owned()));
            }
            Err(error) => return Err(error).with_context(|| full.display().to_string()),
        }
    }

    unreachable!("validated pack path")
}

fn observe(root: &Path, path: &Path, reserved: &BTreeSet<&Path>) -> Result<LocalFile> {
    let active = observe_one(root, path)?;
    if !mod_path(path) {
        return Ok(active);
    }

    let alias = disabled_path(path);
    if reserved.contains(alias.as_path()) {
        return Ok(active);
    }

    let disabled = observe_one(root, &alias)?;
    match (active, disabled) {
        (LocalFile::Missing(_), found @ LocalFile::Present(_, _)) => Ok(found),
        (found, LocalFile::Missing(_)) => Ok(found),
        _ => Ok(LocalFile::Blocked),
    }
}

fn unique_mod_paths(manifest: &Manifest) -> HashMap<&str, Option<&Path>> {
    let mut projects = HashMap::new();
    for (path, file) in manifest {
        if let Some(project) = &file.project {
            projects
                .entry(project.as_str())
                .and_modify(|path| *path = None)
                .or_insert(Some(path.as_path()));
        }
    }

    projects
}

fn change(path: &Path, existing: &LocalFile, new: Option<(&Path, &str)>) -> Option<PackFileChange> {
    let before = existing.sha1();
    let after = new.map(|(_, hash)| hash);

    (before != after).then(|| PackFileChange {
        path: path.to_owned(),
        before: before.map(str::to_owned),
        after: after.map(str::to_owned),
        incoming: new.map(|(path, _)| path.to_owned()),
    })
}

fn review_files(root: &Path, old: &Manifest, new: &Manifest) -> Result<PackFileReview> {
    ensure!(
        fs::symlink_metadata(root)?.is_dir(),
        tr!("找不到实例游戏目录")
    );
    let mut review = PackFileReview {
        automatic: Vec::new(),
        conflicts: Vec::new(),
    };
    let reserved: BTreeSet<_> = old.keys().chain(new.keys()).map(PathBuf::as_path).collect();
    let mut names = BTreeMap::<String, &Path>::new();
    let mut blocked = BTreeSet::new();

    for &path in &reserved {
        if let Some(other) = names.insert(path.to_string_lossy().to_lowercase(), path) {
            blocked.extend([other, path]);
        }

        for ancestor in path.ancestors().skip(1) {
            if reserved.contains(ancestor) {
                blocked.extend([ancestor, path]);
            }
        }
    }

    let paths = unique_mod_paths(new);
    let renamed: BTreeMap<_, _> = unique_mod_paths(old)
        .into_iter()
        .filter_map(|(project, before)| {
            let before = before?;
            let after = (*paths.get(project)?)?;
            (!new.contains_key(before) && !old.contains_key(after)).then_some((before, after))
        })
        .collect();
    let renamed_targets: BTreeSet<_> = renamed.values().copied().collect();

    for path in reserved.iter().copied() {
        if renamed_targets.contains(path) {
            continue;
        }

        let before = old.get(path).map(|file| file.hash.as_str());
        let incoming = renamed.get(path).copied().unwrap_or(path);
        let after = new.get(incoming).map(|file| file.hash.as_str());

        if before == after && path == incoming {
            continue;
        }

        if blocked.contains(path) || blocked.contains(incoming) {
            review.conflicts.push(PackConflict {
                path: path.to_owned(),
                incoming: after.map(|_| incoming.to_owned()),
                kind: PackConflictKind::BlockedPath,
                changes: Vec::new(),
            });
            continue;
        }

        let local = observe(root, path, &reserved)?;
        let destination = (path != incoming)
            .then(|| observe(root, incoming, &reserved))
            .transpose()?;

        let kind = if local.path().is_none()
            || destination
                .as_ref()
                .is_some_and(|file| file.path().is_none())
        {
            Some(PackConflictKind::BlockedPath)
        } else if let Some(destination) = &destination
            && destination.sha1().is_some()
            && destination.sha1() != after
        {
            Some(PackConflictKind::LocalAddition)
        } else if local.sha1() == before
            || (destination.is_none() && local.sha1() == after)
            || destination
                .as_ref()
                .is_some_and(|file| local.sha1().is_none() && file.sha1() == after)
        {
            None
        } else if local.sha1().is_none() {
            Some(PackConflictKind::LocalDeletion)
        } else if before.is_none() {
            Some(PackConflictKind::LocalAddition)
        } else {
            Some(PackConflictKind::LocalEdit)
        };

        let mut changes = Vec::new();

        if kind != Some(PackConflictKind::BlockedPath) {
            let actual = local.path().expect("not blocked");
            if let Some(destination) = &destination {
                changes.extend(change(actual, &local, None));
                let original_destination = destination.path().expect("not blocked");
                let target = if destination.sha1().is_none() && actual != path {
                    disabled_path(incoming)
                } else {
                    original_destination.to_owned()
                };

                changes.extend(change(
                    &target,
                    destination,
                    after.map(|hash| (incoming, hash)),
                ));
            } else {
                changes.extend(change(actual, &local, after.map(|hash| (incoming, hash))));
            }
        }

        if let Some(kind) = kind {
            review.conflicts.push(PackConflict {
                path: local.path().unwrap_or(path).to_owned(),
                incoming: after.map(|_| incoming.to_owned()),
                kind,
                changes,
            });
        } else {
            review.automatic.extend(changes);
        }
    }

    Ok(review)
}

#[cfg(test)]
#[path = "../../../../../test/core/minecraft/modrinth/pack_update.rs"]
mod tests;
