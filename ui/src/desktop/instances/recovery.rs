use super::*;
use crate::{
    design_system::loading_indicator,
    desktop::store::restore::{self, Operation, Summary},
};
use std::path::PathBuf;

pub(super) enum Page {
    Working,
    Loaded(Vec<Summary>, Option<usize>),
    Failed(String),
}

struct Action {
    dir: PathBuf,
    key: String,
    delete: bool,
}

impl AppShell {
    #[cfg(not(target_os = "android"))]
    pub(super) fn load_recovery(
        &mut self,
        id: ItemId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.restore_points(id, None, window, cx);
    }

    #[cfg(not(target_os = "android"))]
    pub(super) fn recovery_refresh(&self, id: ItemId, cx: &Context<Self>) -> Button {
        let blocked = self.instance_busy(id) || matches!(self.detail.recovery, Some(Page::Working));
        Button::icon_only("refresh-recovery", tr!("刷新"), IconName::RefreshCw)
            .variant(ButtonVariant::Ghost)
            .state(ButtonState::disabled_if(blocked))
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

        self.detail.recovery = Some(Page::Working);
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
                            Ok(list) => Page::Loaded(list, None),
                            Err(e) => Page::Failed(format!("{e:#}")),
                        }
                    }
                    Err(e) => {
                        view.notify_error(format!("{e:#}"), cx);
                        Page::Failed(format!("{e:#}"))
                    }
                };

                if view.detail.instance == Some(id)
                    && matches!(view.detail.recovery, Some(Page::Working))
                {
                    view.detail.recovery = Some(state);
                }

                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn recovery_panel(&self, id: ItemId, cx: &Context<Self>) -> Div {
        let busy = self.instance_busy(id);
        let hint = tr!("更新模组、整合包或更换加载器前自动记录。回滚保留存档和新增文件。");
        let panel = column().gap(SPACE_S2);
        #[cfg(not(target_os = "android"))]
        let panel = panel.child(TEXT_CAPTION.apply(muted(hint, cx)));
        #[cfg(target_os = "android")]
        let panel =
            panel.child(
                row().justify_end().flex_wrap().child(
                    Button::new(
                        "show-instance-points",
                        if self.detail.recovery.is_none() {
                            tr!("查看记录")
                        } else {
                            tr!("刷新")
                        },
                    )
                    .tile()
                    .variant(ButtonVariant::Outline)
                    .state(ButtonState::disabled_if(busy))
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.restore_points(id, None, window, cx)
                    })),
                ),
            );
        let (points, expanded) = match &self.detail.recovery {
            None => {
                #[cfg(target_os = "android")]
                return panel.child(TEXT_CAPTION.apply(muted(hint, cx)));
                #[cfg(not(target_os = "android"))]
                return panel.child(muted(tr!("此实例正在安装或运行。"), cx));
            }
            Some(Page::Working) => {
                return panel.child(loading_indicator(
                    "restore-point-action",
                    tr!("正在处理恢复点"),
                    cx,
                ));
            }
            Some(Page::Failed(e)) => return panel.child(status(e.clone(), StatusTone::Danger, cx)),
            Some(Page::Loaded(points, _)) if points.is_empty() => {
                let empty = muted(tr!("暂无恢复点。"), cx);
                if cfg!(target_os = "android") {
                    return panel.child(empty);
                }

                return panel.child(
                    div()
                        .py(SPACE_S4)
                        .text_center()
                        .bg(palette(cx).canvas)
                        .g2(Curve::Control)
                        .child(empty),
                );
            }
            Some(Page::Loaded(points, expanded)) => (points, expanded),
        };

        let size = if cfg!(target_os = "android") {
            ControlSize::Small
        } else {
            ControlSize::Medium
        };
        panel.children(points.iter().enumerate().map(|(index, point)| {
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
                    .size(size)
                    .variant(ButtonVariant::Outline)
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
                    .size(size)
                    .variant(if delete {
                        ButtonVariant::DangerOutline
                    } else {
                        ButtonVariant::Outline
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

            column()
                .when_else(
                    cfg!(target_os = "android"),
                    |el| {
                        el.border_t(STROKE_DIVIDER)
                            .border_color(palette(cx).border)
                            .pt(SPACE_S2)
                    },
                    |el| el.p(SPACE_S3).bg(palette(cx).canvas).g2(Curve::Panel),
                )
                .gap(SPACE_S2)
                .when_else(
                    cfg!(target_os = "android"),
                    |el| el.child(TEXT_LABEL.apply(div().child(title))),
                    |el| {
                        el.child(
                            row()
                                .flex_wrap()
                                .justify_between()
                                .child(TEXT_H3.apply(div().child(label)))
                                .child(TEXT_CAPTION.apply(muted(time, cx))),
                        )
                    },
                )
                .child(controls)
                .when(active, |panel| {
                    panel.children(
                        point
                            .lines
                            .iter()
                            .map(|line| TEXT_CAPTION.apply(muted(line.clone(), cx))),
                    )
                })
        }))
    }
}
