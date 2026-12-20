use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::BufReader,
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;

use super::{Loader, manifest::safe_name};

pub const REFRESH_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);
const DAY: u64 = 24 * 60 * 60;
const RECENT_VERSIONS: usize = 24;
const HISTORY_BATCH: usize = 8;
const CACHE_LIMIT: u64 = 1024 * 1024;

#[derive(Clone, Copy)]
pub enum Source {
    Modrinth,
    CurseForge,
    CurseForgePreview,
}

#[derive(Clone, Copy)]
pub struct Scope {
    pub source: Source,
    pub loader: Option<Loader>,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(transparent)]
pub struct Index(BTreeMap<String, Entry>);

#[derive(Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
struct Entry {
    available: bool,
    checked_at: u64,
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

impl Scope {
    fn path(self) -> Result<PathBuf> {
        let source = match self.source {
            Source::Modrinth => "modrinth",
            Source::CurseForge => "curseforge",
            Source::CurseForgePreview => "curseforge-preview",
        };
        let loader = match self.loader {
            None => "all",
            Some(Loader::Vanilla) => "vanilla",
            Some(Loader::Fabric) => "fabric",
            Some(Loader::Forge) => "forge",
            Some(Loader::NeoForge) => "neoforge",
            Some(Loader::Quilt) => "quilt",
            Some(Loader::OptiFine) => "optifine",
            Some(Loader::LiteLoader) => "liteloader",
        };

        Ok(super::data_dir()?
            .join("cache/pack-games-v1")
            .join(format!("{source}-{loader}.json")))
    }

    pub fn read(self) -> Index {
        self.path()
            .map_or_else(|_| Index::default(), |path| read(&path))
    }

    pub fn commit(self, mut cached: Index, checked: &[(String, bool)], checked_at: u64) -> Index {
        if checked.is_empty() {
            return cached;
        }

        let mut apply = |index: &mut Index| index.apply_check(checked, checked_at);
        match self.path().and_then(|path| update(&path, &mut apply)) {
            Ok(current) => current,
            Err(_) => {
                apply(&mut cached);
                cached
            }
        }
    }

    pub fn observe(self, games: &[String]) {
        if games.is_empty() {
            return;
        }

        let observed_at = now();
        let _ = self.path().and_then(|path| {
            update(&path, |index| {
                let mut changed = false;
                for game in games.iter().filter(|game| valid_version(game)) {
                    if index.0.get(game).is_none_or(|entry| !entry.available) {
                        index.0.insert(
                            game.clone(),
                            Entry {
                                available: true,
                                checked_at: observed_at,
                            },
                        );
                        changed = true;
                    }
                }

                changed
            })
        });
    }
}

impl Index {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn supported(&self) -> impl Iterator<Item = &str> {
        self.0
            .iter()
            .filter_map(|(version, entry)| entry.available.then_some(version.as_str()))
    }

    pub fn pending(&self, catalog: &[String], at: u64) -> Vec<String> {
        let mut pending = Vec::new();
        let mut history = Vec::new();

        for (position, game) in catalog.iter().enumerate() {
            if !valid_version(game) {
                continue;
            }

            let Some(entry) = self.0.get(game) else {
                pending.push(game.clone());
                continue;
            };

            let age = at.saturating_sub(entry.checked_at);

            if position < RECENT_VERSIONS && !entry.available && age >= DAY {
                pending.push(game.clone());
            } else if age >= 30 * DAY {
                history.push((entry.checked_at, game));
            }
        }

        history.sort_unstable();
        pending.extend(
            history
                .into_iter()
                .take(HISTORY_BATCH)
                .map(|(_, game)| game.clone()),
        );
        pending
    }

    fn apply_check(&mut self, checked: &[(String, bool)], checked_at: u64) -> bool {
        let mut changed = false;
        for (game, available) in checked.iter().filter(|(game, _)| valid_version(game)) {
            let newer = Entry {
                available: *available,
                checked_at,
            };

            if self.0.get(game).is_some_and(|old| {
                *old == newer
                    || old.checked_at > checked_at
                    || (old.checked_at == checked_at && old.available)
            }) {
                continue;
            }

            self.0.insert(game.clone(), newer);
            changed = true;
        }

        changed
    }
}

fn valid_version(game: &str) -> bool {
    game.len() <= 96 && safe_name(game).is_ok()
}

fn read(path: &Path) -> Index {
    let loaded = (|| -> Result<Index> {
        let file = File::open(path)?;
        ensure!(file.metadata()?.len() <= CACHE_LIMIT, "整合包版本缓存过大");
        let mut index: Index = serde_json::from_reader(BufReader::new(file))?;
        index.0.retain(|game, _| valid_version(game));

        Ok(index)
    })();
    loaded.unwrap_or_default()
}

fn update(path: &Path, change: impl FnOnce(&mut Index) -> bool) -> Result<Index> {
    let directory = path.parent().expect("version cache directory");
    fs::create_dir_all(directory)?;
    let lock = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(path.with_extension("lock"))?;
    lock.lock()?;
    let mut index = read(path);
    if change(&mut index) {
        let mut temporary = NamedTempFile::new_in(directory)?;
        serde_json::to_writer(&mut temporary, &index)?;
        temporary.persist(path)?;
    }

    Ok(index)
}

#[cfg(test)]
#[path = "../../../../test/core/minecraft/pack_games.rs"]
mod tests;
