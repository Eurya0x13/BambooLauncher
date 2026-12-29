use super::*;
use crate::{
    design_system::{PickerBar, list_scrollbar, sized_icon},
    desktop::{
        model::InstalledAsset,
        staging::filter_field,
        store::incoming::{self as store_files, Plan},
        widgets::kind_icon,
    },
    minecraft::{
        migration::{
            self,
            incoming::{self, Item, Kind, Selection},
        },
        modrinth::PackDirectory,
        world::WorldRequest,
    },
};
use gpui_kit::{
    PathPromptOptions, UniformListScrollHandle, component::scroll::Scrollbar,
    component::tooltip::Tooltip, uniform_list,
};
use std::{path::PathBuf, rc::Rc};

fn category(kind: &Kind) -> ResourceKind {
    match kind {
        Kind::World(_) => ResourceKind::World,
        Kind::Mod => ResourceKind::Mod,
        Kind::Content(PackDirectory::ShaderPacks) => ResourceKind::Shader,
        Kind::Content(PackDirectory::ResourcePacks) => ResourceKind::Texture,
        Kind::Content(PackDirectory::DataPacks) => ResourceKind::Data,
    }
}

impl AppShell {
    pub(super) fn pick_incoming(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(tr!("导入文件").into()),
        });
        let still_here = self.transfer_guard();
        cx.spawn_in(window, async move |view, cx| {
            let selected = picker.await;
            let _ = view.update_in(cx, |view, window, cx| {
                if !still_here(view) {
                    return;
                }

                match selected {
                    Ok(Ok(Some(paths))) => view.receive_files(paths, window, cx),
                    Ok(Ok(None)) => {}
                    Ok(Err(_)) => view.notify_error(super::transfer::import_picker_error(), cx),
                    Err(_) => view.notify_error(tr!("无法打开文件选择器"), cx),
                }
            });
        })
        .detach();
    }

    pub(crate) fn receive_files(
        &mut self,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.overlay.is_some() {
            return;
        }

        let still_here = self.transfer_guard();
        let work = cx
            .background_executor()
            .spawn(async move { incoming::inspect(paths) });
        cx.spawn_in(window, async move |view, cx| {
            let result = work.await;
            let _ = view.update_in(cx, |view, window, cx| {
                if !still_here(view) {
                    return;
                }

                match result {
                    Ok(Selection::Pack(pack)) => view.confirm_local_pack(*pack, window, cx),
                    Ok(Selection::Items(items)) => view.choose_file_target(items, window, cx),
                    Err(e) => view.notify_error(format!("{e:#}"), cx),
                }
            });
        })
        .detach();
    }

    fn choose_file_target(
        &mut self,
        items: Vec<Item>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Route::Detail(id) = self.route {
            self.review_files(id, items, window, cx);
            return;
        }

        let choices: Vec<_> = self
            .library
            .instances
            .iter()
            .filter(|i| i.directory.is_some() && !self.instance_busy(i.id))
            .map(|i| {
                Choice::new(
                    i.id,
                    format!("{} - {} - {}", i.name, i.version, i.loader.label()),
                )
            })
            .collect();

        let Some(first) = choices.first() else {
            self.notify_warning(tr!("没有可导入的空闲实例。"), cx);
            return;
        };

        let selected = self
            .library
            .home
            .filter(|id| choices.iter().any(|c| c.value == *id))
            .unwrap_or(first.value);
        let target = select(choices.clone(), selected, window, cx, |_, _, _| {});
        let choices = Rc::<[_]>::from(choices);
        let show = target.clone();

        self.confirm_with_fields(
            tr!("导入文件"),
            tr_format!("已识别 {} 个文件，下一步核对目标和冲突。", items.len()),
            Vec::new(),
            tr!("下一步"),
            ButtonVariant::Primary,
            window,
            cx,
            Some(Box::new(move |cx| {
                column()
                    .gap(SPACE_S1)
                    .child(TEXT_LABEL.apply(div().child(tr!("目标实例"))))
                    .child(filter_field(
                        "incoming-instance",
                        tr!("目标实例"),
                        &show,
                        choices.clone(),
                        cx,
                    ))
                    .into_any_element()
            })),
            move |view, window, cx| {
                let id = target.read(cx).selected_value().copied();
                if let Some(id) = id {
                    view.review_files(id, items, window, cx);
                } else {
                    view.notify_warning(tr!("请选择目标实例"), cx);
                }
            },
        );
    }

    fn review_files(
        &mut self,
        id: ItemId,
        items: Vec<Item>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(dir) = self
            .library
            .instance(id)
            .and_then(Instance::content_directory)
            .map(PathBuf::from)
        else {
            self.notify_warning(tr!("目标实例目录不存在"), cx);
            return;
        };

        if self.instance_busy(id) {
            self.notify_warning(tr!("此实例正在安装或运行。"), cx);
            return;
        }

        let still_here = self.transfer_guard();
        let work = cx
            .background_executor()
            .spawn(async move { store_files::plan(&dir, items) });
        cx.spawn_in(window, async move |view, cx| {
            let result = work.await;
            let _ = view.update_in(cx, |view, window, cx| {
                if !still_here(view) {
                    return;
                }

                match result {
                    Ok(plan) => view.confirm_files(id, plan, window, cx),
                    Err(e) => view.notify_error(format!("{e:#}"), cx),
                }
            });
        })
        .detach();
    }

    fn confirm_files(
        &mut self,
        id: ItemId,
        plan: Plan,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(item) = self.library.instance(id) else {
            self.notify_warning(tr!("实例不存在"), cx);
            return;
        };

        let summary = tr_format!(
            "目标实例 - {}，导入 {} 项，跳过 {} 项",
            item.name,
            plan.files.len(),
            plan.skipped.len()
        );
        let mut warnings = Vec::<&'static str>::new();
        if plan.world_copy {
            warnings.push(tr!("已有同名存档，将自动编号保留两个存档。"));
        }

        if item.shared_directory.is_some() {
            warnings.push(tr!("此实例使用共用游戏目录，导入会影响其他共用实例。"));
        }

        if plan
            .files
            .iter()
            .any(|item| item.kind == Kind::Content(PackDirectory::DataPacks))
        {
            warnings.push(tr!("本地数据包会保存到实例目录，不会自动加入存档。"));
        }

        if plan.files.first().is_some_and(|f| f.kind == Kind::Mod) {
            if matches!(item.loader, Loader::Vanilla | Loader::OptiFine) {
                warnings.push(tr!(
                    "此实例没有通用模组加载器，文件可以导入，但游戏不会自动加载。"
                ));
            } else {
                warnings.push(tr!("模组会在启动游戏时运行，请确认来源可信。"));
            }
        }

        let empty = plan.files.is_empty();
        let preview = Preview::new(&plan.files, plan.skipped);
        self.confirm_with_fields(
            tr!("核对导入文件"),
            summary,
            Vec::new(),
            if empty { tr!("关闭") } else { tr!("导入") },
            if empty {
                ButtonVariant::Outline
            } else {
                ButtonVariant::Primary
            },
            window,
            cx,
            Some(Box::new(move |cx| {
                column()
                    .min_h_0()
                    .gap(SPACE_S2)
                    .children(
                        warnings
                            .iter()
                            .map(|text| status(*text, StatusTone::Warning, cx)),
                    )
                    .child(preview.render(cx))
                    .into_any_element()
            })),
            move |view, window, cx| {
                if !empty {
                    view.apply_files(id, plan.files, window, cx);
                }
            },
        );
    }

    fn apply_files(
        &mut self,
        id: ItemId,
        files: Vec<Item>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(item) = self.library.instance(id) else {
            self.notify_warning(tr!("实例不存在"), cx);
            return;
        };

        let Some(directory) = item.content_directory().map(PathBuf::from) else {
            self.notify_warning(tr!("目标实例目录不存在"), cx);
            return;
        };

        if self.instance_busy(id) {
            self.notify_warning(tr!("此实例正在安装或运行。"), cx);
            return;
        }

        let loader = item.loader;
        let kind = category(&files[0].kind);

        if let Err(e) = files.iter().try_for_each(Item::verify_source) {
            self.notify_error(e.to_string(), cx);
            return;
        }

        match kind {
            ResourceKind::Mod => {
                if self.route != Route::Detail(id) {
                    self.show_detail(id, Route::Instances, DetailTab::Mods, window, cx);
                }

                self.start_local_mods(
                    id,
                    migration::LocalMods {
                        directory,
                        files: files.into_iter().map(|f| f.path.into()).collect(),
                        loader,
                    },
                    window,
                    cx,
                );
            }
            ResourceKind::World => {
                let request = WorldRequest {
                    instance: directory,
                    source: files.into_iter().next().unwrap().path.into(),
                };
                self.import_world(id, request, self.route, window, cx);
            }
            _ => {
                self.repairing.insert(directory.clone());
                self.notify_message(tr!("正在导入文件"), cx);
                let still_here = self.transfer_guard();
                let work = cx.background_executor().spawn(async move {
                    let result = store_files::install(&directory, files);
                    (directory, result)
                });
                cx.spawn_in(window, async move |view, cx| {
                    let (dir, result) = work.await;
                    let _ = view.update_in(cx, |view, window, cx| {
                        view.repairing.remove(&dir);
                        cx.notify();

                        match result {
                            Ok(records) => {
                                let count = records.len();
                                for record in records {
                                    let key = view.library.allocate_id();
                                    if let Some(item) = view.library.instance_mut(id) {
                                        item.assets.retain(|a| {
                                            a.record.folder != record.folder
                                                || a.record.world.is_some()
                                                || a.record.filename != record.filename
                                        });
                                        item.assets.push(InstalledAsset { id: key, record });
                                    }
                                }

                                view.sync_shared_content(id, window, cx);

                                if still_here(view) {
                                    let back = if view.route == Route::Detail(id) {
                                        view.detail.origin
                                    } else {
                                        Route::Instances
                                    };

                                    view.show_detail(id, back, DetailTab::Content, window, cx);
                                    view.set_content_kind(kind, None, window, cx);
                                }

                                view.notify_success(tr_format!("已导入 {} 个文件", count), cx);
                            }
                            Err(e) => view.notify_error(format!("{e:#}"), cx),
                        }
                    });
                })
                .detach();
            }
        }
    }
}

/// Keep warnings outside the list. Only the file names scroll, with conflicts first.
struct Preview {
    items: Rc<[(String, Option<ResourceKind>)]>,
    scroll: UniformListScrollHandle,
}

impl Preview {
    fn new(files: &[Item], skipped: Vec<String>) -> Self {
        let items = skipped
            .into_iter()
            .map(|path| (path, None))
            .chain(
                files
                    .iter()
                    .map(|item| (item.name.clone(), Some(category(&item.kind)))),
            )
            .collect::<Vec<_>>();
        Self {
            items: items.into(),
            scroll: UniformListScrollHandle::new(),
        }
    }

    fn render(&self, cx: &App) -> Div {
        let c = palette(cx);
        let items = self.items.clone();
        let total = items.len();
        let height = ui_length(PickerBar::height() * total.min(5) as f32);
        let rows = uniform_list("incoming-preview", total, move |range, _, _| {
            range
                .map(|i| {
                    let (name, kind) = &items[i];
                    let (glyph, label, ink) = match kind {
                        Some(category) => (kind_icon(*category), category.label(), c.accent_ink),
                        None => (IconName::CircleX, tr!("已跳过"), c.warning),
                    };
                    let hint = if kind.is_some() {
                        format!("{label} · {name}")
                    } else {
                        tr_format!("同名跳过 - {}", name)
                    };
                    row()
                        .id(("incoming-file", i))
                        .w_full()
                        .gap(SPACE_S2)
                        .h(ui_length(PickerBar::height()))
                        .pr(Scrollbar::width())
                        .tooltip(move |window, cx| Tooltip::new(hint.clone()).build(window, cx))
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_color(ink)
                                .child(sized_icon(glyph, ICON_SMALL)),
                        )
                        .child(
                            TEXT_LABEL.apply(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_ellipsis_start()
                                    .child(name.clone()),
                            ),
                        )
                        .child(
                            TEXT_CAPTION.apply(div().flex_shrink_0().text_color(ink).child(label)),
                        )
                })
                .collect()
        })
        .flex_1()
        .min_h_0();
        list_scrollbar(rows, &self.scroll)
            .h(height)
            .min_h(ui_length(METRIC_PANEL_ROW))
    }
}
