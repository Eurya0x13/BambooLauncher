use super::*;
use crate::design_system::{StatusTone, loading_indicator, status};
use crate::minecraft::world::backup::{self, Action, Catalog, Kind};
use bamboo_ui_widgets::settings::{Section, Select, SettingRow};
use gpui_kit::prelude::FluentBuilder as _;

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
        if self.detail.content.backups.is_none() {
            self.move_detail_page(SPACE_S3, window, cx);
        }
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
                            // A private save added by Restore a copy also needs a picker entry.
                            if view.route == super::super::Route::Detail(id) {
                                view.sync_content_worlds(id, window, cx);
                            }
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
        mut page: PageScaffold,
        instance: &Instance,
        state: &Page,
        cx: &Context<Self>,
    ) -> PageScaffold {
        let id = instance.id;
        let busy = self.instance_busy(id);
        let stage = self.appearance.compact;
        if stage {
            let back =
                Button::icon_only("close-world-backups", tr!("世界存档"), IconName::ArrowLeft)
                    .variant(ButtonVariant::Tonal)
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.dismiss_world_backups(window, cx);
                    }));
            let total = match state {
                Page::Ready(catalog, _) => Some(tr_format!("{} 个", catalog.backups.len())),
                _ => None,
            };
            let heading = Self::installed_heading(back, tr!("备份管理"), total, cx);
            page = page.headerless().body_header(Some(heading));
        } else {
            page.subpage(
                tr!("备份管理"),
                Button::back("close-world-backups", tr!("世界存档")).on_click(cx.listener(
                    |view, _, window, cx| {
                        view.dismiss_world_backups(window, cx);
                    },
                )),
            );
        }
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
        let retention = |count: usize| {
            if count == 0 {
                if self.appearance.compact {
                    tr!("关闭").to_owned()
                } else {
                    tr!("未启用").to_owned()
                }
            } else {
                tr_format!("保留 {} 份", count)
            }
        };
        let title = tr!("退出游戏后自动备份");
        let hint = tr!("正常退出后仅备份有变动的世界。每个世界单独保留，关闭后保留已有备份。");
        let counts = [0usize, 3, 5, 10, 20];
        let settings = {
            let selected = catalog.automatic;
            let select = Select::picker(
                None,
                "backup-limit",
                title,
                retention(selected).into(),
                counts.map(|n| Choice::new(n, retention(n))),
                selected,
                cx.listener(move |view, n, window, cx| {
                    if *n != selected {
                        view.set_retention(id, *n, window, cx);
                    }
                }),
            )
            .disabled(busy);
            if !stage {
                page = page.title_count(catalog.backups.len());
            }
            Section::on(palette(cx).inset_surface())
                .child(SettingRow::control(title, hint, select, cx))
                .build()
        };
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
                let restore = backup.id.clone();
                let replace = backup.id.clone();
                let delete = backup.id.clone();
                let export = backup.id.clone();
                let content = instance.content_directory().map(ToOwned::to_owned);
                let current = instance
                    .worlds
                    .iter()
                    .find(|w| w.record.folder == backup.folder);
                let name = current.map_or_else(
                    || backup.folder.clone(),
                    |w| world_label(&w.record.name, &backup.folder),
                );
                let title = format!("{name} - {stamp}");
                let button = |key: &'static str, label: &'static str| {
                    let button = match key {
                        "delete-backup" => Button::icon_only((key, i), label, IconName::Trash),
                        "replace-world" => Button::icon_only((key, i), label, IconName::RotateCcw)
                            .variant(ButtonVariant::Tonal),
                        "export-world" if stage => {
                            Button::icon_only((key, i), label, IconName::Download)
                                .variant(ButtonVariant::Tonal)
                        }
                        "export-world" => Button::labeled_icon((key, i), label, IconName::Download)
                            .variant(ButtonVariant::Tonal),
                        // The label alone leaves room for the other actions on one line.
                        _ if stage => Button::new((key, i), label)
                            .tile()
                            .padding(SPACE_S2, SPACE_S0),
                        _ => Button::labeled_icon((key, i), label, IconName::ArchiveRestore),
                    };
                    button.state(ButtonState::disabled_if(busy))
                };
                let details = format!(
                    "{stamp} · {} · {}",
                    tr_format!("共 {} 个文件", backup.files),
                    bamboo_ui_storage::size(backup.bytes)
                );
                // Keep the record readable and let its actions wrap as one group.
                let info = column()
                    .gap(ui_length(SPACE_S1))
                    .flex_grow(1.)
                    .w(gpui_kit::relative(0.5))
                    .child(
                        row()
                            .min_w_0()
                            .gap(ui_length(SPACE_S2))
                            .child(
                                TEXT_SETTINGS_BODY
                                    .apply(div().min_w_0().truncate().child(name.clone())),
                            )
                            .child(
                                bamboo_ui_widgets::staging::chip(cx)
                                    .flex_none()
                                    .text_color(palette(cx).text_muted)
                                    .child(kind),
                            ),
                    )
                    .child(TEXT_SETTINGS_SUPPORTING.apply(muted(details, cx)));
                let actions = row()
                    .max_w_full()
                    .flex_none()
                    .flex_wrap()
                    .gap(ui_length(SPACE_S2))
                    .child(
                        button("restore-copy", tr!("恢复为副本"))
                            .variant(if stage {
                                ButtonVariant::Outline
                            } else {
                                ButtonVariant::Primary
                            })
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
                    .children(current.is_some().then(|| {
                        button("replace-world", tr!("覆盖原存档")).on_click(cx.listener(
                            move |view, _, window, cx| {
                                let key = replace.clone();
                                view.confirm(
                                    tr!("覆盖原存档"),
                                    tr_format!("先备份当前存档「{}」，再用所选备份替换。", name),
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
                                    tr_format!("永久删除备份「{}」？原存档不会被删除。", title),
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
                    );

                row()
                    .w_full()
                    .min_w_0()
                    .flex_wrap()
                    .gap(ui_length(SPACE_S2))
                    .py(ui_length(SPACE_S3))
                    .child(info)
                    .child(actions)
            });

        page.body(
            column()
                .gap(ui_length(SPACE_S3))
                .child(settings)
                .children(
                    catalog
                        .backups
                        .is_empty()
                        .then(|| empty(tr!("暂无存档备份。"), cx)),
                )
                .when(!catalog.backups.is_empty(), |body| {
                    body.child(
                        Section::on(palette(cx).inset_surface())
                            .children(rows)
                            .build(),
                    )
                })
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

    fn set_retention(
        &mut self,
        id: ItemId,
        count: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(Page::Ready(catalog, _)) = &self.detail.content.backups else {
            return;
        };
        let remove = excess_automatic(catalog, count);
        if remove == 0 {
            self.run_backup(id, Action::SetAutomatic(count), window, cx);
            return;
        }
        self.confirm(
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
            move |view, window, cx| view.run_backup(id, Action::SetAutomatic(count), window, cx),
        );
    }

    pub(in crate::desktop::instances) fn dismiss_world_backups(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.detail.content.backups.is_none() {
            return false;
        }

        self.detail.content.backups = None;
        self.move_detail_page(-SPACE_S3, window, cx);
        reset_scroll(&self.detail.scroll);
        cx.notify();
        true
    }
}

fn excess_automatic(catalog: &Catalog, keep: usize) -> usize {
    if keep == 0 {
        return 0;
    }
    let mut counts = std::collections::HashMap::new();
    let mut remove = 0;
    for entry in &catalog.backups {
        if entry.kind == Kind::Automatic {
            let count = counts.entry(&entry.folder).or_insert(0usize);
            *count += 1;
            remove += usize::from(*count > keep);
        }
    }
    remove
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retention_only_trims_automatic_saves_per_world() {
        let mut catalog = Catalog::default();
        for (folder, kind) in [
            ("one", Kind::Automatic),
            ("two", Kind::Automatic),
            ("one", Kind::Manual),
            ("two", Kind::BeforeOverwrite),
            ("one", Kind::Automatic),
        ] {
            catalog.backups.push(backup::Backup {
                id: String::new(),
                folder: folder.into(),
                created: 0,
                bytes: 0,
                files: 0,
                kind,
            });
        }
        assert_eq!(excess_automatic(&catalog, 0), 0);
        assert_eq!(excess_automatic(&catalog, 1), 1);
        assert_eq!(excess_automatic(&catalog, 2), 0);
    }
}
