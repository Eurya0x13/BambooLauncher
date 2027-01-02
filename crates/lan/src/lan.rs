//! Explicit LAN exports between compatible installations. No launcher settings,
//! account files, arbitrary configuration trees or game executables are shared.
use super::{
    Loader, files,
    snapshots::{self, Blob, directory, metadata},
    world::{self, backup},
};
use anyhow::{Context as _, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{Read, Write},
    net::{Ipv4Addr, SocketAddrV4, TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};

mod create;
mod pairing;
mod receive;
mod wire;
pub use create::{NewReview, inspect_new};
pub use pairing::{addresses, invitation_from_image, invitation_from_luma, qr_png};
pub use receive::{Outcome, Review, inspect, webdav};
pub use wire::{Share, share};

const LIMIT: usize = 100_000;
const MAX_LIST: usize = 24 * 1024 * 1024;
type Index = BTreeMap<String, Blob>;

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Profile {
    pub version: String,
    pub loader: Loader,
    pub build: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Scope {
    Content,
    Worlds,
    Both,
}

#[derive(Serialize, Deserialize)]
struct List {
    peer: [u8; 16],
    profile: Profile,
    scope: Scope,
    entries: Index,
}

#[derive(Clone, Default)]
pub struct Progress {
    stop: Arc<AtomicBool>,
    bytes: Arc<AtomicU64>,
}

impl Progress {
    pub fn cancel(&self) {
        self.stop.store(true, Relaxed);
    }

    pub fn bytes(&self) -> u64 {
        self.bytes.load(Relaxed)
    }

    fn check(&self) -> Result<()> {
        ensure!(!self.stop.load(Relaxed), tr!("传输已取消"));
        Ok(())
    }
}

struct Guard {
    store: backup::Store,
    _mods: File,
    sessions: BTreeMap<String, Option<File>>,
}

impl Guard {
    fn acquire(root: &Path) -> Result<Self> {
        #[cfg(not(target_os = "android"))]
        super::game_directory::check_game_processes(root)?;
        let store = backup::Store::open(root)?;
        let path = root.join("mods.lock");
        metadata(&path)?;
        let mods = File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;
        mods.try_lock().context(tr!("另一个进程正在修改相关数据"))?;

        Ok(Self {
            store,
            _mods: mods,
            sessions: BTreeMap::new(),
        })
    }
}

fn accepted(key: &str, scope: Scope) -> bool {
    if key.len() > 2048
        || key
            .split('/')
            .any(|p| p.starts_with('.') || p.len() > 255 || !files::valid_path_component(p))
    {
        return false;
    }

    let mut parts = key.split('/');
    let (Some(dir), Some(name)) = (parts.next(), parts.next()) else {
        return false;
    };

    if dir == "saves" {
        return scope != Scope::Content
            && parts.next().is_some()
            && !key.ends_with("/session.lock");
    }

    if scope == Scope::Worlds || parts.next().is_some() {
        return false;
    }

    let lower = name.to_ascii_lowercase();
    match dir {
        "mods" => lower.ends_with(".jar") || lower.ends_with(".jar.disabled"),
        "resourcepacks" | "shaderpacks" => lower.ends_with(".zip"),
        _ => false,
    }
}

fn logical(path: &str) -> String {
    let key = path.to_lowercase();
    if key.starts_with("mods/") {
        key.strip_suffix(".disabled").unwrap_or(&key).to_owned()
    } else {
        key
    }
}

fn validate(list: &List) -> Result<()> {
    ensure!(list.entries.len() <= LIMIT, tr!("传输清单过大"));
    let mut seen = BTreeMap::new();
    let mut worlds = BTreeSet::new();
    let mut sum = 0u64;

    for (name, blob) in &list.entries {
        ensure!(
            accepted(name, list.scope) && snapshots::valid_hash(&blob.hash),
            tr!("传输清单无效")
        );
        sum = sum.checked_add(blob.size).context(tr!("传输清单过大"))?;
        ensure!(
            seen.insert(logical(name), name).is_none(),
            tr!("传输清单包含重名文件")
        );

        if let Some(path) = name.strip_prefix("saves/") {
            worlds.insert(path.split('/').next().unwrap());
        }
    }

    let mut names = BTreeSet::new();
    for name in worlds {
        ensure!(
            names.insert(name.to_lowercase())
                && list
                    .entries
                    .contains_key(&format!("saves/{name}/level.dat")),
            tr!("传输清单无效")
        );
    }

    Ok(())
}

// Walk only approved roots, never follow filesystem links. Hold the Java session
// locks while taking hashes and again throughout the actual transfer.
fn inventory(root: &Path, scope: Scope, guard: &mut Guard, progress: &Progress) -> Result<Index> {
    let mut index = Index::new();
    let game = root.join("game");

    if !directory(&game, false)? {
        return Ok(index);
    }

    let mut stack = vec![];
    if scope != Scope::Worlds {
        stack.extend(["mods", "resourcepacks", "shaderpacks"].map(String::from));
    }

    if scope != Scope::Content && directory(&game.join("saves"), false)? {
        for item in fs::read_dir(game.join("saves"))? {
            let item = item?;
            if !item.file_type()?.is_dir() || !world::has_level_file(&item.path()) {
                continue;
            }

            let key = item
                .file_name()
                .into_string()
                .map_err(|_| anyhow::anyhow!(tr!("存档文件夹名无效")))?;

            if key.starts_with('.') {
                continue;
            }

            if !guard.sessions.contains_key(&key) {
                let lock = backup::session_lock(&item.path())?;
                guard.sessions.insert(key.clone(), lock);
            }
            stack.push(format!("saves/{key}"));
        }
    }

    while let Some(folder) = stack.pop() {
        progress.check()?;
        let parent = game.join(&folder);
        if !directory(&parent, false)? {
            continue;
        }

        for item in fs::read_dir(parent)? {
            progress.check()?;
            let item = item?;
            let name = item
                .file_name()
                .into_string()
                .map_err(|_| anyhow::anyhow!(tr!("传输清单无效")))?;
            let key = format!("{folder}/{name}");
            let kind = item.file_type()?;

            if folder.starts_with("saves/") {
                if (name == "session.lock" && folder.matches('/').count() == 1)
                    || name == ".DS_Store"
                {
                    continue;
                }

                ensure!(accepted(&key, scope), tr!("传输清单无效"));

                if kind.is_dir() {
                    stack.push(key);
                    continue;
                }
            } else if !accepted(&key, scope) {
                continue;
            }

            ensure!(kind.is_file(), tr!("备份不支持重定向路径"));
            ensure!(index.len() < LIMIT, tr!("传输清单过大"));
            index.insert(key, Blob::inspect(&item.path())?);
        }
    }

    Ok(index)
}

#[cfg(test)]
#[path = "../../../test/core/minecraft/lan.rs"]
mod tests;
