//! Backups live outside the game tree and follow its content isolation policy.
use super::{Control, LEVEL_FILE, folder_entries, has_level_file, is_java_level};
use anyhow::{Context as _, Result, bail, ensure};
use bamboo_install::files;
use bamboo_instance::game_directory;
use bamboo_storage::snapshots::{self, Blob, Objects, directory, metadata};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use tempfile::NamedTempFile;
use zip::{ZipWriter, write::SimpleFileOptions};

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub enum Kind {
    Manual,
    Automatic,
    BeforeOverwrite,
}

#[derive(Clone, Debug)]
pub struct Backup {
    pub id: String,
    pub folder: String,
    pub created: i64,
    pub bytes: u64,
    pub files: usize,
    pub kind: Kind,
}

#[derive(Default)]
pub struct Catalog {
    pub backups: Vec<Backup>,
    /// Maximum automatic records per world. Zero disables future backups.
    pub automatic: usize,
}

#[derive(Serialize, Deserialize)]
struct Record {
    folder: String,
    created: u64,
    kind: Kind,
    files: BTreeMap<String, Blob>,
}

pub enum Action {
    List,
    Save(String),
    SetAutomatic(usize),
    Delete(String),
    Restore { id: String, replace: bool },
}

pub struct Store {
    root: PathBuf,
    saves: PathBuf,
    objects: Objects,
    records: Vec<(String, Record)>,
    automatic: usize,
    _locks: (File, Option<File>, File),
}

// Keep the world visible even if the process dies before staging cleanup.
// Some removable filesystems only support ordinary rename.
#[cfg(any(target_os = "linux", target_os = "android", target_os = "macos"))]
fn exchange_world(original: &Path, staged: &Path) -> io::Result<bool> {
    use rustix::{
        fs::{CWD, RenameFlags, renameat_with},
        io::Errno,
    };

    match renameat_with(CWD, original, CWD, staged, RenameFlags::EXCHANGE) {
        Ok(()) => Ok(true),
        Err(Errno::NOSYS | Errno::OPNOTSUPP | Errno::INVAL) => Ok(false),
        Err(error) => Err(error.into()),
    }
}

fn now() -> Result<u64> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)?
        .as_nanos()
        .try_into()?)
}

fn checked_world(folder: &str) -> Result<()> {
    ensure!(files::valid_path_component(folder), tr!("存档文件夹名无效"));
    Ok(())
}

fn policy(root: &Path) -> Result<usize> {
    let path = root.join("automatic.json");
    if metadata(&path)?.is_none() {
        return Ok(0);
    }

    let count = serde_json::from_reader(snapshots::file(&path)?)?;
    ensure!(
        matches!(count, 0 | 3 | 5 | 10 | 20),
        tr!("自动备份数量无效")
    );

    Ok(count)
}

pub fn session_lock(world: &Path) -> Result<Option<File>> {
    let path = world.join("session.lock");
    let Some(m) = metadata(&path)? else {
        return Ok(None);
    };

    ensure!(m.is_file(), tr!("存档锁无效"));
    let lock = File::options().read(true).write(true).open(&path)?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(fs::TryLockError::WouldBlock) => bail!(tr!("存档正在使用，请退出世界")),
        Err(fs::TryLockError::Error(error)) => return Err(error.into()),
    }

    // Java FileChannel.lock uses POSIX record locks, independent of flock on Linux.
    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "android"))]
    {
        use std::os::fd::AsRawFd as _;
        let mut range: libc::flock = unsafe { std::mem::zeroed() };
        range.l_type = libc::F_WRLCK as _;
        range.l_whence = libc::SEEK_SET as _;

        if unsafe { libc::fcntl(lock.as_raw_fd(), libc::F_SETLK, &range) } == -1 {
            let error = io::Error::last_os_error();
            if matches!(error.raw_os_error(), Some(libc::EAGAIN | libc::EACCES)) {
                bail!(tr!("存档正在使用，请退出世界"));
            }

            return Err(error.into());
        }
    }

    Ok(Some(lock))
}

fn stamps(world: &Path) -> Result<BTreeMap<String, (u64, SystemTime)>> {
    let mut set = BTreeMap::new();
    for entry in folder_entries(world, &Control::default())? {
        let path = world.join(&entry.path);
        let meta = metadata(&path)?.context(tr!("备份期间文件发生变化，请重试"))?;
        let name = entry
            .path
            .to_str()
            .context(tr!("存档文件夹名无效"))?
            .replace('\\', "/");

        set.insert(name, (meta.len(), meta.modified()?));
    }

    Ok(set)
}

impl Store {
    pub fn open(content: &Path) -> Result<Self> {
        ensure!(directory(content, false)?, tr!("实例目录不存在"));
        let lock = game_directory::lock(content)?;
        let game = game_directory::lock_if_present(content)?;
        let path = content.join("content.lock");

        metadata(&path)?;
        let writer = File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;
        writer
            .try_lock()
            .context(tr!("另一个进程正在修改相关数据"))?;
        let root = content.join("world-backups");
        directory(&root, true)?;
        directory(&root.join("records"), true)?;
        let saves = content.join("game/saves");
        directory(&content.join("game"), false)?;
        directory(&saves, false)?;
        let mut records = Vec::new();
        for item in fs::read_dir(root.join("records"))? {
            let path = item?.path();
            if path.extension().is_none_or(|s| s != "json") {
                continue;
            }

            let id = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or_default();
            let mut input = snapshots::file(&path)?;
            #[cfg(test)]
            let mut input = faults::reader(&path, &mut input);
            let mut bytes = Vec::new();

            use std::io::Read as _;
            input.read_to_end(&mut bytes)?;
            ensure!(snapshots::hash(&bytes) == id, tr!("备份清单校验失败"));
            let record: Record = serde_json::from_slice(&bytes)?;
            checked_world(&record.folder)?;
            ensure!(
                record.files.contains_key(LEVEL_FILE),
                tr!("备份缺少 level.dat")
            );

            for (key, blob) in &record.files {
                files::archive_path(key)?;
                ensure!(
                    key != "session.lock" && snapshots::valid_hash(&blob.hash),
                    tr!("备份清单校验失败")
                );
            }

            records.push((id.to_owned(), record));
        }

        records.sort_by_key(|(_, r)| std::cmp::Reverse(r.created));

        Ok(Self {
            automatic: policy(&root)?,
            objects: Objects::open(&root)?,
            root,
            saves,
            records,
            _locks: (lock, game, writer),
        })
    }

    fn save(&mut self, folder: &str, kind: Kind) -> Result<bool> {
        checked_world(folder)?;
        let world = self.saves.join(folder);
        ensure!(directory(&world, false)?, tr!("目标存档不存在"));
        let session = session_lock(&world)?;

        self.save_locked(folder, kind, &session)
    }

    // Match the actual backup against the reviewed files, since an external
    // editor can still change the world during a long transfer.
    pub fn save_before_sync(
        &mut self,
        folder: &str,
        session: &Option<File>,
        expected: &BTreeMap<String, Blob>,
    ) -> Result<()> {
        self.save_locked(folder, Kind::BeforeOverwrite, session)?;
        ensure!(
            &self.records[0].1.files == expected,
            tr!("本地文件在核对后发生了变化，请重新核对。")
        );
        Ok(())
    }

    fn save_locked(&mut self, folder: &str, kind: Kind, session: &Option<File>) -> Result<bool> {
        let world = self.saves.join(folder);
        let before = stamps(&world)?;
        let mut files = BTreeMap::new();

        for key in before.keys() {
            files.insert(key.clone(), self.objects.store(&world.join(key))?);
        }

        ensure!(
            before == stamps(&world)?
                && (session.is_some() || metadata(&world.join("session.lock"))?.is_none()),
            tr!("备份期间文件发生变化，请重试")
        );

        if kind == Kind::Automatic
            && self
                .records
                .iter()
                .find(|(_, r)| r.folder == folder)
                .is_some_and(|(_, r)| r.files == files)
        {
            return Ok(false);
        }

        let record = Record {
            folder: folder.to_owned(),
            created: now()?,
            kind,
            files,
        };
        let bytes = serde_json::to_vec(&record)?;
        let id = snapshots::hash(&bytes);
        let mut output = NamedTempFile::new_in(self.root.join("records"))?;

        output.write_all(&bytes)?;
        output.as_file().sync_all()?;
        output.persist_noclobber(self.root.join("records").join(format!("{id}.json")))?;
        self.records.insert(0, (id, record));

        Ok(true)
    }

    fn remove(&mut self, id: &str) -> Result<()> {
        let index = self
            .records
            .iter()
            .position(|(key, _)| key == id)
            .context(tr!("备份不存在"))?;
        fs::remove_file(self.root.join("records").join(format!("{id}.json")))?;
        self.records.remove(index);
        Ok(())
    }

    fn collect(&self) -> Result<()> {
        let referenced = self
            .records
            .iter()
            .flat_map(|(_, r)| r.files.values().map(|b| b.hash.as_str()))
            .collect::<HashSet<_>>();
        self.objects.prune(&referenced)
    }

    fn retain(&mut self) -> Result<()> {
        if self.automatic == 0 {
            return Ok(());
        }

        let mut counts = HashMap::new();
        let mut expired = Vec::new();

        for (id, r) in &self.records {
            if r.kind != Kind::Automatic {
                continue;
            }

            let n = counts.entry(&r.folder).or_insert(0);
            *n += 1;

            if *n > self.automatic {
                expired.push(id.clone())
            }
        }

        for id in expired {
            self.remove(&id)?;
        }

        self.collect()
    }

    fn record(&self, id: &str) -> Result<&Record> {
        self.records
            .iter()
            .find(|(key, _)| key == id)
            .map(|(_, record)| record)
            .context(tr!("备份不存在"))
    }

    fn restore(&mut self, id: &str, replace: bool) -> Result<String> {
        let record = self.record(id)?;
        let folder = record.folder.clone();
        let parent = self.saves.parent().unwrap();

        directory(parent, true)?;
        bamboo_storage::storage::check_staging_space(parent, record.files.values())?;
        directory(&self.saves, true)?;
        let stage = tempfile::Builder::new()
            .prefix(".restore-")
            .tempdir_in(parent)?;
        let new = stage.path().join("new");
        fs::create_dir(&new)?;

        for (key, blob) in &record.files {
            let path = new.join(files::archive_path(key)?);
            fs::create_dir_all(path.parent().unwrap())?;
            let mut output = File::create_new(&path)?;
            let sink = &mut output;
            #[cfg(test)]
            let sink = faults::writer(&path, sink);
            self.objects.copy(blob, sink)?;
            output.sync_all()?;
        }

        is_java_level(&new.join(LEVEL_FILE))?;
        let original = self.saves.join(&folder);
        let present = directory(&original, false)?;

        if replace && present {
            let session = session_lock(&original)?;
            self.save_locked(&folder, Kind::BeforeOverwrite, &session)?;

            #[cfg(any(target_os = "linux", target_os = "android", target_os = "macos"))]
            if exchange_world(&original, &new)? {
                return Ok(folder);
            }

            let old = stage.path().join("previous");
            fs::rename(&original, &old)?;

            if let Err(error) = fs::rename(&new, &original) {
                if fs::rename(&old, &original).is_err() {
                    let kept = stage.keep();
                    bail!(tr_format!(
                        "恢复失败，原存档已保留在 {}",
                        kept.join("previous").display()
                    ));
                }

                return Err(error.into());
            }

            return Ok(folder);
        }

        let mut name = folder.clone();
        let mut n = 2;

        while metadata(&self.saves.join(&name))?.is_some() {
            name = format!("{folder} ({n})");
            n += 1;
        }

        fs::rename(new, self.saves.join(&name))?;

        Ok(name)
    }

    fn catalog(self) -> Catalog {
        let backups = self
            .records
            .into_iter()
            .map(|(id, r)| Backup {
                id,
                folder: r.folder,
                created: (r.created / 1_000_000) as i64,
                kind: r.kind,
                files: r.files.len(),
                bytes: r
                    .files
                    .values()
                    .fold(0u64, |sum, b| sum.saturating_add(b.size)),
            })
            .collect();

        Catalog {
            backups,
            automatic: self.automatic,
        }
    }
}

pub fn perform(content: &Path, action: Action) -> Result<(Catalog, Option<String>)> {
    let mut store = Store::open(content)?;
    let mut restored = None;

    match action {
        Action::List => (),
        Action::SetAutomatic(count) => {
            ensure!(
                matches!(count, 0 | 3 | 5 | 10 | 20),
                tr!("自动备份数量无效")
            );
            snapshots::atomic_json(&store.root.join("automatic.json"), &count)?;
            store.automatic = count;
            store.retain()?;
        }
        Action::Save(folder) => {
            store.save(&folder, Kind::Manual)?;
        }
        Action::Delete(id) => {
            store.remove(&id)?;
            store.collect()?;
        }
        Action::Restore { id, replace } => {
            let result = store.restore(&id, replace);
            restored = Some(result.map_err(bamboo_storage::storage::restore_error)?);
        }
    }

    Ok((store.catalog(), restored))
}

/// Called after exit. Disabled instances perform no directory scan or lock acquisition.
pub fn automatic(content: &Path) -> Result<usize> {
    let root = content.join("world-backups");
    if !directory(&root, false)? || policy(&root)? == 0 {
        return Ok(0);
    }

    let mut store = Store::open(content)?;
    if store.automatic == 0 || !directory(&store.saves, false)? {
        return Ok(0);
    }

    let mut saved = 0;
    for entry in fs::read_dir(&store.saves)? {
        let item = entry?;
        if item.file_type()?.is_dir() && has_level_file(&item.path()) {
            let name = item
                .file_name()
                .into_string()
                .map_err(|_| anyhow::anyhow!(tr!("存档文件夹名无效")))?;
            saved += usize::from(store.save(&name, Kind::Automatic)?);
        }
    }

    store.retain()?;

    Ok(saved)
}

pub fn export(content: &Path, id: &str, destination: &Path) -> Result<PathBuf> {
    let store = Store::open(content)?;
    let record = store.record(id)?;
    let mut output = NamedTempFile::new_in(destination)?;
    let mut archive = ZipWriter::new(output.as_file_mut());

    for (name, blob) in &record.files {
        archive.start_file(
            name,
            SimpleFileOptions::default().large_file(blob.size >= u32::MAX as u64),
        )?;
        store.objects.copy(blob, &mut archive)?;
    }

    archive.finish()?.sync_all()?;
    let path = destination.join(format!(
        "{}-{}.zip",
        record.folder,
        record.created / 1_000_000
    ));
    output.persist_noclobber(&path)?;

    Ok(path)
}

#[cfg(test)]
#[path = "../../../../test/support/storage_fault.rs"]
mod faults;

#[cfg(test)]
#[path = "../../../../test/core/minecraft/world_backup.rs"]
mod tests;

/// Validate all manifests under the same locks as backup creation and restore.
pub fn unused(content: &Path, approval: Option<&snapshots::Unused>) -> Result<snapshots::Unused> {
    if !directory(&content.join("world-backups"), false)? {
        return Ok(snapshots::Unused::default());
    }

    let store = Store::open(content)?;
    let referenced = store
        .records
        .iter()
        .flat_map(|(_, r)| r.files.values().map(|b| b.hash.as_str()))
        .collect::<HashSet<_>>();
    store.objects.unused(&referenced, approval)
}
