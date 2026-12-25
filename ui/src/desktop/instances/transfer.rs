use std::{cell::Cell, path::PathBuf, rc::Rc};

use anyhow::{Result, anyhow};
use gpui_kit::{
    Context, IntoElement as _, ParentElement as _, PathPromptOptions, Styled as _, Window,
};

use crate::{
    design_system::{ButtonVariant, Choice, select_field, tokens::*},
    minecraft::{migration, world::WorldSource},
};

use super::super::{
    app_shell::{AppShell, Route},
    model::{InstalledPack, Instance, ItemId},
    store::{self, CopyOptions},
    widgets::{column, muted, row, select},
};
use super::{DetailTab, tool_option};

pub(super) fn import_picker_error() -> &'static str {
    #[cfg(target_os = "android")]
    return tr!("无法读取所选内容，请检查存储空间和访问权限后重新选择。");
    #[cfg(not(target_os = "android"))]
    tr!("无法打开文件选择器")
}

fn source_from_picker(path: PathBuf) -> Result<WorldSource> {
    #[cfg(target_os = "android")]
    return WorldSource::from_document_picker(path);
    #[cfg(not(target_os = "android"))]
    Ok(path.into())
}

enum ImportSelection {
    Directory(migration::Discovery),
    Pack(migration::LocalPack),
}

impl AppShell {
    // A transfer may finish after the user has moved on within the same instance.
    // Always update the library, but only follow the result from its original page.
    pub(super) fn transfer_guard(&self) -> impl Fn(&Self) -> bool + use<> {
        let location = |view: &Self| {
            let detail = &view.detail;
            (view.route, detail.tab, detail.tool, detail.content.kind)
        };
        let origin = location(self);
        move |view| {
            location(view) == origin
                && view.overlay.is_none()
                && view.home.composer.is_none()
                && view.icon_picker.is_none()
                && !view.has_loader_dialog()
        }
    }

    pub(in crate::desktop) fn pick_instance_source(
        &mut self,
        directory: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let selected = cx.prompt_for_paths(PathPromptOptions {
            files: !directory,
            directories: directory,
            multiple: false,
            prompt: Some(
                if directory {
                    tr!("选择已有实例文件夹")
                } else {
                    tr!("选择整合包文件")
                }
                .into(),
            ),
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = match selected.await {
                Ok(Ok(Some(paths))) => {
                    cx.background_executor()
                        .spawn(async move {
                            paths
                                .into_iter()
                                .next()
                                .map(|path| {
                                    let source = source_from_picker(path)?;
                                    if directory {
                                        migration::discover(&source).map(ImportSelection::Directory)
                                    } else {
                                        migration::LocalPack::open(source)
                                            .map(ImportSelection::Pack)
                                    }
                                })
                                .transpose()
                        })
                        .await
                }
                Ok(Ok(None)) => Ok(None),
                Ok(Err(_)) => Err(anyhow!(import_picker_error())),
                Err(_) => Err(anyhow!(tr!("无法打开文件选择器"))),
            };

            let _ = view.update_in(cx, |view, window, cx| {
                if view.route != Route::Instances || view.overlay.is_some() {
                    return;
                }

                match result {
                    Ok(Some(ImportSelection::Directory(found))) => {
                        view.choose_migration_profile(found, window, cx)
                    }
                    Ok(Some(ImportSelection::Pack(request))) => {
                        view.confirm_local_pack(request, window, cx)
                    }
                    Ok(None) => {}
                    Err(error) => view.notify_error(format!("{error:#}"), cx),
                }
            });
        })
        .detach();
    }

    pub(super) fn confirm_local_pack(
        &mut self,
        request: migration::LocalPack,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let preview = &request.preview;
        let loader = preview.loader.as_ref().map_or_else(
            || tr!("原版").to_owned(),
            |loader| format!("{} {}", loader.loader.label(), loader.build),
        );
        let summary = vec![
            format!(
                "{} - Minecraft {} - {loader}",
                request.format.label(),
                preview.game
            ),
            tr_format!("需下载 {count} 个必需文件", count = preview.required_files),
        ];
        #[cfg(target_os = "android")]
        let summary = summary
            .into_iter()
            .chain(request.android_notes.iter().cloned())
            .collect();

        self.confirm(
            tr!("导入本地整合包"),
            if preview.version.is_empty() {
                request.title.clone()
            } else {
                format!("{} - {}", request.title, preview.version)
            },
            summary,
            tr!("导入整合包"),
            ButtonVariant::Primary,
            window,
            cx,
            move |view, window, cx| view.start_local_pack(request, window, cx),
        );
    }

    fn choose_migration_profile(
        &mut self,
        found: migration::Discovery,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let profiles = found.profiles;
        let choices = profiles
            .iter()
            .enumerate()
            .map(|(index, profile)| {
                let runtime = match profile.loader.as_ref() {
                    Some(loader) => format!("{} {}", loader.loader.label(), loader.build),
                    None => tr!("原版").to_owned(),
                };

                Choice::new(
                    index,
                    format!("{} - Minecraft {} - {runtime}", profile.name, profile.game),
                )
            })
            .collect();
        let picker = select(choices, 0, window, cx, |_, _, _| {});
        let selected = picker.clone();

        let summary = if found.unsupported.is_empty() {
            tr!("将复制存档和内容，并为所选版本准备运行文件。").to_owned()
        } else {
            let count = found.unsupported.len();
            tr_format!(
                "将复制所选版本的存档和内容。有 {count} 个版本无法识别。",
                count = count
            )
        };

        self.prompt_with_fields(
            tr!("导入已有实例"),
            tr!("实例名称"),
            profiles[0].name.clone(),
            tr!("导入实例"),
            window,
            cx,
            |_, _| None,
            Some(Box::new(move |cx| {
                column()
                    .gap(SPACE_S2)
                    .child(select_field(
                        "migration-profile",
                        tr!("来源版本"),
                        tr!("选择版本"),
                        &picker,
                        cx,
                    ))
                    .child(TEXT_CAPTION.apply(muted(summary.clone(), cx)))
                    .into_any_element()
            })),
            move |view, name, window, cx| {
                let index = selected.read(cx).selected_value().copied().unwrap_or(0);
                view.start_migration(name, profiles[index].clone(), window, cx);
            },
        );
    }

    pub(in crate::desktop) fn choose_instance_copy(
        &mut self,
        id: ItemId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.instance_busy(id) {
            return;
        }

        let Some(instance) = self.library.instance(id) else {
            return;
        };

        let name = tr_format!("{name} 副本", name = instance.name);
        let options = Rc::new(Cell::new(CopyOptions {
            saves: true,
            content: true,
        }));
        let fields = options.clone();

        self.prompt_with_fields(
            tr!("复制实例"),
            tr!("实例名称"),
            name,
            tr!("复制实例"),
            window,
            cx,
            |_, _| None,
            Some(Box::new(move |cx| {
                let current = fields.get();
                let saves = fields.clone();
                let content = fields.clone();

                let save_option = tool_option(
                    "copy-saves",
                    tr!("包含存档"),
                    current.saves,
                    false,
                    cx.listener(move |_, value, _, cx| {
                        saves.set(CopyOptions {
                            saves: *value,
                            ..saves.get()
                        });
                        cx.notify();
                    }),
                );
                let content_option = tool_option(
                    "copy-content",
                    tr!("包含模组和本地内容"),
                    current.content,
                    false,
                    cx.listener(move |_, value, _, cx| {
                        content.set(CopyOptions {
                            content: *value,
                            ..content.get()
                        });
                        cx.notify();
                    }),
                );
                if cfg!(target_os = "android") {
                    column()
                        .items_start()
                        .child(save_option)
                        .child(content_option)
                } else {
                    column()
                        .gap(SPACE_S2)
                        .child(row().child(save_option))
                        .child(row().child(content_option))
                }
                .into_any_element()
            })),
            move |view, name, window, cx| view.copy_instance(id, name, options.get(), window, cx),
        );
    }

    fn copy_instance(
        &mut self,
        id: ItemId,
        name: String,
        options: CopyOptions,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.instance_busy(id) {
            self.notify_warning(tr!("请等待该实例的游戏和任务结束。"), cx);
            return;
        }

        let new_id = self.library.allocate_id();
        let Some(source) = self.library.instance(id) else {
            return;
        };

        let Some(directory) = source.directory.clone() else {
            return;
        };

        let Some(content) = source.content_directory().map(PathBuf::from) else {
            return;
        };

        let mut copy = Instance::new(
            new_id,
            name,
            source.version.clone(),
            source.loader,
            source.build.clone(),
        );

        copy.version_kind = source.version_kind;
        copy.java_requirement = source.java_requirement;
        copy.launch_version = source.launch_version.clone();
        copy.options = source.options.clone();
        copy.icon = source.icon.clone();

        if options.content {
            copy.pack = source.pack.as_ref().map(|pack| InstalledPack {
                record: pack.record.clone(),
                icon: pack.icon.clone(),
            });
        }

        copy.home_scene = Some(self.draft_island().key());
        let still_here = self.transfer_guard();
        self.repairing.insert(content.clone());
        self.notify_message(tr!("正在复制实例…"), cx);
        let work = cx.background_executor().spawn(async move {
            let result = store::copy_instance(&copy, &directory, &content, options).map(|path| {
                copy.directory = Some(path);
                copy
            });
            (content, result)
        });
        cx.spawn_in(window, async move |view, cx| {
            let (content, result) = work.await;
            let _ = view.update_in(cx, |view, window, cx| {
                view.repairing.remove(&content);
                cx.notify();
                match result {
                    Ok(copy) => {
                        view.insert_transferred_instance(copy, window, cx);

                        if view.route == Route::Detail(id) && still_here(view) {
                            view.reveal_created_instance(new_id, window, cx);
                            view.show_detail(
                                new_id,
                                Route::Instances,
                                DetailTab::Overview,
                                window,
                                cx,
                            );
                        }

                        view.notify_success(tr!("已复制实例"), cx);
                    }
                    Err(error) => {
                        view.notify_error(tr_format!("复制实例失败：{error:#}", error = error), cx)
                    }
                }
            });
        })
        .detach();
    }

    pub(in crate::desktop) fn insert_transferred_instance(
        &mut self,
        mut instance: Instance,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if store::load_instance_contents(&mut instance, &mut self.library) != 0 {
            self.notify_warning(tr!("部分实例内容读取失败。"), cx);
        }

        if self.library.home.is_none() {
            self.library.home = Some(instance.id);
        }

        self.library.instances.insert(0, instance);
        self.instance_list
            .refresh(&self.library.instances, window, cx);
    }

    pub(in crate::desktop) fn pick_local_mods(
        &mut self,
        id: ItemId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.route != Route::Detail(id) || self.instance_busy(id) {
            return;
        }

        #[cfg(not(target_os = "android"))]
        self.pick_incoming(window, cx);
        #[cfg(target_os = "android")]
        self.pick_android_mods(id, window, cx);
    }

    #[cfg(target_os = "android")]
    fn pick_android_mods(&mut self, id: ItemId, window: &mut Window, cx: &mut Context<Self>) {
        let selected = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: !cfg!(target_os = "android"),
            prompt: Some(tr!("请选择本地模组文件").into()),
        });
        cx.spawn_in(window, async move |view, cx| {
            let sources = match selected.await {
                Ok(Ok(Some(paths))) => paths
                    .into_iter()
                    .map(source_from_picker)
                    .collect::<Result<Vec<_>>>(),
                Ok(Ok(None)) => Ok(Vec::new()),
                Ok(Err(_)) => Err(anyhow!(import_picker_error())),
                Err(_) => Err(anyhow!(tr!("无法打开文件选择器"))),
            };
            let _ = view.update_in(cx, |view, window, cx| {
                if view.route != Route::Detail(id)
                    || view.detail.tab != DetailTab::Mods
                    || view.instance_busy(id)
                {
                    return;
                }

                let Some(instance) = view.library.instance(id) else {
                    return;
                };

                let Some(directory) = instance.content_directory() else {
                    return;
                };

                match sources {
                    Ok(files) if !files.is_empty() => view.start_local_mods(
                        id,
                        migration::LocalMods {
                            directory: directory.to_owned(),
                            files,
                            loader: instance.loader,
                        },
                        window,
                        cx,
                    ),
                    Ok(_) => {}
                    Err(error) => view.notify_error(format!("{error:#}"), cx),
                }
            });
        })
        .detach();
    }
}
