use gpui_kit::PathPromptOptions;

use super::*;

enum Imported {
    Skin(Tile),
    Cape(Uuid, String, Option<CapePreview>),
}

impl AppShell {
    pub(super) fn open_skin_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self
            .skin_form()
            .filter(|f| f.can_import(true) && f.import.is_none())
        else {
            return;
        };

        let dialog = SkinImport {
            focus: cx.focus_handle().tab_stop(false),
            first: cx.focus_handle(),
            return_focus: window.focused(cx),
        };
        dialog.first.focus(window, cx);
        form.import = Some(dialog);
        cx.notify();
    }

    pub(in crate::desktop::accounts) fn dismiss_skin_import(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(dialog) = self.skin_form().and_then(|form| form.import.take()) else {
            return false;
        };

        if let Some(focus) = dialog.return_focus {
            focus.focus(window, cx);
        }

        cx.notify();
        true
    }

    pub(in crate::desktop::accounts) fn skin_import_dialog(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let dialog = self.accounts.appearance.as_ref()?.import.as_ref()?;
        let close = Button::icon_only("close-skin-import", tr!("关闭"), IconName::Close)
            .variant(ButtonVariant::Ghost)
            .on_click(cx.listener(|view, _, window, cx| {
                view.dismiss_skin_import(window, cx);
            }));
        let choices = [
            (
                Model::Classic,
                tr!("Steve 模型，支持 64×64 和 64×32 PNG 皮肤"),
            ),
            (Model::Slim, tr!("Alex 模型，支持 64×64 PNG 皮肤")),
        ];
        let rows = choices.into_iter().enumerate().map(|(i, (model, detail))| {
            dialog_item(
                ("choose-skin", i),
                IconName::Shirt,
                model_label(model),
                detail,
                cx,
            )
            .when(i == 0, |b| b.track_focus(&dialog.first))
            .on_click(cx.listener(move |view, _, window, cx| {
                if view.dismiss_skin_import(window, cx) {
                    view.choose_texture(Some(model), window, cx);
                }
            }))
        });
        let body = bamboo_ui_widgets::list::ListRow::group(rows, cx)
            .with_symbols()
            .build();
        let owner = cx.weak_entity();

        Some(
            FormDialog::new(tr!("导入皮肤"), &dialog.focus)
                .trailing(close)
                .render(
                    body,
                    move |window, cx| {
                        let _ = owner.update(cx, |view, cx| view.dismiss_skin_import(window, cx));
                    },
                    window,
                    cx,
                )
                .into_any_element(),
        )
    }

    pub(super) fn choose_texture(
        &mut self,
        model: Option<Model>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(form) = self.skin_form().filter(|f| f.can_import(model.is_some())) else {
            return;
        };

        form.editing_library = true;

        if !form.stale {
            form.error = None;
        }

        let key = form.key.clone();

        let selection = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(
                if model.is_some() {
                    tr!("选择 PNG 皮肤")
                } else {
                    tr!("导入披风")
                }
                .into(),
            ),
        });
        cx.spawn_in(window, async move |view, cx| {
            let result: anyhow::Result<Option<Imported>> = async {
                let Some(path) = selection.await??.and_then(|paths| paths.into_iter().next())
                else {
                    return Ok(None);
                };

                cx.background_executor()
                    .spawn(async move {
                        // SAF copies the document to a private import directory. Release
                        // that copy on either success or failure, never the original.
                        #[cfg(target_os = "android")]
                        let source =
                            crate::minecraft::world::WorldSource::from_document_picker(path)?;
                        #[cfg(target_os = "android")]
                        let path = source.path();
                        #[cfg(not(target_os = "android"))]
                        let path = path.as_path();

                        let Some(model) = model else {
                            let cape = skin::capes::import(path)?;
                            return Ok(Some(Imported::Cape(
                                cape.id,
                                cape.alias,
                                cape_preview(cape.texture),
                            )));
                        };

                        let entry = skin::library::Entry::import(path, model)?;

                        Ok::<_, anyhow::Error>(Some(Imported::Skin(Tile {
                            name: entry.name,
                            preview: Preview::new(entry.skin)?,
                            local: true,
                        })))
                    })
                    .await
            }
            .await;
            let _ = view.update_in(cx, |view, _, cx| {
                let Some(form) = view.skin_form().filter(|form| Arc::ptr_eq(&key, &form.key))
                else {
                    return;
                };

                form.editing_library = false;

                match result {
                    Ok(Some(Imported::Cape(id, alias, preview))) => {
                        let position =
                            if let Some(index) = form.local_capes.iter().position(|c| c.0 == id) {
                                form.local_capes[index].1 = alias;
                                index
                            } else {
                                form.local_capes.push((id, alias));
                                form.local_capes.len() - 1
                            };

                        form.cape_scroll.scroll_to_item(
                            position / form.columns.get(),
                            gpui_kit::ScrollStrategy::Center,
                        );
                        form.cape_previews.insert(id, preview);
                        form.trying_cape = (form.cape != Some(id)).then_some(id);
                        form.sync_player(cx);
                        form.player.update(cx, |p, cx| p.show_back(cx));
                    }
                    Ok(Some(Imported::Skin(tile))) => {
                        let index = if let Some(index) = form
                            .tiles
                            .iter()
                            .position(|t| t.preview.skin == tile.preview.skin)
                        {
                            if form.tiles[index].local {
                                form.tiles[index].name = tile.name;
                                form.tiles[index].preview.atlas = tile.preview.atlas;
                            }

                            index
                        } else {
                            form.tiles.push(tile);
                            form.tiles.len() - 1
                        };

                        let equipped = form.equipped_skin();
                        let pending = (equipped != Some(index)).then_some(index);

                        if pending.is_some() {
                            let position = index - usize::from(equipped.is_some_and(|i| i < index));
                            form.skin_scroll.scroll_to_item(
                                position / form.columns.get(),
                                gpui_kit::ScrollStrategy::Center,
                            );
                        }

                        form.preview_skin(pending, cx);
                    }
                    Ok(None) => {}
                    Err(e) => form.error = Some(format!("{e:#}")),
                }

                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn remove_local_cape(
        &mut self,
        id: Uuid,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(form) = self.skin_form() else { return };
        let Some((_, name)) = form.local_capes.iter().find(|c| c.0 == id) else {
            return;
        };

        if form.cape == Some(id) {
            return;
        }

        let name = name.clone();
        let key = form.key.clone();
        self.confirm(
            tr!("移出披风库"),
            tr_format!("移除「{}」的本地披风副本？原文件不受影响。", name),
            Vec::new(),
            tr!("移除"),
            ButtonVariant::Danger,
            window,
            cx,
            move |view, _, cx| {
                let Some(form) = view.skin_form().filter(|f| {
                    Arc::ptr_eq(&key, &f.key)
                        && !f.write_locked()
                        && !f.online
                        && f.cape != Some(id)
                        && f.local_capes.iter().any(|c| c.0 == id)
                }) else {
                    return;
                };

                form.busy = true;
                let task = cx
                    .background_executor()
                    .spawn(async move { skin::capes::remove(id) });
                cx.spawn(async move |view, cx| {
                    let result = task.await;
                    let _ = view.update(cx, |view, cx| {
                        let Some(f) = view.skin_form().filter(|f| Arc::ptr_eq(&key, &f.key)) else {
                            return;
                        };

                        f.busy = false;

                        match result {
                            Ok(()) => {
                                f.local_capes.retain(|c| c.0 != id);
                                f.local_requests.borrow_mut().remove(&id);
                                f.cape_previews.remove(&id);

                                if f.trying_cape == Some(id) {
                                    f.trying_cape = None;
                                    f.sync_player(cx);
                                }

                                f.error = None;
                            }
                            Err(e) => f.error = Some(e.to_string()),
                        }

                        cx.notify();
                    });
                })
                .detach();
                cx.notify();
            },
        );
    }

    pub(super) fn remove_skin_copy(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(form) = self.skin_form() else { return };
        if form.equipped_skin() == Some(index) {
            return;
        }

        let Some(tile) = form.tiles.get(index).filter(|tile| tile.local) else {
            return;
        };

        let entry = skin::library::Entry {
            name: tile.name.clone(),
            skin: tile.preview.skin.clone(),
        };
        let key = form.key.clone();

        self.confirm(
            tr!("移出皮肤库"),
            tr_format!(
                "移除「{}」的本地副本？原文件和已穿戴的皮肤不受影响。",
                entry.name
            ),
            Vec::new(),
            tr!("移除"),
            ButtonVariant::Danger,
            window,
            cx,
            move |view, _, cx| {
                let Some(form) = view
                    .skin_form()
                    .filter(|f| Arc::ptr_eq(&key, &f.key) && f.equipped_skin() != Some(index))
                else {
                    return;
                };

                if form.editing_library
                    || form.busy
                    || !form
                        .tiles
                        .get(index)
                        .is_some_and(|tile| tile.preview.skin == entry.skin)
                {
                    return;
                }

                form.editing_library = true;
                let job = cx
                    .background_executor()
                    .spawn(async move { entry.remove() });
                cx.spawn(async move |view, cx| {
                    let result = job.await;
                    let _ = view.update(cx, |view, cx| {
                        let Some(form) = view.skin_form().filter(|f| Arc::ptr_eq(&f.key, &key))
                        else {
                            return;
                        };

                        form.editing_library = false;

                        match result {
                            Ok(()) => {
                                let removed = form.tiles.remove(index);
                                form.thumbnails
                                    .update(cx, |cache, cx| cache.forget(&removed.preview, cx));
                                let removed_preview = form.pending == Some(index);
                                form.pending = selection_after_removal(form.pending, index);

                                if removed_preview {
                                    form.pending_pixels = None;
                                    form.sync_player(cx);
                                }

                                if !form.stale {
                                    form.error = None;
                                }
                            }
                            Err(err) => form.error = Some(err.to_string()),
                        }

                        cx.notify();
                    });
                })
                .detach();
                cx.notify();
            },
        );
    }
}
