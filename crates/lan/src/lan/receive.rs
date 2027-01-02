use super::*;
use super::{pairing::Invite, wire::Connection};
use std::io::BufWriter;

pub struct Review {
    pub files: Vec<String>,
    pub skipped: Vec<String>,
    pub copies: Vec<String>,
    pub updates: Vec<String>,
    pub unchanged: usize,
    pub network: u64,
    pub resumed: u64,
    root: PathBuf,
    sender: Option<(Invite, String)>,
    list: List,
    local: Index,
    // Each game directory is a unit. Never merge region files of divergent worlds.
    worlds: BTreeMap<String, String>,
    next: BTreeMap<String, String>,
    before: BTreeMap<String, String>,
    receipt: Vec<u8>,
}

pub struct Outcome {
    pub files: usize,
    pub received: u64,
    pub confirmed: bool,
    pub copies: Vec<String>,
}

// The local identity is unrelated to the account or hardware. A baseline
// belongs to exactly one pair, including when sender and receiver swap roles.
pub(super) fn identity(root: &Path, scope: Scope) -> Result<[u8; 16]> {
    if scope == Scope::Content {
        return Ok([0; 16]);
    }

    let path = root.join("lan-id.json");
    if metadata(&path)?.is_some() {
        return Ok(serde_json::from_reader(snapshots::file(&path)?)?);
    }

    let mut id = [0; 16];
    getrandom::fill(&mut id).map_err(|_| anyhow::anyhow!(tr!("无法创建配对码")))?;
    snapshots::atomic_json(&path, &id)?;

    Ok(id)
}

fn history_file(root: &Path, peer: &[u8; 16]) -> Result<PathBuf> {
    let dir = root.join("lan-history");
    directory(&dir, true)?;
    Ok(dir.join(format!("{}.json", hex::encode(peer))))
}

fn histories(root: &Path, peer: &[u8; 16]) -> Result<BTreeMap<String, String>> {
    let file = history_file(root, peer)?;
    if metadata(&file)?.is_none() {
        return Ok(BTreeMap::new());
    }

    Ok(serde_json::from_reader(snapshots::file(&file)?)?)
}

// The receipt is a bit set indexed by the original manifest's sorted world
// names. Never trust a remote path or fingerprint when updating our baseline.
pub(super) fn acknowledge(root: &Path, list: &List, receipt: &[u8]) -> Result<()> {
    let sent = worlds(&list.entries);
    ensure!(receipt.len() == 16 + sent.len().div_ceil(8), "receipt");
    let peer = receipt[..16].try_into()?;
    let mut history = histories(root, &peer)?;

    for (i, (name, entries)) in sent.into_iter().enumerate() {
        if receipt[16 + i / 8] & (1 << (i % 8)) != 0 {
            history.insert(name.into(), fingerprint(&entries)?);
        }
    }

    snapshots::atomic_json(&history_file(root, &peer)?, &history)
}

pub(super) fn worlds(index: &Index) -> BTreeMap<&str, Index> {
    let mut grouped = BTreeMap::<_, Index>::new();
    for (path, blob) in index {
        if let Some((world, relative)) = path.strip_prefix("saves/").and_then(|s| s.split_once('/'))
        {
            grouped
                .entry(world)
                .or_default()
                .insert(relative.to_owned(), blob.clone());
        }
    }

    grouped
}

fn fingerprint(files: &Index) -> Result<String> {
    Ok(snapshots::hash(&serde_json::to_vec(files)?))
}

fn new_copy(name: &str, reserved: &mut BTreeSet<String>) -> String {
    for i in 2.. {
        let candidate = format!("{name} ({i})");
        if reserved.insert(candidate.to_lowercase()) {
            return candidate;
        }
    }

    unreachable!()
}

pub fn inspect(
    root: PathBuf,
    profile: &Profile,
    code: &str,
    progress: &Progress,
) -> Result<Review> {
    progress.check()?;
    let invite = Invite::parse(code)?;
    let (list, id) = Connection::open(&invite)?.list()?;
    ensure!(
        &list.profile == profile,
        tr!("两端 Minecraft 版本、加载器或加载器版本不一致。")
    );
    inspect_list(root, invite, list, id, progress)
}

pub(super) fn inspect_list(
    root: PathBuf,
    invite: Invite,
    list: List,
    id: String,
    progress: &Progress,
) -> Result<Review> {
    progress.check()?;
    let mut guard = Guard::acquire(&root)?;
    let local = inventory(&root, list.scope, &mut guard, progress)?;

    Review::prepare(root, Some((invite, id)), list, local)
}

impl Review {
    fn prepare(
        root: PathBuf,
        sender: Option<(Invite, String)>,
        list: List,
        local: Index,
    ) -> Result<Self> {
        let (receipt, next) = if list.scope == Scope::Content {
            (b"done".to_vec(), BTreeMap::new())
        } else {
            let local_id = identity(&root, list.scope)?;
            ensure!(local_id != list.peer, tr!("请选择其他设备的实例"));
            (local_id.to_vec(), histories(&root, &list.peer)?)
        };

        let mut review = Review {
            root,
            sender,
            list,
            local,
            receipt,
            before: next.clone(),
            next,
            files: vec![],
            skipped: vec![],
            copies: vec![],
            updates: vec![],
            unchanged: 0,
            network: 0,
            resumed: 0,
            worlds: BTreeMap::new(),
        };

        review.plan()?;

        Ok(review)
    }

    fn plan(&mut self) -> Result<()> {
        let installed = self
            .local
            .iter()
            .map(|(path, blob)| (logical(path), blob))
            .collect::<BTreeMap<_, _>>();
        let incoming = worlds(&self.list.entries);
        let current = worlds(&self.local);
        let saves = self.root.join("game/saves");
        let mut reserved = BTreeSet::new();

        if !incoming.is_empty() && directory(&saves, false)? {
            for item in fs::read_dir(&saves)? {
                reserved.insert(item?.file_name().to_string_lossy().to_lowercase());
            }
        }

        let on_disk = reserved.clone();
        reserved.extend(incoming.keys().map(|key| key.to_lowercase()));
        let mut duplicates = BTreeMap::new();
        for (name, files) in &current {
            duplicates.insert(fingerprint(files)?, *name);
        }

        self.receipt
            .resize(self.receipt.len() + incoming.len().div_ceil(8), 0);

        for (i, (name, entries)) in incoming.into_iter().enumerate() {
            let hash = fingerprint(&entries)?;
            let old = current.get(name).map(fingerprint).transpose()?;
            let base = self.next.get(name);
            let exists = on_disk.contains(&name.to_lowercase());

            if old.as_ref() == Some(&hash) {
                self.receipt[16 + i / 8] |= 1 << (i % 8);
                self.unchanged += entries.len();
                self.next.insert(name.into(), hash);
                continue;
            }

            ensure!(
                self.sender.is_some() || !exists || old.is_some(),
                tr!("传输清单包含重名文件")
            );
            if exists
                && (base == Some(&hash)
                    || (self.sender.is_some() && duplicates.contains_key(&hash)))
            {
                self.skipped.push(format!("saves/{name}"));
                continue;
            }

            let dest = if !exists {
                name.to_owned()
            } else if old.is_some() && old.as_ref() == base {
                self.updates.push(name.to_owned());
                name.to_owned()
            } else {
                let dest = new_copy(name, &mut reserved);
                self.copies.push(dest.clone());
                dest
            };

            if name == dest {
                self.receipt[16 + i / 8] |= 1 << (i % 8);
            }

            self.next.insert(dest.clone(), hash);
            self.worlds.insert(name.to_string(), dest);
        }

        let mut available = self
            .local
            .values()
            .map(|b| b.hash.as_str())
            .collect::<BTreeSet<_>>();
        let dir = self.root.join("lan-partials");
        directory(&dir, false)?;

        for (path, blob) in &self.list.entries {
            if let Some(world) = path.strip_prefix("saves/") {
                if !self.worlds.contains_key(world.split('/').next().unwrap()) {
                    continue;
                }
            } else if let Some(local) = installed.get(&logical(path)) {
                if *local == blob {
                    self.unchanged += 1;
                } else {
                    self.skipped.push(path.clone());
                }

                continue;
            }

            self.files.push(path.clone());

            if available.insert(&blob.hash) {
                let saved = if self.sender.is_some() {
                    resume(&dir, blob)?
                } else {
                    0
                };
                self.resumed += saved;
                self.network += blob.size - saved;
            }
        }

        Ok(())
    }

    pub fn profile(&self) -> &Profile {
        &self.list.profile
    }

    pub fn matches(&self, root: &Path, profile: &Profile) -> bool {
        self.root == root && &self.list.profile == profile
    }

    pub fn receive(self, progress: &Progress) -> Result<Outcome> {
        self.receive_with(progress, || Ok(()))
            .map(|(_, outcome)| outcome)
    }

    pub(super) fn receive_with<T>(
        self,
        progress: &Progress,
        finish: impl FnOnce() -> Result<T>,
    ) -> Result<(T, Outcome)> {
        progress.check()?;
        let mut guard = Guard::acquire(&self.root)?;
        ensure!(
            inventory(&self.root, self.list.scope, &mut guard, progress)? == self.local
                && (self.list.scope == Scope::Content
                    || histories(&self.root, &self.list.peer)? == self.before),
            tr!("本地文件在核对后发生了变化，请重新核对。")
        );
        let cache = self.root.join("lan-partials");
        directory(&cache, true)?;
        let mut sources: BTreeMap<_, _> = self
            .local
            .iter()
            .map(|(key, b)| (b.hash.as_str(), self.root.join("game").join(key)))
            .collect();
        let mut missing = vec![];
        let mut partials = vec![];
        let requested = self.files.iter().collect::<BTreeSet<_>>();

        for (i, (name, blob)) in self.list.entries.iter().enumerate() {
            if !requested.contains(name) || sources.contains_key(blob.hash.as_str()) {
                continue;
            }

            let path = cache.join(&blob.hash);
            let saved = resume(&cache, blob)?;

            if saved < blob.size {
                missing.push((i, blob, saved));
            } else if blob.size == 0 && metadata(&path)?.is_none() {
                File::create_new(&path)?;
            }

            sources.insert(&blob.hash, path.clone());
            partials.push(path);
        }

        let (invite, id) = self.sender.as_ref().context("missing LAN sender")?;
        let mut conn = Connection::open(invite)?;
        conn.send(id.as_bytes())?;
        ensure!(conn.read()? == b"ok", tr!("发送端清单已变更，请重新配对。"));

        for batch in missing.chunks(256) {
            let mut packet = Vec::with_capacity(batch.len() * 12);
            for &(i, _, saved) in batch {
                packet.extend_from_slice(&(i as u32).to_be_bytes());
                packet.extend_from_slice(&saved.to_be_bytes());
            }

            conn.send(&packet)?;

            for &(_, blob, offset) in batch {
                progress.check()?;
                let path = &sources[blob.hash.as_str()];
                fetch(&mut conn, path, blob, offset, progress)?;
            }
        }

        progress.check()?;
        conn.send(b"staging")?;
        self.publish(&mut guard, &sources, progress)?;
        drop(guard);

        // A new instance moves the entire directory. Release locks and remove partials first.
        for path in partials {
            let _ = fs::remove_file(path);
        }
        let published = finish()?;

        // Publication is local and already complete even if the peer disconnected.
        let confirmed = conn.send(&self.receipt).is_ok() && matches!(conn.read(), Ok(b"ok"));
        let outcome = Outcome {
            files: self.files.len(),
            received: progress.bytes(),
            confirmed,
            copies: self.copies,
        };

        Ok((published, outcome))
    }

    fn publish(
        &self,
        guard: &mut Guard,
        sources: &BTreeMap<&str, PathBuf>,
        progress: &Progress,
    ) -> Result<()> {
        let game = self.root.join("game");
        directory(&game, true)?;
        let stage = tempfile::Builder::new()
            .prefix(".lan-")
            .tempdir_in(&self.root)?;
        let new = stage.path().join("incoming");
        fs::create_dir(&new)?;
        let mut operations = Vec::new();
        for key in &self.files {
            progress.check()?;
            let blob = &self.list.entries[key];
            let file = new.join(files::archive_path(key)?);
            fs::create_dir_all(file.parent().unwrap())?;
            let mut out = File::create_new(&file)?;
            let src = &sources[blob.hash.as_str()];
            ensure!(
                std::io::copy(&mut snapshots::file(src)?, &mut out)? == blob.size
                    && Blob::inspect(&file)? == *blob,
                tr!("传输文件校验失败，请重新接收。")
            );

            if !key.starts_with("saves/") {
                operations.push((file, game.join(key), false));
            }
        }

        for (name, dest) in &self.worlds {
            let world = new.join("saves").join(name);
            world::is_java_level(&world.join("level.dat"))?;
            let replace = self.updates.contains(name);
            operations.push((world, game.join("saves").join(dest), replace));
        }

        for (_, dest, replace) in &operations {
            directory(dest.parent().unwrap(), true)?;
            ensure!(
                metadata(dest)?.is_some() == *replace,
                tr!("本地文件在核对后发生了变化，请重新核对。")
            );
        }

        if !self.updates.is_empty() {
            let original = worlds(&self.local);
            for name in &self.updates {
                guard.store.save_before_sync(
                    name,
                    &guard.sessions[name],
                    &original[name.as_str()],
                )?;
            }
        }

        progress.check()?;
        let mut undo = vec![];
        let result = (|| -> Result<()> {
            for (i, (src, dest, replace)) in operations.iter().enumerate() {
                if *replace {
                    let prev = stage.path().join(format!("original-{i}"));
                    fs::rename(dest, &prev)?;
                    undo.push((prev, dest.clone()));
                }

                fs::rename(src, dest)?;
                undo.push((dest.clone(), src.clone()));
            }

            if self.list.scope != Scope::Content {
                snapshots::atomic_json(&history_file(&self.root, &self.list.peer)?, &self.next)?;
            }

            Ok(())
        })();

        if let Err(e) = result {
            for (from, to) in undo.into_iter().rev() {
                if fs::rename(from, to).is_err() {
                    bail!(tr_format!(
                        "恢复失败，原存档已保留在 {}",
                        stage.keep().display()
                    ));
                }
            }

            return Err(e);
        }

        Ok(())
    }
}

fn resume(cache: &Path, blob: &Blob) -> Result<u64> {
    let path = cache.join(&blob.hash);
    let Some(meta) = metadata(&path)? else {
        return Ok(0);
    };

    ensure!(meta.is_file(), tr!("传输清单无效"));

    if meta.len() > blob.size || (meta.len() == blob.size && Blob::inspect(&path)? != *blob) {
        return Ok(0);
    }

    Ok(meta.len())
}

fn fetch(
    conn: &mut Connection,
    path: &Path,
    blob: &Blob,
    offset: u64,
    progress: &Progress,
) -> Result<()> {
    let output = File::options()
        .create(true)
        .write(true)
        .truncate(offset == 0)
        .open(path)?;
    ensure!(
        output.metadata()?.len() == offset,
        tr!("本地文件在核对后发生了变化，请重新核对。")
    );
    let mut writer = BufWriter::with_capacity(256 * 1024, output);
    use std::io::Seek;
    writer.seek(std::io::SeekFrom::Start(offset))?;
    let mut remaining = blob.size - offset;
    while remaining > 0 {
        progress.check()?;
        let chunk = conn.read()?;
        ensure!(
            !chunk.is_empty() && chunk.len() as u64 <= remaining,
            tr!("传输清单无效")
        );
        writer.write_all(chunk)?;
        progress.bytes.fetch_add(chunk.len() as u64, Relaxed);
        remaining -= chunk.len() as u64;
    }

    writer.flush()?;
    drop(writer);

    if Blob::inspect(path)? != *blob {
        fs::remove_file(path)?;
        bail!(tr!("传输文件校验失败，请重新接收。"));
    }

    Ok(())
}

#[path = "webdav.rs"]
pub mod webdav;
