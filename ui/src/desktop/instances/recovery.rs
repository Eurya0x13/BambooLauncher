use super::*;
use crate::desktop::store::restore::{self, Operation, Summary};
use bamboo_ui_widgets::{
    feedback::{EmptyLayout, EmptyState},
    settings::Section,
};
use std::path::PathBuf;

pub(super) enum Page {
    Working,
    Refreshing(Vec<Summary>, Option<usize>),
    Loaded(Vec<Summary>, Option<usize>),
    Failed(String),
}

struct Action {
    dir: PathBuf,
    key: String,
    delete: bool,
}

impl AppShell {
    pub(super) fn load_recovery(
        &mut self,
        id: ItemId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.restore_points(id, None, window, cx);
    }

    pub(super) fn recovery_refresh(&self, id: ItemId, cx: &Context<Self>) -> Button {
        let working = matches!(
            self.detail.recovery,
            Some(Page::Working | Page::Refreshing(..))
        );
        Button::icon_only("refresh-recovery", tr!("刷新"), IconName::RefreshCw)
            .variant(ButtonVariant::Ghost)
            .state(if working {
                ButtonState::Loading
            } else {
                ButtonState::disabled_if(self.instance_busy(id))
            })
            .on_click(cx.listener(move |view, _, window, cx| {
                view.load_recovery(id, window, cx);
            }))
    }

    fn restore_points(
        &mut self,
        id: ItemId,
        action: Option<Action>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.instance_busy(id) {
            return;
        }

        let Some(item) = self.library.instance(id) else {
            return;
        };

        let (Some(directory), Some(content)) = (
            item.directory.clone(),
            item.content_directory().map(ToOwned::to_owned),
        ) else {
            return;
        };

        let message = action.as_ref().map(|a| {
            if a.delete {
                tr!("已删除恢复点")
            } else {
                tr!("实例已回滚")
            }
        });
        let reload = action.as_ref().is_some_and(|a| !a.delete);

        let mut selected = None;
        self.detail.recovery = Some(match self.detail.recovery.take() {
            Some(Page::Loaded(points, expanded)) if action.is_none() => {
                selected = expanded.and_then(|i| points.get(i)).map(|p| p.id.clone());
                Page::Refreshing(points, expanded)
            }
            _ => Page::Working,
        });
        self.repairing.insert(content.clone());
        cx.notify();
        let dest = content.clone();
        let work = cx.background_executor().spawn(async move {
            let config = if let Some(action) = action {
                anyhow::ensure!(
                    action.dir == directory || action.dir == dest,
                    tr!("恢复点不存在")
                );
                restore::apply(&action.dir, &dest, &action.key, action.delete)?
            } else {
                None
            };

            anyhow::Ok((config, restore::list(&directory, &dest)))
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = work.await;
            let _ = view.update_in(cx, |view, window, cx| {
                view.repairing.remove(&content);
                let state = match result {
                    Ok((config, points)) => {
                        if let Some(record) = config {
                            match record.into_instance(id) {
                                Ok(saved) => {
                                    if let Some(item) = view.library.instance_mut(id) {
                                        item.version = saved.version;
                                        item.version_kind = saved.version_kind;
                                        item.java_requirement = saved.java_requirement;
                                        item.launch_version = saved.launch_version;
                                        item.loader = saved.loader;
                                        item.build = saved.build;
                                        item.pack = saved.pack;
                                        view.detail.settings.remove(&id);
                                        view.instance_list.refresh(
                                            &view.library.instances,
                                            window,
                                            cx,
                                        );
                                    }
                                }
                                Err(e) => view.notify_error(format!("{e:#}"), cx),
                            }
                        }

                        if reload {
                            store::reload_instance_contents(&mut view.library, id);
                            view.sync_shared_content(id, window, cx);

                            if let Some(item) = view.library.instance_mut(id) {
                                item.mod_updates.invalidate();
                            }

                            if view.detail.instance == Some(id) {
                                view.detail.health = None;
                            }
                        }

                        if let Some(label) = message {
                            view.notify_success(label, cx);
                        }

                        match points {
                            Ok(list) => {
                                let expanded =
                                    selected.and_then(|key| list.iter().position(|p| p.id == key));
                                Page::Loaded(list, expanded)
                            }
                            Err(e) => Page::Failed(format!("{e:#}")),
                        }
                    }
                    Err(e) => {
                        view.notify_error(format!("{e:#}"), cx);
                        Page::Failed(format!("{e:#}"))
                    }
                };

                if view.detail.instance == Some(id)
                    && matches!(
                        view.detail.recovery,
                        Some(Page::Working | Page::Refreshing(..))
                    )
                {
                    view.detail.recovery = Some(state);
                }

                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn recovery_panel(&self, id: ItemId, cx: &Context<Self>) -> ToolPanel {
        let busy = self.instance_busy(id);
        let hint = tr!("更新模组、整合包或更换加载器前自动记录。回滚保留存档和新增文件。");
        let (points, expanded) = match &self.detail.recovery {
            None => return ToolPanel::new(muted(tr!("此实例正在安装或运行。"), cx)),
            Some(Page::Working) => return ToolPanel::waiting(tr!("正在处理恢复点")),
            Some(Page::Failed(e)) => {
                return ToolPanel::new(status(e.clone(), StatusTone::Danger, cx));
            }
            Some(Page::Loaded(points, expanded) | Page::Refreshing(points, expanded)) => {
                (points, expanded)
            }
        };
        if points.is_empty() {
            let empty = EmptyState::new(IconName::ArchiveRestore, tr!("暂无恢复点。")).render(
                EmptyLayout::Dense,
                Some(hint),
                None,
                cx,
            );
            return ToolPanel::new(empty.flex_none());
        }
        let mut group = Section::on(palette(cx).inset_surface());
        for (index, point) in points.iter().enumerate() {
            let label = match point.operation {
                Operation::Loader => tr!("更换加载器"),
                Operation::Pack => tr!("更新整合包"),
                Operation::Mods => tr!("更新模组"),
                Operation::Repair => tr!("修复依赖"),
            };
            let time = chrono::DateTime::from_timestamp_millis(point.time)
                .map(|d| {
                    d.with_timezone(&chrono::Local)
                        .format("%Y-%m-%d %H:%M:%S")
                        .to_string()
                })
                .unwrap_or_default();
            let title = format!("{label} - {time}");
            let active = *expanded == Some(index);
            let controls = row()
                .gap(SPACE_S2)
                .flex_wrap()
                .child(
                    Button::new(
                        ("point-review", index),
                        tr_format!("{} 项变更", point.lines.len()),
                    )
                    .tile()
                    .size(ControlSize::Small)
                    .variant(ButtonVariant::Secondary)
                    .state(ButtonState::disabled_if(busy))
                    .selected(active)
                    .on_click(cx.listener(move |view, _, _, cx| {
                        if let Some(Page::Loaded(_, selected)) = &mut view.detail.recovery {
                            *selected = (!active).then_some(index);
                            cx.notify();
                        }
                    })),
                )
                .children([false, true].into_iter().map(|delete| {
                    let dir = point.directory.clone();
                    let key = point.id.clone();
                    let title = title.clone();

                    let action = if delete {
                        tr!("删除恢复点")
                    } else {
                        tr!("回滚")
                    };

                    let variant = if delete {
                        ButtonVariant::Danger
                    } else {
                        ButtonVariant::Warning
                    };

                    Button::new(
                        (
                            if delete {
                                "delete-point"
                            } else {
                                "restore-point"
                            },
                            index,
                        ),
                        action,
                    )
                    .tile()
                    .size(ControlSize::Small)
                    .variant(if delete {
                        ButtonVariant::DangerOutline
                    } else {
                        ButtonVariant::Secondary
                    })
                    .state(ButtonState::disabled_if(busy))
                    .on_click(cx.listener(move |view, _, window, cx| {
                        let item = Action {
                            dir: dir.clone(),
                            key: key.clone(),
                            delete,
                        };

                        let question = if delete {
                            tr!("删除后将无法使用此恢复点。")
                        } else {
                            tr!("撤销这次变更并移除恢复点。若目标文件已被修改，将停止回滚。")
                        };

                        let mut lines = vec![title.clone()];

                        if view
                            .library
                            .instance(id)
                            .is_some_and(|i| i.shared_directory.as_ref() == Some(&dir))
                        {
                            lines.push(
                                tr!("此恢复点属于共享游戏目录，会影响所有使用该目录的实例。")
                                    .into(),
                            );
                        }

                        view.confirm(
                            action,
                            question.into(),
                            lines,
                            action,
                            variant,
                            window,
                            cx,
                            move |view, window, cx| view.restore_points(id, Some(item), window, cx),
                        );
                    }))
                }));

            let trigger = column()
                .py(ui_length(SPACE_S3))
                .gap(ui_length(SPACE_S2))
                .child(TEXT_ACTION.label(div(), title))
                .child(controls);
            let details = point
                .lines
                .iter()
                .map(|line| {
                    TEXT_SETTINGS_SUPPORTING
                        .apply(muted(line.clone(), cx))
                        .py(ui_length(SPACE_S2))
                        .into_any_element()
                })
                .collect();
            group = group.child_disclosure(("point-details", index), active, trigger, details);
        }
        ToolPanel::new(
            column()
                .child(TEXT_SETTINGS_SUPPORTING.apply(muted(hint, cx)))
                .child(group.build()),
        )
    }
}
