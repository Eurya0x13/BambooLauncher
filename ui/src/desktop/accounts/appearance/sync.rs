use super::*;

impl AppShell {
    pub(super) fn toggle_cape(&mut self, id: Uuid, cx: &mut Context<Self>) {
        let Some(form) = self.skin_form().filter(|f| !f.write_locked()) else {
            return;
        };

        if form.selected_cape() != Some(id) {
            return;
        }

        let wardrobe = match &form.data {
            Some(Data::Online(w)) => Some(w.clone()),
            Some(Data::Offline(_)) if form.local_capes.iter().any(|c| c.0 == id) => None,
            _ => return,
        };
        let uuid = form.uuid;
        let key = form.key.clone();
        let previous = form.cape;
        let next = (previous != Some(id)).then_some(id);

        form.busy = true;
        form.saving_cape = Some(id);
        form.error = None;
        form.trying_cape = None;
        form.cape = next;
        form.sync_player(cx);
        cx.notify();
        let job = cx.background_executor().spawn(async move {
            match wardrobe {
                Some(w) => w.change_cape(next),
                None => skin::capes::equip(uuid, next),
            }
        });
        cx.spawn(async move |view, cx| {
            let result = job.await;
            let _ = view.update(cx, |view, cx| {
                let Some(form) = view.skin_form().filter(|f| Arc::ptr_eq(&key, &f.key)) else {
                    return;
                };

                form.busy = false;
                form.saving_cape = None;

                if let Err(error) = result {
                    form.cape = previous;
                    form.sync_player(cx);
                    form.error = Some(format!("{error:#}"));
                }

                cx.notify();
            });
        })
        .detach();
    }

    // Commit local results independently of authentication and remote textures.
    pub(super) fn prime_appearance(&mut self, cx: &mut Context<Self>) {
        let Some(form) = self.skin_form() else { return };

        let key = form.key.clone();
        let uuid = form.uuid;
        let online = form.online;
        let executor = cx.background_executor().clone();

        if !online {
            self.load_appearance(None, cx);
        }

        let gallery_job = executor.spawn(async { gallery() });
        let local = (!online).then(|| executor.spawn(async { skin::capes::catalog() }));
        let cache = executor.spawn(async move {
            if !online {
                return None;
            }

            let wardrobe = skin::cached_wardrobe(uuid)?;
            let skin = if wardrobe.active_model().is_some() {
                wardrobe.cached_skin()
            } else {
                crate::minecraft::account::head::default_skin(uuid).ok()
            };

            let current = skin.and_then(|s| Preview::new(s).ok());

            Some((Arc::new(wardrobe), current))
        });
        let gallery_key = key.clone();

        cx.spawn(async move |view, cx| {
            let tiles = gallery_job.await;
            let _ = view.update(cx, |view, cx| {
                let Some(f) = view
                    .skin_form()
                    .filter(|f| Arc::ptr_eq(&gallery_key, &f.key))
                else {
                    return;
                };

                f.loading_gallery = false;

                match tiles {
                    Ok(tiles) => f.tiles = tiles,
                    Err(error) => f.error = Some(error.to_string()),
                }

                cx.notify();
            });
        })
        .detach();
        cx.spawn(async move |view, cx| {
            let local = match local {
                Some(job) => Some(job.await),
                None => None,
            };
            let cached = cache.await;
            let _ = view.update(cx, |view, cx| {
                let Some(f) = view.skin_form().filter(|f| Arc::ptr_eq(&key, &f.key)) else {
                    return;
                };

                if let Some(result) = local {
                    f.loading_local_capes = false;

                    match result {
                        Ok(items) => f.local_capes = items,
                        Err(e) => f.error = Some(e.to_string()),
                    }
                }

                if !online {
                    if f.selected_cape().is_some() {
                        f.sync_player(cx);
                    }

                    cx.notify();
                    return;
                }

                if let Some((wardrobe, current)) = cached {
                    f.cape = wardrobe.capes.iter().find(|c| c.active()).map(|c| c.id);
                    f.data = Some(Data::Online(wardrobe));
                    f.current = current;

                    if f.pending.is_some() && f.pending == f.equipped_skin() {
                        f.pending = None;
                        f.pending_pixels = None;
                    }

                    f.stale = true;
                    f.sync_player(cx);
                    f.load_capes(true, None, cx);
                }

                view.load_appearance(None, cx);
            });
        })
        .detach();
    }

    pub(super) fn load_appearance(&mut self, action: Option<Change>, cx: &mut Context<Self>) {
        let Some(form) = self.skin_form().filter(|form| {
            !form.busy && (action.is_none() || (!form.write_locked() && !form.loading_gallery))
        }) else {
            return;
        };

        form.busy = true;

        // A failed first sync has no cached data. Clear its error when retrying too.
        if action.is_some() || form.data.is_some() || form.stale {
            form.error = None;
        }

        let key = form.key.clone();
        let uuid = form.uuid;
        let online = form.online;
        let changing = action.is_some();
        let executor = cx.background_executor().clone();

        form.refreshing = !changing;
        let cached = match &form.data {
            Some(Data::Online(previous)) => Some((
                previous.clone(),
                form.cape_previews
                    .iter()
                    .filter_map(|(id, p)| p.is_some().then_some(*id))
                    .collect::<Vec<_>>(),
            )),
            _ => None,
        };
        let changes_skin = matches!(action, Some(Change::Upload(_) | Change::Reset));

        // Keep the exact texture shown to the player. A later profile refresh may
        // already point to the replacement, even if that refresh fails locally.
        let previous = form
            .current
            .as_ref()
            .filter(|preview| {
                online
                    && changes_skin
                    && matches!(&form.data, Some(Data::Online(w)) if w.active_model().is_some())
                    && !form
                        .tiles
                        .iter()
                        .any(|tile| !tile.local && tile.preview.skin == preview.skin)
            })
            .map(|preview| skin::library::Entry {
                name: backup_names(
                    form.tiles
                        .iter()
                        .filter_map(|tile| tile.name.parse().ok())
                        .collect(),
                )
                .next()
                .unwrap(),
                skin: preview.skin.clone(),
            });
        let job = cx.background_executor().spawn(async move {
            if let Some(entry) = &previous {
                entry
                    .preserve()
                    .map_err(|e| e.context(tr!("无法备份当前正版皮肤，未修改账户。")))?;
            }

            if let Some(change) = action {
                if online {
                    skin::change(uuid, change)?;
                } else {
                    let skin = match change {
                        Change::Upload(skin) => Some(skin),
                        Change::Reset => None,
                        _ => anyhow::bail!(tr!("离线账户无法修改官方披风。")),
                    };
                    store::update_accounts(|users| users.set_skin(uuid, skin))?;
                }
            }

            // A failed read after a successful write must not replay the upload.
            let read = if online {
                skin::wardrobe(uuid).map(|wardrobe| {
                    let cape = wardrobe.capes.iter().find(|c| c.active()).map(|c| c.id);
                    let wardrobe = Arc::new(wardrobe);
                    let first = cape
                        .filter(|id| {
                            !cached.as_ref().is_some_and(|(old, ids)| {
                                ids.contains(id) && wardrobe.same_cape(old, *id)
                            })
                        })
                        .map(|id| {
                            let source = wardrobe.clone();
                            (id, executor.spawn(async move { load_cape(&source, id) }))
                        });

                    let skin = if wardrobe.active_model().is_some() {
                        wardrobe.active_skin()
                    } else {
                        crate::minecraft::account::head::default_skin(uuid).ok()
                    };

                    let current = skin.and_then(|s| Preview::new(s).ok());

                    if current.is_some() {
                        wardrobe.remember();
                    }

                    (Data::Online(wardrobe), current, cape, first)
                })
            } else {
                skin::offline_profile(uuid).map(|profile| {
                    let skin = profile.skin;
                    let model = skin.as_ref().map(|s| s.model);
                    let current = skin
                        .or_else(|| crate::minecraft::account::head::default_skin(uuid).ok())
                        .and_then(|s| Preview::new(s).ok());

                    (Data::Offline(model), current, profile.cape, None)
                })
            };

            Ok::<_, anyhow::Error>((read, previous))
        });

        cx.spawn(async move |view, cx| {
            let result = job.await;
            let _ = view.update(cx, |view, cx| {
                // Saving can finish after leaving the page.
                if changes_skin && result.is_ok() {
                    invalidate(uuid, cx);
                    cx.notify();
                }

                let Some(form) = view.skin_form().filter(|form| Arc::ptr_eq(&form.key, &key))
                else {
                    return;
                };

                form.busy = false;
                form.refreshing = false;
                let cape_next = std::mem::take(&mut form.cape_next) && result.is_ok();

                match result {
                    Err(e) => {
                        form.stale = !changing || form.stale;
                        form.error = Some(format!("{e:#}"));
                    }
                    Ok((read, previous)) => {
                        if let Some(entry) = previous
                            && !form.tiles.iter().any(|t| t.preview.skin == entry.skin)
                            && let Some(preview) = form.current.clone()
                        {
                            form.tiles.push(Tile {
                                name: entry.name,
                                preview,
                                local: true,
                            });
                        }

                        if changing {
                            form.pending_pixels = None;
                            // Keep the previous skin in the clicked slot after a successful swap.
                            if let (Some(old), Some(new)) =
                                (form.equipped_skin(), form.pending.take())
                            {
                                form.tiles.swap(old, new);
                            }
                        }

                        match read {
                            Ok((data, current, cape, first)) => {
                                if let (Some(Data::Online(old)), Data::Online(new)) =
                                    (&form.data, &data)
                                {
                                    form.cape_previews.retain(|id, _| new.same_cape(old, *id));
                                    form.trying_cape = form.trying_cape.filter(|id| {
                                        Some(*id) != cape && new.capes.iter().any(|c| c.id == *id)
                                    });
                                }

                                form.stale = current.is_none();

                                if let Some(preview) = current {
                                    if form.current.as_ref().is_none_or(|p| p.skin != preview.skin)
                                    {
                                        form.current = Some(preview);
                                    }

                                    if form.pending.is_some()
                                        && form.pending == form.equipped_skin()
                                    {
                                        form.pending = None;
                                        form.pending_pixels = None;
                                    }
                                } else {
                                    form.error = Some(tr!("暂时无法预览皮肤").into());
                                }

                                form.data = Some(data);
                                form.cape = cape;
                                form.load_capes(false, first, cx);
                            }
                            Err(e) => {
                                form.stale = true;
                                form.error = Some(format!("{e:#}"));
                            }
                        }

                        form.sync_player(cx);

                        if changing {
                            if form.stale {
                                view.notify_warning(tr!("正在同步已提交的外观，请稍后重试。"), cx);
                            } else {
                                view.notify_success(tr!("已更新角色外观"), cx);
                            }
                        }

                        if cape_next
                            && let Some(id) = view.skin_form().and_then(|form| form.trying_cape)
                        {
                            view.toggle_cape(id, cx);
                        }
                    }
                }

                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}
