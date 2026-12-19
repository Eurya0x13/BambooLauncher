use std::{collections::BTreeSet, sync::Arc};

use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::{
    Context, Entity, InteractiveElement as _, ParentElement as _, StatefulInteractiveElement as _,
    Styled as _, Window, div,
};

use crate::{
    design_system::{
        Button, ButtonState, ButtonVariant, Choice, SelectFieldState, StatusTone,
        loading_indicator, select_field_on, status, tokens::*,
    },
    minecraft::{
        self,
        modrinth::{
            PackConflictKind, PackRecord, PackUpdateCatalog, PackUpdatePlan, is_modrinth_pack,
            pack_update_catalog,
        },
    },
};

use super::{
    app_shell::{AppShell, Route},
    model::ItemId,
    page_scaffold::PageScaffold,
    store,
    widgets::{column, empty, field_row, muted, row, select},
};

struct Versions {
    catalog: Arc<PackUpdateCatalog>,
    selected: Entity<SelectFieldState<usize>>,
}

enum Preview {
    Idle,
    Reading(ItemId),
    Failed(String),
    Ready(Arc<PackUpdatePlan>),
}

pub(super) struct PackUpdatePage {
    request: ItemId,
    instance: ItemId,
    current: PackRecord,
    versions: Option<Result<Versions, String>>,
    preview: Preview,
    use_pack: BTreeSet<usize>,
}

impl AppShell {
    pub(super) fn open_pack_update(
        &mut self,
        id: ItemId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(instance) = self.library.instance(id) else {
            return;
        };

        let Some(pack) = &instance.pack else {
            return;
        };

        if !is_modrinth_pack(&pack.record) || self.instance_busy(id) || instance.directory.is_none()
        {
            return;
        }

        if instance.shared_directory.is_some() {
            self.notify_warning(tr!("共享目录中的整合包需要先复制为隔离实例。"), cx);
            return;
        }

        if instance
            .directory
            .as_deref()
            .is_some_and(store::pack_update_pending)
        {
            self.notify_warning(tr!("请重启启动器以恢复尚未完成的整合包更新。"), cx);
            return;
        }

        let pack = pack.record.clone();
        let game = instance.version.clone();
        let request = self.library.allocate_id();

        self.pack_update = Some(PackUpdatePage {
            request,
            instance: id,
            current: pack.clone(),
            versions: None,
            preview: Preview::Idle,
            use_pack: BTreeSet::new(),
        });
        self.navigate(Route::PackUpdate(id), window, cx);
        cx.spawn_in(window, async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    pack_update_catalog(&pack)
                        .map(|mut catalog| {
                            catalog
                                .releases
                                .sort_by_key(|release| !release.game_versions.contains(&game));
                            catalog
                        })
                        .map(Arc::new)
                        .map_err(|error| format!("{error:#}"))
                })
                .await;
            let _ = view.update_in(cx, |view, window, cx| {
                let Some(page) = view
                    .pack_update
                    .as_mut()
                    .filter(|page| page.request == request)
                else {
                    return;
                };

                page.versions = Some(result.map(|catalog| {
                    let choices = catalog
                        .releases
                        .iter()
                        .enumerate()
                        .map(|(index, version)| {
                            Choice::new(
                                index,
                                if version.game_versions.is_empty() {
                                    version.version_number.clone()
                                } else {
                                    format!(
                                        "{} - Minecraft {}",
                                        version.version_number,
                                        version.game_versions.join(" / ")
                                    )
                                },
                            )
                        })
                        .collect();
                    let selected = select(choices, 0, window, cx, |view, _, cx| {
                        if let Some(page) = &mut view.pack_update {
                            page.preview = Preview::Idle;
                            page.use_pack.clear();
                            cx.notify();
                        }
                    });
                    Versions { catalog, selected }
                }));
                cx.notify();
            });
        })
        .detach();
    }

    fn preview_pack_update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = self.pack_update.as_ref() else {
            return;
        };

        let id = page.instance;
        let request = page.request;

        if self.instance_busy(id) {
            return;
        }

        let Some(Ok(versions)) = &page.versions else {
            return;
        };

        let selection = versions
            .selected
            .read(cx)
            .selected_value()
            .copied()
            .unwrap_or(0);

        let Some(target) = versions.catalog.releases.get(selection).cloned() else {
            return;
        };

        let catalog = versions.catalog.clone();
        let current = page.current.clone();

        let Some(directory) = self
            .library
            .instance(id)
            .and_then(|instance| instance.directory.clone())
        else {
            return;
        };

        let review = self.library.allocate_id();

        self.pack_update.as_mut().expect("open review").preview = Preview::Reading(review);
        cx.notify();
        cx.spawn_in(window, async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    minecraft::data_dir()
                        .and_then(|root| {
                            PackUpdatePlan::preview(
                                current,
                                &catalog.current,
                                target,
                                &directory,
                                &root,
                            )
                        })
                        .map(Arc::new)
                        .map_err(|error| format!("{error:#}"))
                })
                .await;
            let _ = view.update_in(cx, |view, _, cx| {
                let Some(page) = view
                    .pack_update
                    .as_mut()
                    .filter(|page| page.request == request)
                else {
                    return;
                };

                let Some(Ok(versions)) = &page.versions else {
                    return;
                };

                if !matches!(page.preview, Preview::Reading(active) if active == review)
                    || versions
                        .selected
                        .read(cx)
                        .selected_value()
                        .copied()
                        .unwrap_or(0)
                        != selection
                {
                    return;
                }

                page.preview = match result {
                    Ok(plan) => Preview::Ready(plan),
                    Err(error) => Preview::Failed(error),
                };
                cx.notify();
            });
        })
        .detach();
    }

    fn apply_pack_update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = &self.pack_update else {
            return;
        };

        let Preview::Ready(plan) = &page.preview else {
            return;
        };

        self.start_pack_update(
            page.instance,
            plan.clone(),
            page.use_pack.clone(),
            window,
            cx,
        );
    }

    pub(super) fn leave_pack_update(
        &mut self,
        id: ItemId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.restore_detail(
            id,
            self.detail.origin,
            super::instances::DetailTab::Overview,
            window,
            cx,
        );
        self.detail.pack_update_focus.focus(window, cx);
    }

    pub(super) fn pack_update_page(&self, id: ItemId, cx: &Context<Self>) -> PageScaffold {
        let mut page = PageScaffold::new("pack-update", tr!("更新整合包"), DESKTOP_MAIN_PADDING);
        let Some(update) = &self.pack_update else {
            return page;
        };

        let busy = self.instance_busy(id);
        let mut footer = row().justify_between().child(
            Button::new("pack-update-back", tr!("返回实例"))
                .tile()
                .variant(ButtonVariant::Outline)
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.restore_detail(
                        id,
                        view.detail.origin,
                        super::instances::DetailTab::Overview,
                        window,
                        cx,
                    );
                    view.detail.pack_update_focus.focus(window, cx);
                })),
        );

        let Some(versions) = &update.versions else {
            return page.footer(footer).body(loading_indicator(
                "pack-versions-loading",
                tr!("正在读取整合包版本…"),
                cx,
            ));
        };

        let versions = match versions {
            Ok(versions) => versions,
            Err(error) => {
                footer = footer.child(
                    Button::new("retry-pack-versions", tr!("重试"))
                        .tile()
                        .variant(ButtonVariant::Primary)
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.open_pack_update(id, window, cx)
                        })),
                );
                return page
                    .footer(footer)
                    .body(status(tr!("读取整合包版本失败"), StatusTone::Danger, cx))
                    .body(TEXT_LABEL.apply(div().child(error.clone())));
            }
        };
        let ready = matches!(update.preview, Preview::Ready(_));
        let reading = matches!(update.preview, Preview::Reading(_));

        if !versions.catalog.releases.is_empty() {
            footer = footer.child(
                Button::new(
                    "pack-update-submit",
                    if ready {
                        tr!("应用更新")
                    } else {
                        tr!("核对更新")
                    },
                )
                .tile()
                .variant(ButtonVariant::Primary)
                .state(ButtonState::disabled_if(reading || busy))
                .on_click(cx.listener(move |view, _, window, cx| {
                    if ready {
                        view.apply_pack_update(window, cx);
                    } else {
                        view.preview_pack_update(window, cx);
                    }
                })),
            );
        }

        page = page.footer(footer).toolbar(
            row()
                .items_end()
                .child(
                    column()
                        .flex_1()
                        .min_w_0()
                        .gap(SPACE_S1)
                        .child(TEXT_LABEL.apply(div().child(tr!("当前版本"))))
                        .child(
                            TEXT_BODY.apply(
                                div()
                                    .flex()
                                    .items_center()
                                    .min_h(BUTTON_MEDIUM)
                                    .child(update.current.version.clone()),
                            ),
                        ),
                )
                .child(div().flex_1().min_w_0().child(select_field_on(
                    "pack-update-target",
                    tr!("目标版本"),
                    tr!("没有可用的更新"),
                    &versions.selected,
                    self.appearance.workspace_surface(cx),
                    cx,
                ))),
        );

        if versions.catalog.releases.is_empty() {
            return page.body(empty(tr!("这个整合包已经是最新版本。"), cx));
        }

        let Preview::Ready(plan) = &update.preview else {
            return match &update.preview {
                Preview::Idle => {
                    page.body(TEXT_LABEL.apply(muted(tr!("核对文件后即可选择怎样处理冲突。"), cx)))
                }
                Preview::Reading(_) => page.body(loading_indicator(
                    "pack-review-loading",
                    tr!("正在核对整合包和本地文件…"),
                    cx,
                )),
                Preview::Failed(error) => page
                    .body(status(tr!("无法核对整合包更新"), StatusTone::Danger, cx))
                    .body(TEXT_LABEL.apply(div().child(error.clone()))),
                Preview::Ready(_) => unreachable!(),
            };
        };

        let target_loader = plan.loader.as_ref().map_or_else(
            || tr!("原版").to_owned(),
            |loader| format!("{} {}", loader.loader.label(), loader.build),
        );
        let mut facts = self.workspace_panel(cx);

        if let Some(instance) = self.library.instance(id) {
            let loader = instance.build.as_ref().map_or_else(
                || instance.loader.label().to_owned(),
                |build| format!("{} {build}", instance.loader.label()),
            );
            facts = facts.child(field_row(
                tr!("当前运行配置"),
                format!("Minecraft {} - {loader}", instance.version),
                cx,
            ));
        }

        facts = facts.child(field_row(
            tr!("目标运行配置"),
            format!("Minecraft {} - {target_loader}", plan.game),
            cx,
        ));
        page = page.body(facts).body(
            column()
                .gap(SPACE_S1)
                .py(SPACE_S3)
                .child(TEXT_LABEL.apply(div().child(tr_format!(
                    "{conflicts} 项冲突 - 自动处理 {automatic} 个文件",
                    conflicts = plan.review.conflicts.len(),
                    automatic = plan.review.automatic.len(),
                ))))
                .child(TEXT_CAPTION.apply(muted(
                    tr!("存档和其他本地文件会保留。改用整合包时，会备份受影响的本地文件。"),
                    cx,
                ))),
        );

        if plan.review.conflicts.is_empty() {
            return page.body(status(tr!("未发现文件冲突"), StatusTone::Success, cx));
        }

        page.body(
            column()
                .gap(SPACE_S3)
                .children(
                    plan.review
                        .conflicts
                        .iter()
                        .enumerate()
                        .map(|(index, conflict)| {
                            let path = conflict.path.display().to_string();
                            let incoming = conflict
                                .incoming
                                .as_ref()
                                .filter(|next| **next != conflict.path);
                            let chosen = update.use_pack.contains(&index);
                            let reason = match conflict.kind {
                                PackConflictKind::LocalEdit => tr!("本地文件已修改"),
                                PackConflictKind::LocalDeletion => tr!("本地文件已移除"),
                                PackConflictKind::LocalAddition => tr!("目标位置已有本地文件"),
                                PackConflictKind::BlockedPath => {
                                    tr!("路径被目录、链接或多个模组文件占用")
                                }
                            };
                            let data = column()
                                .flex_1()
                                .min_w_0()
                                .gap(SPACE_S1)
                                .child(
                                    TEXT_LABEL.apply(
                                        div()
                                            .id(("pack-conflict-file", index))
                                            .text_ellipsis()
                                            .whitespace_nowrap()
                                            .child(path.clone())
                                            .tooltip(move |window, cx| {
                                                Tooltip::new(path.clone()).build(window, cx)
                                            }),
                                    ),
                                )
                                .child(TEXT_CAPTION.apply(muted(reason, cx)))
                                .children(incoming.map(|path| {
                                    TEXT_CAPTION.apply(muted(path.display().to_string(), cx))
                                }));

                            self.workspace_panel(cx).child(
                                row().flex_wrap().child(data).child(
                                    row().gap(SPACE_S2).children(
                                        [
                                            (false, tr!("保留本地")),
                                            (
                                                true,
                                                if conflict.incoming.is_some() {
                                                    tr!("采用整合包")
                                                } else {
                                                    tr!("移除文件")
                                                },
                                            ),
                                        ]
                                        .into_iter()
                                        .map(
                                            |(apply, label)| {
                                                Button::new(
                                                    (
                                                        if apply {
                                                            "pack-apply"
                                                        } else {
                                                            "pack-keep"
                                                        },
                                                        index,
                                                    ),
                                                    label,
                                                )
                                                .tile()
                                                .variant(ButtonVariant::Outline)
                                                .selected_on_panel(
                                                    apply == chosen,
                                                    self.appearance.workspace_surface(cx),
                                                )
                                                .state(ButtonState::disabled_if(
                                                    apply && !conflict.can_use_pack(),
                                                ))
                                                .on_click(cx.listener(move |view, _, _, cx| {
                                                    if let Some(page) = &mut view.pack_update {
                                                        if apply {
                                                            page.use_pack.insert(index);
                                                        } else {
                                                            page.use_pack.remove(&index);
                                                        }

                                                        cx.notify();
                                                    }
                                                }))
                                            },
                                        ),
                                    ),
                                ),
                            )
                        }),
                ),
        )
    }
}
