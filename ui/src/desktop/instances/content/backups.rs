use super::*;
use crate::design_system::{StatusTone, loading_indicator, status};
use crate::minecraft::world::backup::{self, Action, Catalog, Kind};

pub(super) enum Page {
    Pending(&'static str),
    Ready(Catalog, usize),
    Error(String),
}
const PAGE: usize = 20;

impl AppShell {
    pub(in crate::desktop) fn backup_after_exit(&mut self, id: ItemId, cx: &mut Context<Self>) {
        let Some(content) = self
            .library
            .instance(id)
            .and_then(Instance::content_directory)
            .map(ToOwned::to_owned)
        else {
            return;
        };

        if !self.repairing.insert(content.clone()) {
            return;
        }

        let path = content.clone();
        let save = cx
            .background_executor()
            .spawn(async move { backup::automatic(&path) });
        cx.spawn(async move |view, cx| {
            let result = save.await;
            let _ = view.update(cx, |view, cx| {
                view.repairing.remove(&content);

                // Health inspection needs the same game directory lock as backup.
                view.refresh_launch_health(id, cx);

                match result {
                    Ok(0) => (),
                    Ok(n) => {
                        if view.detail.instance == Some(id) {
                            view.detail.content.backups = None
                        }

                        view.notify_success(tr_format!("已自动备份 {} 个存档", n), cx)
                    }
                    Err(e) => view.notify_error(tr_format!("存档自动备份失败 - {e:#}", e = e), cx),
                }

                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::desktop::instances) fn run_backup(
        &mut self,
        id: ItemId,
        action: Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.instance_busy(id) {
            return;
        }

        let Some(content) = self
            .library
            .instance(id)
            .and_then(Instance::content_directory)
            .map(ToOwned::to_owned)
        else {
            return;
        };

        let (label, success) = match &action {
            Action::List => (tr!("读取备份记录"), None),
            Action::Save(_) => (tr!("正在备份存档"), Some(tr!("已备份存档"))),
            Action::SetAutomatic(_) => (tr!("更新保留策略"), Some(tr!("已保存自动备份设置"))),
            Action::Restore { .. } => (tr!("校验并恢复存档"), None),
            Action::Delete(_) => (tr!("正在删除备份"), Some(tr!("已删除备份"))),
        };
        self.repairing.insert(content.clone());
        self.detail.content.backups = Some(Page::Pending(label));
        reset_scroll(&self.detail.scroll);
        cx.notify();
        let path = content.clone();
        let work = cx
            .background_executor()
            .spawn(async move { backup::perform(&path, action) });
        cx.spawn_in(window, async move |view, cx| {
            let result = work.await;
            let _ = view.update_in(cx, |view, window, cx| {
                view.repairing.remove(&content);
                let page = match result {
                    Ok((catalog, restored)) => {
                        if let Some(name) = restored {
                            store::reload_instance_contents(&mut view.library, id);
                            view.sync_shared_content(id, window, cx);
                            view.notify_success(tr_format!("已恢复存档「{}」", name), cx);
                        } else if let Some(text) = success {
                            view.notify_success(text, cx);
                        }

                        Page::Ready(catalog, PAGE)
                    }
                    Err(e) => {
                        view.notify_error(format!("{e:#}"), cx);
                        Page::Error(format!("{e:#}"))
                    }
                };

                if view.detail.instance == Some(id)
                    && matches!(view.detail.content.backups, Some(Page::Pending(_)))
                {
                    view.detail.content.backups = Some(page);
                }

                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn world_backups(
        &self,
        page: PageScaffold,
        instance: &Instance,
        state: &Page,
        cx: &Context<Self>,
    ) -> PageScaffold {
        let id = instance.id;
        let busy = self.instance_busy(id);
        let header = row()
            .gap(SPACE_S3)
            .child(
                Button::back("close-world-backups", tr!("返回存档"))
                    .size(ControlSize::Small)
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.detail.content.backups = None;
                        reset_scroll(&view.detail.scroll);
                        cx.notify();
                    })),
            )
            .child(TEXT_H3.apply(div().child(tr!("备份管理"))));
        let page = page.body_header(Some(header));
        let (catalog, visible) = match state {
            Page::Pending(text) => {
                return page.body(loading_indicator("world-backup-pending", *text, cx));
            }
            Page::Error(e) => {
                return page.body(
                    column()
                        .child(status(e.clone(), StatusTone::Danger, cx))
                        .child(
                            Button::new("retry-backup-list", tr!("重试"))
                                .tile()
                                .on_click(cx.listener(move |view, _, window, cx| {
                                    view.run_backup(id, Action::List, window, cx)
                                })),
                        ),
                );
            }
            Page::Ready(data, count) => (data, *count),
        };
        let options =
            row()
                .gap(SPACE_S2)
                .flex_wrap()
                .children([0usize, 3, 5, 10, 20].into_iter().map(|count| {
                    Button::new(
                        ("backup-count", count),
                        if count == 0 {
                            tr!("关闭").into()
                        } else {
                            tr_format!("保留 {} 份", count)
                        },
                    )
                    .tile()
                    .size(ControlSize::Small)
                    .variant(ButtonVariant::Secondary)
                    .selected(catalog.automatic == count)
                    .state(ButtonState::disabled_if(busy))
                    .on_click(cx.listener(move |view, _, window, cx| {
                        if count > 0
                            && let Some(Page::Ready(data, _)) = &view.detail.content.backups
                        {
                            let mut per_world = std::collections::HashMap::new();
                            let mut remove = 0;

                            for b in &data.backups {
                                if b.kind == Kind::Automatic {
                                    let n = per_world.entry(&b.folder).or_insert(0usize);
                                    *n += 1;

                                    if *n > count {
                                        remove += 1
                                    }
                                }
                            }

                            if remove > 0 {
                                view.confirm(
                                tr!("更新保留策略"),
                                tr_format!(
                                    "将清理 {} 份较早的自动备份，手动备份和覆盖前备份不受影响。",
                                    remove
                                ),
                                Vec::new(),
                                tr!("确认修改"),
                                ButtonVariant::Warning,
                                window,
                                cx,
                                move |view, window, cx| {
                                    view.run_backup(id, Action::SetAutomatic(count), window, cx)
                                },
                            );
                                return;
                            }
                        }

                        view.run_backup(id, Action::SetAutomatic(count), window, cx);
                    }))
                }));
        let settings = self
            .workspace_panel(cx)
            .gap(SPACE_S2)
            .child(TEXT_LABEL.apply(div().child(tr!("退出游戏后自动备份"))))
            .child(muted(
                tr!("正常退出后仅备份有变动的世界。每个世界单独保留，关闭后保留已有备份。"),
                cx,
            ))
            .child(options);
        let rows = catalog
            .backups
            .iter()
            .take(visible)
            .enumerate()
            .map(|(i, backup)| {
                let stamp = chrono::DateTime::from_timestamp_millis(backup.created)
                    .map(|date| {
                        date.with_timezone(&chrono::Local)
                            .format("%Y-%m-%d %H:%M:%S")
                            .to_string()
                    })
                    .unwrap_or_default();
                let kind = match backup.kind {
                    Kind::Manual => tr!("手动备份"),
                    Kind::Automatic => tr!("自动备份"),
                    Kind::BeforeOverwrite => tr!("覆盖前备份"),
                };
                let summary = tr_format!(
                    "{} - {} - {} 个文件 - {:.1} MiB",
                    stamp,
                    kind,
                    backup.files,
                    backup.bytes as f64 / 1048576.0
                );
                let restore = backup.id.clone();
                let replace = backup.id.clone();
                let delete = backup.id.clone();
                let export = backup.id.clone();
                let name = backup.folder.clone();
                let title = format!("{} - {stamp}", backup.folder);
                let content = instance.content_directory().map(ToOwned::to_owned);
                let available = instance.worlds.iter().any(|w| w.record.folder == name);
                let button = |key: &'static str, label: &'static str| {
                    Button::new((key, i), label)
                        .tile()
                        .size(ControlSize::Small)
                        .variant(ButtonVariant::Outline)
                        .state(ButtonState::disabled_if(busy))
                };

                self.workspace_panel(cx)
                    .gap(SPACE_S2)
                    .child(TEXT_LABEL.apply(div().child(backup.folder.clone())))
                    .child(TEXT_CAPTION.apply(muted(summary, cx)))
                    .child(
                        row()
                            .flex_wrap()
                            .gap(SPACE_S2)
                            .child(
                                button("restore-copy", tr!("恢复为副本"))
                                    .variant(ButtonVariant::Primary)
                                    .on_click(cx.listener(move |view, _, window, cx| {
                                        view.run_backup(
                                            id,
                                            Action::Restore {
                                                id: restore.clone(),
                                                replace: false,
                                            },
                                            window,
                                            cx,
                                        )
                                    })),
                            )
                            .child(
                                button("export-world", tr!("导出 ZIP"))
                                    .state(ButtonState::disabled_if(busy || self.archive_exporting))
                                    .on_click(cx.listener(move |view, _, window, cx| {
                                        let Some(path) = content.clone() else { return };

                                        let key = export.clone();
                                        view.export_archive(window, cx, move |folder| {
                                            backup::export(&path, &key, folder)
                                        });
                                    })),
                            )
                            .children(available.then(|| {
                                button("replace-world", tr!("覆盖原存档")).on_click(cx.listener(
                                    move |view, _, window, cx| {
                                        let key = replace.clone();
                                        view.confirm(
                                            tr!("覆盖原存档"),
                                            tr_format!(
                                                "先备份当前存档「{}」，再用所选备份替换。",
                                                name
                                            ),
                                            Vec::new(),
                                            tr!("确认覆盖"),
                                            ButtonVariant::Warning,
                                            window,
                                            cx,
                                            move |view, window, cx| {
                                                view.run_backup(
                                                    id,
                                                    Action::Restore {
                                                        id: key,
                                                        replace: true,
                                                    },
                                                    window,
                                                    cx,
                                                )
                                            },
                                        );
                                    },
                                ))
                            }))
                            .child(
                                button("delete-backup", tr!("删除备份"))
                                    .variant(ButtonVariant::DangerOutline)
                                    .on_click(cx.listener(move |view, _, window, cx| {
                                        let key = delete.clone();
                                        view.confirm(
                                            tr!("删除备份"),
                                            tr_format!(
                                                "永久删除备份「{}」？原存档不会被删除。",
                                                title
                                            ),
                                            Vec::new(),
                                            tr!("删除备份"),
                                            ButtonVariant::Danger,
                                            window,
                                            cx,
                                            move |view, window, cx| {
                                                view.run_backup(id, Action::Delete(key), window, cx)
                                            },
                                        );
                                    })),
                            ),
                    )
            });

        page.body(
            column()
                .gap(SPACE_S3)
                .child(settings)
                .children(
                    catalog
                        .backups
                        .is_empty()
                        .then(|| empty(tr!("暂无存档备份。"), cx)),
                )
                .children(rows)
                .children((catalog.backups.len() > visible).then(|| {
                    Button::new("more-backups", tr!("加载更多"))
                        .tile()
                        .on_click(cx.listener(|view, _, _, cx| {
                            if let Some(Page::Ready(_, count)) = &mut view.detail.content.backups {
                                *count += PAGE;
                                cx.notify();
                            }
                        }))
                })),
        )
    }

    pub(in crate::desktop::instances) fn dismiss_world_backups(
        &mut self,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.detail.content.backups.is_none() {
            return false;
        }

        self.detail.content.backups = None;
        reset_scroll(&self.detail.scroll);
        cx.notify();
        true
    }
}
