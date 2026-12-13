use super::*;
use crate::minecraft::account::skin::{self, Change, Model, Skin, Wardrobe};
use gpui_kit::{App, Asset, Image, ImageFormat, PathPromptOptions, Pixels, img};

// GPUI caches resolved images by launcher account id (including site identity).
// No network, file access, or skin projection runs in the render callback.
pub(super) struct Head;
impl Asset for Head {
    type Source = Uuid;
    type Output = Option<Arc<Image>>;
    fn load(id: Uuid, _: &mut App) -> impl Future<Output = Self::Output> + Send + 'static {
        async move {
            use crate::minecraft::account::head;
            let png = head::saved(id).or_else(|| head::fallback(id).ok())?;
            Some(Arc::new(Image::from_bytes(ImageFormat::Png, png)))
        }
    }
}

pub(super) fn head(id: Uuid, size: Pixels, window: &mut Window, cx: &mut App) -> AnyElement {
    let image = window.use_asset::<Head>(&id, cx).flatten();
    div()
        .size(size)
        .flex_shrink_0()
        .children(image.map(|image| img(image).size_full()))
        .into_any_element()
}

struct Preview {
    skin: Skin,
    face: Arc<Image>,
}
impl Preview {
    fn new(skin: Skin) -> anyhow::Result<Self> {
        Ok(Self {
            face: Arc::new(Image::from_bytes(ImageFormat::Png, skin.portrait()?)),
            skin,
        })
    }
}
enum Data {
    Offline(Option<Model>),
    Online(Wardrobe),
}
pub(super) struct Form {
    key: Arc<()>,
    uuid: Uuid,
    name: String,
    pub(super) online: bool,
    data: Option<Data>,
    pending: Option<Preview>,
    busy: bool,
    error: Option<String>,
}

fn model_label(model: Model) -> &'static str {
    match model {
        Model::Classic => tr!("粗手臂"),
        Model::Slim => tr!("细手臂"),
    }
}

impl AppShell {
    pub(super) fn open_appearance(
        &mut self,
        id: ItemId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(account) = self
            .library
            .accounts
            .iter()
            .find(|a| a.id == id && a.kind != AccountKind::External)
        else {
            return;
        };
        let form = Form {
            key: Arc::new(()),
            uuid: account.uuid,
            name: account.name.clone(),
            online: account.kind == AccountKind::Microsoft,
            data: None,
            pending: None,
            busy: false,
            error: None,
        };
        let mut editor = AccountEditor::new(self.accounts.row_focus[&id].clone(), window, cx);
        editor.step = AccountStep::Appearance;
        editor.appearance = Some(form);
        editor.focus.focus(window, cx);
        self.accounts.editor = Some(editor);
        self.load_appearance(None, cx);
    }

    fn skin_form(&mut self) -> Option<&mut Form> {
        self.accounts.editor.as_mut()?.appearance.as_mut()
    }

    fn load_appearance(&mut self, action: Option<Change>, cx: &mut Context<Self>) {
        let Some(form) = self.skin_form().filter(|form| !form.busy) else {
            return;
        };
        form.busy = true;
        form.error = None;
        let key = form.key.clone();
        let uuid = form.uuid;
        let online = form.online;
        let changing = action.is_some();
        let changes_skin = matches!(action, Some(Change::Upload(_) | Change::Reset));
        let job = cx.background_executor().spawn(async move {
            if let Some(change) = action {
                if online {
                    skin::change(uuid, change)?;
                } else {
                    let skin = match change {
                        Change::Upload(skin) => Some(skin),
                        Change::Reset => None,
                        _ => anyhow::bail!(tr!("离线账户不支持披风操作。")),
                    };
                    if skin.is_some() {
                        skin::prepare_offline()?;
                    }
                    store::update_accounts(|users| users.set_skin(uuid, skin))?;
                }
            }
            // A failed read after a successful write must not replay the upload.
            Ok::<_, anyhow::Error>(if online {
                skin::wardrobe(uuid).map(Data::Online)
            } else {
                skin::offline(uuid).map(|skin| Data::Offline(skin.map(|s| s.model)))
            })
        });
        cx.spawn(async move |view, cx| {
            let result = job.await;
            let _ = view.update(cx, |view, cx| {
                // Saving can finish after the dialog was closed.
                if changes_skin && result.is_ok() {
                    cx.remove_asset::<Head>(&uuid);
                    cx.notify();
                }
                let Some(form) = view.skin_form().filter(|form| Arc::ptr_eq(&form.key, &key))
                else {
                    return;
                };
                form.busy = false;
                match result {
                    Err(e) => form.error = Some(format!("{e:#}")),
                    Ok(read) => {
                        form.pending = None;
                        match read {
                            Ok(data) => form.data = Some(data),
                            Err(e) => {
                                form.data = None;
                                form.error = Some(format!("{e:#}"));
                            }
                        }
                        if changing {
                            view.notify_success(tr!("已更新角色外观"), cx);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn choose_skin(
        &mut self,
        model: Model,
        builtin: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(form) = self.skin_form().filter(|form| !form.busy) else {
            return;
        };
        form.busy = true;
        form.error = None;
        let key = form.key.clone();
        let selection = (!builtin).then(|| {
            cx.prompt_for_paths(PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some(tr!("选择 PNG 皮肤").into()),
            })
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = async {
                let Some(selection) = selection else {
                    return cx
                        .background_executor()
                        .spawn(async move { Preview::new(Skin::builtin(model)?).map(Some) })
                        .await;
                };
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
                        Preview::new(Skin::load(path, model)?).map(Some)
                    })
                    .await
            }
            .await;
            let _ = view.update_in(cx, |view, _, cx| {
                let Some(form) = view.skin_form().filter(|form| Arc::ptr_eq(&key, &form.key))
                else {
                    return;
                };
                form.busy = false;
                match result {
                    Ok(Some(preview)) => form.pending = Some(preview),
                    Ok(None) => {}
                    Err(e) => form.error = Some(format!("{e:#}")),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn appearance_form(
        &self,
        form: &Form,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut body = column()
            .gap(SPACE_S2)
            .child(TEXT_H3.apply(div().child(form.name.clone())))
            .children(
                form.error
                    .clone()
                    .map(|e| status(e, StatusTone::Danger, cx)),
            );
        if form.busy {
            return body
                .child(status(tr!("正在处理角色外观…"), StatusTone::Active, cx))
                .into_any_element();
        }
        let Some(data) = &form.data else {
            return body
                .child(
                    Button::new("reload-skin", tr!("重试"))
                        .tile()
                        .on_click(cx.listener(|view, _, _, cx| view.load_appearance(None, cx))),
                )
                .into_any_element();
        };
        let current = match data {
            Data::Offline(model) => *model,
            Data::Online(wardrobe) => wardrobe.active_model(),
        };
        let size = SPACE_S8 + SPACE_S6;
        let portrait = if let Some(preview) = &form.pending {
            img(preview.face.clone()).size(size).into_any_element()
        } else {
            head(form.uuid, size, window, cx)
        };
        body = body.child(row().gap(SPACE_S2).child(portrait).child(muted(
            if let Some(p) = form.pending.as_ref() {
                format!("{} - {}", tr!("待应用皮肤"), model_label(p.skin.model))
            } else if let Some(model) = current {
                format!("{} - {}", tr!("当前皮肤"), model_label(model))
            } else {
                tr!("默认皮肤").to_owned()
            },
            cx,
        )));
        body = body
            .child(muted(
                if form.online {
                    tr!("上传会修改此微软账户的 Minecraft 皮肤。")
                } else {
                    tr!("仅本机可见，下次启动时生效。首次使用需下载皮肤组件。")
                },
                cx,
            ))
            .when(!form.online, |body| {
                body.child(
                    row()
                        .flex_wrap()
                        .child(muted(tr!("内置皮肤"), cx))
                        .children(
                            [("Steve", Model::Classic), ("Alex", Model::Slim)]
                                .into_iter()
                                .enumerate()
                                .map(|(index, (name, model))| {
                                    Button::new(("builtin-skin", index), name)
                                        .tile()
                                        .variant(ButtonVariant::Outline)
                                        .on_click(cx.listener(move |view, _, window, cx| {
                                            view.choose_skin(model, true, window, cx)
                                        }))
                                }),
                        ),
                )
            })
            .child(muted(tr!("选择 PNG 皮肤，64×32 仅支持粗手臂。"), cx))
            .child(
                row().flex_wrap().children(
                    [Model::Classic, Model::Slim]
                        .into_iter()
                        .enumerate()
                        .map(|(index, model)| {
                            Button::new(("choose-skin", index), model_label(model))
                                .variant(ButtonVariant::Outline)
                                .tile()
                                .on_click(cx.listener(move |view, _, window, cx| {
                                    view.choose_skin(model, false, window, cx)
                                }))
                        }),
                ),
            );
        if form.pending.is_some() {
            body = body.child(
                row()
                    .flex_wrap()
                    .child(
                        Button::new("cancel-skin", tr!("取消"))
                            .tile()
                            .variant(ButtonVariant::Ghost)
                            .on_click(cx.listener(|view, _, _, cx| {
                                if let Some(f) = view.skin_form() {
                                    f.pending = None;
                                    f.error = None;
                                    cx.notify();
                                }
                            })),
                    )
                    .child(
                        Button::new(
                            "apply-skin",
                            if form.online {
                                tr!("上传皮肤")
                            } else {
                                tr!("保存皮肤")
                            },
                        )
                        .tile()
                        .variant(ButtonVariant::Primary)
                        .on_click(cx.listener(|view, _, _, cx| {
                            if let Some(skin) = view
                                .skin_form()
                                .and_then(|f| f.pending.as_ref())
                                .map(|p| p.skin.clone())
                            {
                                view.load_appearance(Some(Change::Upload(skin)), cx);
                            }
                        })),
                    ),
            );
            return body.into_any_element();
        }
        if current.is_some() {
            body = body.child(
                Button::new("reset-skin", tr!("恢复默认皮肤"))
                    .tile()
                    .variant(ButtonVariant::Outline)
                    .on_click(
                        cx.listener(|view, _, _, cx| view.load_appearance(Some(Change::Reset), cx)),
                    ),
            );
        }
        if let Data::Online(wardrobe) = data {
            body = body.child(TEXT_H3.apply(div().child(tr!("披风"))));
            if wardrobe.capes.is_empty() {
                body = body.child(muted(tr!("此账户暂无披风。"), cx));
            }
            for (index, cape) in wardrobe.capes.iter().enumerate() {
                let id = cape.id;
                let active = cape.active();
                body = body.child(
                    row()
                        .justify_between()
                        .child(div().child(cape.alias.clone()))
                        .child(
                            Button::new(
                                ("toggle-cape", index),
                                if active {
                                    tr!("隐藏披风")
                                } else {
                                    tr!("穿戴披风")
                                },
                            )
                            .variant(ButtonVariant::Outline)
                            .tile()
                            .on_click(cx.listener(
                                move |view, _, _, cx| {
                                    view.load_appearance(
                                        Some(if active {
                                            Change::Hide
                                        } else {
                                            Change::Wear(id)
                                        }),
                                        cx,
                                    )
                                },
                            )),
                        ),
                );
            }
        }
        body.into_any_element()
    }
}
