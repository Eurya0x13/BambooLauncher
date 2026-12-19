use super::*;
use crate::{
    design_system::{new_select, select_field},
    desktop::{
        model::InstalledAsset,
        store::incoming::{self as store_files, Plan},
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
use gpui_kit::PathPromptOptions;
use std::path::PathBuf;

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
        let route = self.route;
        cx.spawn_in(window, async move |view, cx| {
            let selected = picker.await;
            let _ = view.update_in(cx, |view, window, cx| {
                if view.route != route {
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

        let route = self.route;
        let work = cx
            .background_executor()
            .spawn(async move { incoming::inspect(paths) });
        cx.spawn_in(window, async move |view, cx| {
            let result = work.await;
            let _ = view.update_in(cx, |view, window, cx| {
                if view.overlay.is_some() || view.route != route {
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
        let target = new_select(choices, selected, window, cx);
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
                select_field(
                    "incoming-instance",
                    tr!("目标实例"),
                    tr!("选择实例"),
                    &show,
                    cx,
                )
                .into_any_element()
            })),
            move |view, window, cx| {
                let id = target.read(cx).selected_value().copied();
                if let Some(id) = id {
                    view.review_files(id, items, window, cx);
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
            return;
        };

        if self.instance_busy(id) {
            self.notify_warning(tr!("此实例正在安装或运行。"), cx);
            return;
        }

        let route = self.route;
        let work = cx
            .background_executor()
            .spawn(async move { store_files::plan(&dir, items) });
        cx.spawn_in(window, async move |view, cx| {
            let result = work.await;
            let _ = view.update_in(cx, |view, window, cx| {
                if view.route != route || view.overlay.is_some() {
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
            return;
        };

        let summary = tr_format!(
            "目标实例 - {}，导入 {} 项，跳过 {} 项",
            item.name,
            plan.files.len(),
            plan.skipped.len()
        );
        let mut lines: Vec<_> = plan
            .skipped
            .into_iter()
            .map(|s| tr_format!("同名跳过 - {}", s))
            .collect();

        if plan.world_copy {
            lines.push(tr!("已有同名存档，将自动编号保留两个存档。").into());
        }

        if item.shared_directory.is_some() {
            lines.push(tr!("此实例使用共用游戏目录，导入会影响其他共用实例。").into());
        }

        if plan.files.first().is_some_and(|f| f.kind == Kind::Mod) {
            if matches!(item.loader, Loader::Vanilla | Loader::OptiFine) {
                lines.push(
                    tr!("此实例没有通用模组加载器，文件可以导入，但游戏不会自动加载。").into(),
                );
            } else {
                lines.push(tr!("模组会在启动游戏时运行，请确认来源可信。").into());
            }
        }

        lines.extend(
            plan.files
                .iter()
                .map(|f| format!("{} - {}", category(&f.kind).label(), f.name)),
        );
        let empty = plan.files.is_empty();
        self.confirm(
            tr!("核对导入文件"),
            summary,
            lines,
            if empty { tr!("关闭") } else { tr!("导入") },
            if empty {
                ButtonVariant::Outline
            } else {
                ButtonVariant::Primary
            },
            window,
            cx,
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
            return;
        };

        let Some(directory) = item.content_directory().map(PathBuf::from) else {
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
                let origin = self.route;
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

                                if view.route == origin && view.overlay.is_none() {
                                    let back = if origin == Route::Detail(id) {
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
