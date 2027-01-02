//! Reversible change sets. Capture only touched paths, mod records and runtime keys.
//! File paths are always game-relative and validated by the pack update policy.
use super::{
    CONFIG_FILE, Record, mods, move_noclobber,
    pack_update::{current_hash, game_path},
    write,
};
use crate::minecraft::{
    game_directory,
    modrinth::{ModRecord, safe_pack_update_path},
    snapshots::{self, Blob, Objects},
};
use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, File},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use tempfile::NamedTempFile;

const ROOT: &str = "restore-points";
const PENDING: &str = ".rollback-pending";
const KEYS: [&str; 7] = [
    "version",
    "kind",
    "loader",
    "build",
    "required_java",
    "launch_version",
    "pack",
];

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    Mods,
    Pack,
    Loader,
    Repair,
}

#[derive(Serialize, Deserialize)]
struct Change {
    path: PathBuf,
    original: Option<Blob>,
    expected: Option<String>, // SHA-1 from the verified update
}
#[derive(Serialize, Deserialize)]
struct Setting {
    key: String,
    original: Option<Value>,
    expected: Option<Value>,
}

#[derive(Serialize, Deserialize)]
struct Point {
    operation: Operation,
    time: i64,
    files: Vec<Change>,
    removed: Vec<ModRecord>,
    added: Vec<ModRecord>,
    settings: Vec<Setting>,
}

pub struct Summary {
    pub id: String,
    pub directory: PathBuf,
    pub time: i64,
    pub operation: Operation,
    pub lines: Vec<String>,
}

pub(super) struct Capture(Option<PathBuf>);
impl Capture {
    pub fn complete(mut self) {
        self.0 = None;
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        if let Some(path) = &self.0 {
            let _ = fs::remove_file(path);
        }
    }
}

// Option<Value> reads both JSON null and an absent value as None. Match
// Record's optional fields the same way, including points already on disk.
fn setting_value<'a>(key: &str, value: Option<&'a Value>) -> Option<&'a Value> {
    match key {
        "kind" | "build" | "required_java" | "launch_version" | "pack" => {
            value.filter(|v| !v.is_null())
        }
        _ => value,
    }
}

pub(super) fn capture(
    directory: &Path,
    operation: Operation,
    paths: impl IntoIterator<Item = (PathBuf, Option<String>, Option<String>)>,
    manifests: Option<(&[ModRecord], &[ModRecord])>,
    config: Option<(&Value, &Value)>,
) -> Result<Capture> {
    let game = directory.join("game");
    let root = directory.join(ROOT);
    snapshots::directory(&root, true)?;
    let objects = Objects::open(&root)?;
    let mut files = Vec::new();
    let mut seen = HashSet::new();

    for (path, before, expected) in paths {
        let live = game_path(&game, &path, false)?;
        ensure!(
            seen.insert(path.to_string_lossy().to_lowercase()),
            tr!("整合包存在大小写冲突的文件路径")
        );
        ensure!(
            current_hash(&live)? == before,
            tr!("实例文件已变更，请重新核对整合包更新")
        );
        let original = before.map(|_| objects.store(&live)).transpose()?;
        files.push(Change {
            path,
            original,
            expected,
        });
    }

    let (removed, added) = if let Some((old, new)) = manifests {
        let diff = |a: &[ModRecord], b: &[ModRecord]| {
            let other = b
                .iter()
                .map(|m| (&m.filename, m))
                .collect::<BTreeMap<_, _>>();

            a.iter()
                .filter(|m| other.get(&m.filename).copied() != Some(*m))
                .cloned()
                .collect::<Vec<_>>()
        };
        (diff(old, new), diff(new, old))
    } else {
        (vec![], vec![])
    };

    let mut settings = Vec::new();

    if let Some((old, new)) = config {
        for key in KEYS {
            let original = setting_value(key, old.get(key));
            let expected = setting_value(key, new.get(key));

            if original != expected {
                settings.push(Setting {
                    key: key.into(),
                    original: original.cloned(),
                    expected: expected.cloned(),
                });
            }
        }
    }

    if files.is_empty() && settings.is_empty() && removed.is_empty() && added.is_empty() {
        return Ok(Capture(None));
    }

    let point = Point {
        operation,
        time: SystemTime::now()
            .duration_since(UNIX_EPOCH)?
            .as_millis()
            .try_into()?,
        files,
        removed,
        added,
        settings,
    };
    let bytes = serde_json::to_vec(&point)?;
    let path = root.join(format!("{}.json", snapshots::hash(&bytes)));
    let mut temp = NamedTempFile::new_in(&root)?;

    use std::io::Write as _;
    temp.write_all(&bytes)?;
    temp.as_file().sync_all()?;
    temp.persist_noclobber(&path)?;

    Ok(Capture(Some(path)))
}

fn read(root: &Path, id: &str) -> Result<Point> {
    ensure!(
        snapshots::valid_hash(id) && snapshots::directory(root, false)?,
        tr!("恢复点不存在")
    );
    let path = root.join(format!("{id}.json"));
    let mut bytes = Vec::new();
    use std::io::Read as _;
    snapshots::file(&path)?.read_to_end(&mut bytes)?;
    ensure!(snapshots::hash(&bytes) == id, tr!("恢复点校验失败"));
    let point: Point = serde_json::from_slice(&bytes)?;
    for change in &point.files {
        safe_pack_update_path(&change.path)?;
    }

    ensure!(
        point
            .settings
            .iter()
            .all(|s| KEYS.contains(&s.key.as_str())),
        tr!("恢复点校验失败")
    );

    Ok(point)
}

fn records(directory: &Path) -> Result<Vec<(String, Point)>> {
    let root = directory.join(ROOT);
    if !snapshots::directory(&root, false)? {
        return Ok(vec![]);
    }

    let mut all = Vec::new();
    for item in fs::read_dir(&root)? {
        let path = item?.path();
        if path.extension().is_none_or(|s| s != "json") {
            continue;
        }

        let id = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        all.push((id.to_owned(), read(&root, id)?));
    }

    Ok(all)
}

pub fn list(directory: &Path, content: &Path) -> Result<Vec<Summary>> {
    let mut results = Vec::new();
    for dir in std::iter::once(directory).chain((content != directory).then_some(content)) {
        for (id, point) in records(dir)? {
            let mut lines = Vec::new();
            for setting in &point.settings {
                let value = |v: &Option<Value>| {
                    v.as_ref()
                        .map(|v| v.get("version").unwrap_or(v).to_string())
                        .unwrap_or_else(|| "-".into())
                };
                lines.push(format!(
                    "{}  {} → {}",
                    setting.key,
                    value(&setting.original),
                    value(&setting.expected)
                ));
            }

            for change in &point.files {
                let marker = match (&change.original, &change.expected) {
                    (Some(_), Some(_)) => "~",
                    (None, _) => "+",
                    _ => "-",
                };
                lines.push(format!("{marker} {}", change.path.display()));
            }

            results.push(Summary {
                id,
                directory: dir.to_owned(),
                time: point.time,
                operation: point.operation,
                lines,
            });
        }
    }

    results.sort_by_key(|r| std::cmp::Reverse(r.time));
    Ok(results)
}

fn reverse_config(dir: &Path, point: &Point) -> Result<Option<Value>> {
    if point.settings.is_empty() {
        return Ok(None);
    }

    let mut config: Value = serde_json::from_reader(snapshots::file(&dir.join(CONFIG_FILE))?)?;
    let map = config.as_object_mut().context(tr!("恢复点校验失败"))?;

    for setting in &point.settings {
        ensure!(
            setting_value(&setting.key, map.get(&setting.key)) == setting.expected.as_ref(),
            tr!("实例配置已变化，请先回滚后续更新")
        );

        if let Some(old) = &setting.original {
            map.insert(setting.key.clone(), old.clone());
        } else {
            map.remove(&setting.key);
        }
    }

    Record::deserialize(&config)?;

    Ok(Some(config))
}

fn reverse_mods(dir: &Path, point: &Point) -> Result<Option<Vec<ModRecord>>> {
    if point.removed.is_empty() && point.added.is_empty() {
        return Ok(None);
    }

    let mut records = mods::read_manifest(dir)?;
    for new in &point.added {
        let pos = records
            .iter()
            .position(|m| m == new)
            .context(tr!("模组记录已更改，请重新打开实例"))?;
        records.remove(pos);
    }

    for old in &point.removed {
        ensure!(
            !records
                .iter()
                .any(|m| m.filename.eq_ignore_ascii_case(&old.filename)
                    || m.project_id == old.project_id),
            tr_format!("目标实例已有「{}」的模组或同名文件", old.name)
        );
        records.push(old.clone());
    }

    Ok(Some(records))
}

#[derive(Serialize, Deserialize)]
enum Target {
    Game(PathBuf),
    Config,
    Manifest,
}
impl Target {
    fn resolve(&self, dir: &Path) -> Result<PathBuf> {
        match self {
            Self::Game(path) => game_path(&dir.join("game"), path, true),
            Self::Config => Ok(dir.join(CONFIG_FILE)),
            Self::Manifest => Ok(dir.join("mods.json")),
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Replacement {
    target: Target,
    current: Option<Blob>,
    restored: Option<Blob>,
}

fn inspect(path: &Path) -> Result<Option<Blob>> {
    snapshots::metadata(path)?
        .map(|_| Blob::inspect(path))
        .transpose()
}

fn undo_change(dir: &Path, pending: &Path, i: usize, change: &Replacement) -> Result<()> {
    let old = pending.join(format!("old-{i}"));
    let prior = inspect(&old)?;
    if prior.is_none() && change.current.is_some() {
        return Ok(());
    }

    ensure!(prior == change.current, tr!("恢复点校验失败"));
    let live = change.target.resolve(dir)?;
    if let Some(blob) = inspect(&live)? {
        let incoming = pending.join(format!("new-{i}"));
        ensure!(
            Some(blob) == change.restored && snapshots::metadata(&incoming)?.is_none(),
            tr_format!("文件已被修改，未覆盖 {}", live.display())
        );
        move_noclobber(&live, &incoming)?;
    }

    if prior.is_some() {
        move_noclobber(&old, &live)?;
    }

    Ok(())
}

// If a launch was interrupted, return to the post-update state unless the restore
// point was already consumed. Never overwrite unrelated edits made after a crash.
fn unwind(dir: &Path, pending: &Path) -> Result<()> {
    if !snapshots::directory(pending, false)? {
        return Ok(());
    }

    if snapshots::metadata(&pending.join("committed"))?.is_none() {
        let path = pending.join("plan.json");
        let input = snapshots::file(&path)?;
        #[cfg(test)]
        let input = super::faults::reader(&path, input);
        let changes: Vec<Replacement> = serde_json::from_reader(input)?;

        // A denied path must not strand other originals. Keep the plan until all
        // entries have been restored so a later attempt can finish the rest.
        let mut failure = None;
        for (i, change) in changes.iter().enumerate().rev() {
            if let Err(error) = undo_change(dir, pending, i, change) {
                failure.get_or_insert(error);
            }
        }

        if let Some(error) = failure {
            return Err(error);
        }
    }

    super::finish_transaction(dir, pending)?;

    Ok(())
}

pub(super) fn recover(dir: &Path) -> Result<()> {
    let pending = dir.join(PENDING);
    if !snapshots::directory(&pending, false)? {
        return Ok(());
    }

    let _game = game_directory::lock(dir)?;
    let _active = game_directory::lock_if_present(dir)?;
    let _mods = mods::lock(dir)?;
    let _content = super::lock(&dir.join("content.lock"))?;

    unwind(dir, &pending)
}

fn referenced_hashes(points: &[(String, Point)]) -> HashSet<&str> {
    points
        .iter()
        .flat_map(|(_, point)| &point.files)
        .filter_map(|file| file.original.as_ref().map(|blob| blob.hash.as_str()))
        .collect()
}

fn prune(dir: &Path) -> Result<()> {
    let all = records(dir)?;
    let hashes = referenced_hashes(&all);
    Objects::open(&dir.join(ROOT))?.prune(&hashes)
}

pub fn apply(dir: &Path, content: &Path, id: &str, delete: bool) -> Result<Option<Record>> {
    apply_inner(dir, content, id, delete).map_err(crate::minecraft::storage::restore_error)
}

fn apply_inner(dir: &Path, content: &Path, id: &str, delete: bool) -> Result<Option<Record>> {
    let _lock = game_directory::lock(dir)?;
    let _shared = (dir != content)
        .then(|| game_directory::lock(content))
        .transpose()?;
    let _game = game_directory::lock_if_present(content)?;

    #[cfg(not(target_os = "android"))]
    game_directory::check_game_processes(content)?;
    let _mods = mods::lock(dir)?;
    let _content = super::lock(&dir.join("content.lock"))?;
    let pending = dir.join(PENDING);

    unwind(dir, &pending)?;
    ensure!(!super::pack_update_pending(dir), tr!("请先完成整合包更新"));
    let root = dir.join(ROOT);
    let point = read(&root, id)?;
    let point_path = root.join(format!("{id}.json"));

    if delete {
        fs::remove_file(point_path)?;
        prune(dir)?;
        return Ok(None);
    }

    crate::minecraft::storage::check_staging_space(
        dir,
        point
            .files
            .iter()
            .filter_map(|change| change.original.as_ref()),
    )?;
    let objects = Objects::open(&root)?;
    let config = reverse_config(dir, &point)?;
    let current = reverse_mods(dir, &point)?;
    let stage = tempfile::Builder::new()
        .prefix(".revert-")
        .tempdir_in(dir)?;
    let mut changes = Vec::new();

    for (i, change) in point.files.iter().enumerate() {
        let target = Target::Game(change.path.clone());
        let live = target.resolve(dir)?;
        ensure!(
            current_hash(&live)? == change.expected,
            tr_format!("文件已被修改，未覆盖 {}", change.path.display())
        );

        if let Some(blob) = &change.original {
            let path = stage.path().join(format!("new-{i}"));
            let mut output = File::create_new(&path)?;
            let sink = &mut output;
            #[cfg(test)]
            let sink = super::faults::writer(&path, sink);
            objects.copy(blob, sink)?;
            output.sync_all()?;
        }

        changes.push(Replacement {
            target,
            current: inspect(&live)?,
            restored: change.original.clone(),
        });
    }

    for (target, data) in [
        (
            Target::Manifest,
            current.map(serde_json::to_value).transpose()?,
        ),
        (Target::Config, config.clone()),
    ] {
        if let Some(data) = data {
            let new = stage.path().join(format!("new-{}", changes.len()));
            write(&new, &data)?;
            changes.push(Replacement {
                current: inspect(&target.resolve(dir)?)?,
                target,
                restored: inspect(&new)?,
            });
        }
    }

    write(&stage.path().join("plan.json"), &changes)?;
    fs::rename(stage.path(), &pending)?;
    let _ = stage.keep();
    let result = (|| -> Result<()> {
        for (i, change) in changes.iter().enumerate() {
            let live = change.target.resolve(dir)?;
            ensure!(
                inspect(&live)? == change.current,
                tr_format!("文件已被修改，未覆盖 {}", live.display())
            );

            if change.current.is_some() {
                fs::rename(&live, pending.join(format!("old-{i}")))?;
            }

            if change.restored.is_some() {
                move_noclobber(&pending.join(format!("new-{i}")), &live)?;
            }
        }

        fs::rename(point_path, pending.join("committed"))?;
        Ok(())
    })();

    if let Err(e) = result {
        unwind(dir, &pending).context(tr!("回滚未完成，原文件已保留"))?;
        return Err(e);
    }

    if let Err(e) = unwind(dir, &pending).and_then(|_| prune(dir)) {
        log::warn!("Deferred restore cleanup: {e:#}");
    }

    Ok(config.map(serde_json::from_value).transpose()?)
}

#[cfg(test)]
#[path = "../../../../test/ui/desktop/store/restore.rs"]
pub(super) mod tests;

pub fn unused(dir: &Path, approval: Option<&snapshots::Unused>) -> Result<snapshots::Unused> {
    if !snapshots::directory(&dir.join(ROOT), false)? {
        return Ok(snapshots::Unused::default());
    }

    let _game = game_directory::lock(dir)?;
    let _active = game_directory::lock_if_present(dir)?;
    let _mods = mods::lock(dir)?;
    let _content = super::lock(&dir.join("content.lock"))?;

    ensure!(
        snapshots::metadata(&dir.join(PENDING))?.is_none() && !super::pack_update_pending(dir),
        tr!("请先恢复未完成的实例变更。")
    );
    let all = records(dir)?;
    let hashes = referenced_hashes(&all);

    Objects::open(&dir.join(ROOT))?.unused(&hashes, approval)
}
