//! On-demand accounting. Neither scanning nor sweeping opens any game files for writing.
use super::*;
use crate::{
    design_system::loading_indicator,
    minecraft::{
        self,
        snapshots::{self, Unused},
        world::backup,
    },
};
use anyhow::{Context as _, Result, ensure};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

#[derive(Clone, PartialEq, Eq)]
struct Roots {
    instance: PathBuf,
    content: PathBuf,
    data: PathBuf,
    private: PathBuf,
}

#[derive(Default, Clone, PartialEq, Eq)]
struct Sweep {
    updates: Vec<(PathBuf, Unused)>,
    worlds: Unused,
    copies: Copies,
}

impl Sweep {
    fn count(&self) -> usize {
        self.worlds.count()
            + self.copies.len()
            + self.updates.iter().map(|(_, u)| u.count()).sum::<usize>()
    }

    fn bytes(&self) -> u64 {
        self.worlds.bytes()
            + self.copies.values().map(|v| v.0).sum::<u64>()
            + self.updates.iter().map(|(_, u)| u.bytes()).sum::<u64>()
    }

    fn preview(&self) -> Vec<String> {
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

pub(super) enum Page {
    Working,
    Failed(String),
    Ready(Box<Report>),
}

pub(super) struct Report {
    roots: Roots,
    lines: Vec<(&'static str, u64)>,
    plan: Sweep,
    cache_busy: bool,
}

pub(in crate::desktop) fn size(bytes: u64) -> String {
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

pub(in crate::desktop) type Copies = BTreeMap<String, (u64, SystemTime)>;

pub(in crate::desktop) struct DownloadCache<'a> {
    pub data: &'a Path,
    pub private: &'a Path,
}

impl DownloadCache<'_> {
    pub(super) fn cache(&self) -> Result<Option<PathBuf>> {
        let root = self.data.join("download-objects");
        if !snapshots::directory(self.data, false)?
            || !snapshots::directory(&root, false)?
            || !snapshots::directory(&root.join("v1"), false)?
        {
            return Ok(None);
        }

        Ok(Some(root.join("v1")))
    }

    fn busy(&self) -> Result<bool> {
        // The ticket is created before any part or cache access. Protect even paused jobs.
        let queue = self.private.join("download-queue");

        Ok(snapshots::directory(self.private, false)?
            && snapshots::directory(&queue, false)?
            && fs::read_dir(queue)?.next().is_some())
    }

    fn copies(&self, dir: &Path) -> Result<Copies> {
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

    pub(in crate::desktop) fn inspect(&self) -> Result<Option<Copies>> {
        if self.busy()? {
            return Ok(None);
        }

        Ok(Some(match self.cache()? {
            Some(dir) => self.copies(&dir)?,
            None => Copies::new(),
        }))
    }

    pub(in crate::desktop) fn clean(&self, approved: &Copies) -> Result<()> {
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
    fn downloads(&self) -> DownloadCache<'_> {
        DownloadCache {
            data: &self.data,
            private: &self.private,
        }
    }

    fn scan(self) -> Result<Report> {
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

    fn clean(&self, approved: &Sweep) -> Result<()> {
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

impl AppShell {
    pub(super) fn load_tool_storage(&mut self, id: ItemId, cx: &mut Context<Self>) {
        if self.detail.storage.is_none() {
            self.inspect_storage(id, None, cx);
        }
    }

    fn inspect_storage(
        &mut self,
        id: ItemId,
        approval: Option<(Roots, Sweep)>,
        cx: &mut Context<Self>,
    ) {
        if self.instance_busy(id) || self.detail.instance != Some(id) {
            return;
        }

        let Some(item) = self.library.instance(id) else {
            return;
        };

        let (Some(instance), Some(content)) = (
            item.directory.clone(),
            item.content_directory().map(ToOwned::to_owned),
        ) else {
            return;
        };

        let cleaning = approval.is_some();

        self.detail.storage = Some(Page::Working);
        self.repairing.insert(content.clone());
        cx.notify();
        let physical = content.clone();
        let work = cx.background_executor().spawn(async move {
            let roots = Roots {
                instance,
                content: physical,
                data: minecraft::data_dir()?,
                private: minecraft::private_data_dir()?,
            };

            if let Some((before, plan)) = approval {
                ensure!(roots == before, tr!("清理清单已变化，请重新扫描。"));
                roots.clean(&plan)?;
            }

            roots.scan()
        });
        cx.spawn(async move |view, cx| {
            let result = work.await;
            let _ = view.update(cx, |view, cx| {
                view.repairing.remove(&content);
                let page = match result {
                    Ok(report) => {
                        if cleaning {
                            view.notify_success(tr!("已清理所选缓存"), cx);
                        }

                        Page::Ready(Box::new(report))
                    }
                    Err(error) => {
                        if cleaning {
                            view.notify_error(error.to_string(), cx);
                        }

                        Page::Failed(error.to_string())
                    }
                };

                if view.detail.instance == Some(id)
                    && matches!(view.detail.storage, Some(Page::Working))
                {
                    view.detail.storage = Some(page);
                }

                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn storage_refresh(&self, id: ItemId, cx: &Context<Self>) -> Button {
        Button::icon_only("analyze-storage", tr!("重新扫描"), IconName::RefreshCw)
            .variant(ButtonVariant::Ghost)
            .state(ButtonState::disabled_if(
                self.instance_busy(id) || matches!(self.detail.storage, Some(Page::Working)),
            ))
            .on_click(cx.listener(move |view, _, _, cx| view.inspect_storage(id, None, cx)))
    }

    pub(super) fn storage_panel(&self, id: ItemId, cx: &Context<Self>) -> Div {
        let busy = self.instance_busy(id);
        let colors = palette(cx);
        let mut panel = column().gap(SPACE_S2);

        match &self.detail.storage {
            None => panel.child(muted(tr!("此实例正在安装或运行。"), cx)),
            Some(Page::Working) => panel.child(loading_indicator(
                "measure-instance",
                tr!("正在检查存储空间"),
                cx,
            )),
            Some(Page::Failed(message)) => {
                panel.child(TEXT_CAPTION.apply(muted(message.clone(), cx)))
            }
            Some(Page::Ready(report)) => {
                let total = report
                    .lines
                    .iter()
                    .fold(0u64, |sum, (_, bytes)| sum.saturating_add(*bytes));
                panel = panel
                    .child(TEXT_LABEL.apply(div().child(tr_format!("文件合计 {}", size(total)))));
                let tones = [
                    colors.accent,
                    colors.memory_used,
                    colors.memory_allocated,
                    colors.warning,
                    colors.info,
                    colors.text_muted,
                    colors.success,
                ];

                if total > 0 {
                    panel = panel.child(
                        row()
                            .gap_0()
                            .h(LINEAR_TRACK_HEIGHT)
                            .overflow_hidden()
                            .children(
                                report
                                    .lines
                                    .iter()
                                    .enumerate()
                                    .filter(|(_, (_, bytes))| *bytes > 0)
                                    .map(|(index, (_, bytes))| {
                                        div()
                                            .h_full()
                                            .w(relative(*bytes as f32 / total as f32))
                                            .bg(tones[index % tones.len()])
                                    }),
                            ),
                    );
                }

                for (index, &(label, bytes)) in report.lines.iter().enumerate() {
                    panel = panel.child(
                        row()
                            .gap(SPACE_S2)
                            .child(div().size(SPACE_S2).bg(tones[index % tones.len()]))
                            .child(div().flex_1().child(field_row(tr!(label), size(bytes), cx))),
                    );
                }

                panel = panel.child(field_row(tr!("可清理缓存"), size(report.plan.bytes()), cx));
                panel = panel.child(TEXT_CAPTION.apply(muted(
                    tr!("按文件大小统计，共享内容无需重复计算。清理仅移除无引用备份对象和可重新下载的缓存副本。"),
                    cx,
                )));

                if report.cache_busy {
                    panel = panel.child(
                        TEXT_CAPTION
                            .apply(muted(tr!("尚有下载任务，已保留全部下载缓存和断点。"), cx)),
                    );
                }

                if report.plan.count() > 0 {
                    panel = panel.child(row().justify_end().child(
                        Button::new("storage-review", tr!("预览清理"))
                            .tile()
                            .variant(ButtonVariant::Outline)
                            .state(ButtonState::disabled_if(busy))
                            .on_click(cx.listener(move |view, _, window, cx| {
                                let Some(Page::Ready(report)) = &view.detail.storage else {
                                    return;
                                };

                                let approved = (report.roots.clone(), report.plan.clone());
                                view.confirm(
                                    tr!("清理缓存"),
                                    tr!("清理后重新下载相同内容可能需要联网。不会删除游戏文件、存档、备份记录或未完成的下载。").into(),
                                    approved.1.preview(),
                                    tr!("清理缓存"),
                                    ButtonVariant::Danger,
                                    window,
                                    cx,
                                    move |view, _, cx| view.inspect_storage(id, Some(approved), cx),
                                );
                            })),
                    ));
                }

                panel
            }
        }
    }
}

#[cfg(test)]
#[path = "../../../../test/ui/desktop/storage.rs"]
mod tests;
