//! On-demand accounting. Neither scanning nor sweeping opens any game files for writing.
use anyhow::{Context as _, Result, ensure};
#[macro_use]
extern crate bamboo_i18n;
use bamboo_storage::snapshots::{self, Unused};
use bamboo_ui_store::store;
use bamboo_world::world::backup;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

#[derive(Clone, PartialEq, Eq)]
pub struct Roots {
    pub instance: PathBuf,
    pub content: PathBuf,
    pub data: PathBuf,
    pub private: PathBuf,
}

#[derive(Default, Clone, PartialEq, Eq)]
pub struct Sweep {
    pub updates: Vec<(PathBuf, Unused)>,
    pub worlds: Unused,
    pub copies: Copies,
}

impl Sweep {
    pub fn count(&self) -> usize {
        self.worlds.count()
            + self.copies.len()
            + self.updates.iter().map(|(_, u)| u.count()).sum::<usize>()
    }

    pub fn bytes(&self) -> u64 {
        self.worlds.bytes()
            + self.copies.values().map(|v| v.0).sum::<u64>()
            + self.updates.iter().map(|(_, u)| u.bytes()).sum::<u64>()
    }

    pub fn preview(&self) -> Vec<String> {
        let mut lines = vec![tr_format!(
            "将清理 {} 个文件，合计 {}",
            self.count(),
            size(self.bytes())
        )];
        let names = self
            .copies
            .keys()
            .map(|s| ("download-objects", s.as_str()))
            .chain(self.worlds.names().map(|s| ("world-backups", s)))
            .chain(
                self.updates
                    .iter()
                    .flat_map(|(_, u)| u.names().map(|s| ("restore-points", s))),
            );

        for (group, name) in names.take(6) {
            lines.push(format!("{group}/{}…", &name[..12]));
        }

        if self.count() > 6 {
            lines.push(tr_format!("另外 {} 个文件", self.count() - 6));
        }

        lines
    }
}

pub enum Page {
    Working(Option<Box<Report>>),
    Failed(String),
    Ready(Box<Report>),
}

pub struct Report {
    pub roots: Roots,
    pub lines: Vec<(&'static str, u64)>,
    pub plan: Sweep,
    pub cache_busy: bool,
}

pub fn size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KiB", bytes as f64 / 1024.)
    } else if bytes < 1024 * 1024 * 1024 {
        format!("{:.1} MiB", bytes as f64 / 1048576.)
    } else {
        format!("{:.2} GiB", bytes as f64 / 1073741824.)
    }
}

fn measure(path: &Path, skip: &[&str]) -> Result<u64> {
    if !snapshots::directory(path, false)? {
        return Ok(0);
    }

    let mut bytes = 0u64;
    let mut stack = vec![path.to_owned()];

    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            if dir == path && skip.iter().any(|s| entry.file_name() == *s) {
                continue;
            }

            let ty = entry.file_type()?;
            if ty.is_symlink() {
                continue;
            }

            let Some(m) = snapshots::metadata(&entry.path())? else {
                continue;
            };

            if m.is_dir() {
                stack.push(entry.path());
            } else {
                bytes = bytes.saturating_add(m.len());
            }
        }
    }

    Ok(bytes)
}

pub type Copies = BTreeMap<String, (u64, SystemTime)>;

pub struct DownloadCache<'a> {
    pub data: &'a Path,
    pub private: &'a Path,
}

impl DownloadCache<'_> {
    pub fn cache(&self) -> Result<Option<PathBuf>> {
        let root = self.data.join("download-objects");
        if !snapshots::directory(self.data, false)?
            || !snapshots::directory(&root, false)?
            || !snapshots::directory(&root.join("v1"), false)?
        {
            return Ok(None);
        }

        Ok(Some(root.join("v1")))
    }

    pub fn busy(&self) -> Result<bool> {
        // The ticket is created before any part or cache access. Protect even paused jobs.
        let queue = self.private.join("download-queue");

        Ok(snapshots::directory(self.private, false)?
            && snapshots::directory(&queue, false)?
            && fs::read_dir(queue)?.next().is_some())
    }

    pub fn copies(&self, dir: &Path) -> Result<Copies> {
        let mut result = BTreeMap::new();
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };

            if !matches!(name.len(), 40 | 64 | 128) || !name.bytes().all(|b| b.is_ascii_hexdigit())
            {
                continue;
            }

            if let Some(m) = snapshots::metadata(&entry.path())?
                && m.is_file()
            {
                result.insert(name, (m.len(), m.modified()?));
            }
        }

        Ok(result)
    }

    pub fn inspect(&self) -> Result<Option<Copies>> {
        if self.busy()? {
            return Ok(None);
        }

        Ok(Some(match self.cache()? {
            Some(dir) => self.copies(&dir)?,
            None => Copies::new(),
        }))
    }

    pub fn clean(&self, approved: &Copies) -> Result<()> {
        if !approved.is_empty() {
            let dir = self.cache()?.context(tr!("清理清单已变化，请重新扫描。"))?;
            let _guard = store::lock(&dir.join("gc.lock"))?;
            ensure!(
                !self.busy()? && self.copies(&dir)? == *approved,
                tr!("清理清单已变化，请重新扫描。")
            );

            for name in approved.keys() {
                ensure!(!self.busy()?, tr!("有下载任务，已停止清理。"));
                fs::remove_file(dir.join(name))?;
            }
        }

        Ok(())
    }
}

impl Roots {
    pub fn downloads(&self) -> DownloadCache<'_> {
        DownloadCache {
            data: &self.data,
            private: &self.private,
        }
    }

    pub fn scan(self) -> Result<Report> {
        let mut plan = Sweep::default();
        let mut lines = vec![(
            "实例独占文件",
            measure(
                &self.instance,
                &["world-backups", "restore-points", "lan-partials"],
            )?,
        )];
        let mut backups = 0;

        for dir in std::iter::once(&self.instance)
            .chain((self.instance != self.content).then_some(&self.content))
        {
            if dir != &self.instance {
                lines.push((
                    "共享游戏目录",
                    measure(dir, &["world-backups", "restore-points", "lan-partials"])?,
                ));
            }

            backups += measure(&dir.join("restore-points"), &[])?;
            let unused = store::restore::unused(dir, None)?;
            if unused.count() > 0 {
                plan.updates.push((dir.clone(), unused));
            }
        }

        backups += measure(&self.content.join("world-backups"), &[])?;
        plan.worlds = backup::unused(&self.content, None)?;
        lines.push(("存档备份与恢复点", backups));
        lines.push(("全局游戏文件", measure(&self.data.join("minecraft"), &[])?));
        lines.push((
            "未完成下载",
            measure(&self.data.join("download-parts"), &[])?,
        ));
        let partials = measure(&self.content.join("lan-partials"), &[])?;
        if partials != 0 {
            lines.push(("局域网传输断点", partials));
        }

        let downloads = self.downloads();
        let cache_busy = downloads.busy()?;

        if let Some(cache) = downloads.cache()? {
            let copies = downloads.copies(&cache)?;
            lines.push(("下载复用缓存", copies.values().map(|v| v.0).sum()));

            if !cache_busy {
                plan.copies = copies;
            }
        }

        // Reclaimable files are already included in the categories above.
        Ok(Report {
            roots: self,
            lines,
            plan,
            cache_busy,
        })
    }

    pub fn clean(&self, approved: &Sweep) -> Result<()> {
        ensure!(
            self.clone().scan()?.plan == *approved,
            tr!("清理清单已变化，请重新扫描。")
        );
        self.downloads().clean(&approved.copies)?;

        if approved.worlds.count() > 0 {
            backup::unused(&self.content, Some(&approved.worlds))?;
        }

        for (dir, objects) in &approved.updates {
            store::restore::unused(dir, Some(objects))?;
        }

        Ok(())
    }
}

#[cfg(test)]
#[path = "../../../test/ui/desktop/storage.rs"]
mod tests;
