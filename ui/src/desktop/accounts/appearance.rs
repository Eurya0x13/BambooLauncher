mod model;
mod player;
use super::*;
use crate::desktop::app_shell::Route;
use crate::minecraft::account::skin::{self, Change, Model, Skin, Wardrobe};
use gpui_kit::AppContext as _;
use gpui_kit::px;
use gpui_kit::{App, Asset, Image, ImageFormat, PathPromptOptions, Pixels, img};

// GPUI caches resolved images by launcher account id (including site identity).
// No network, file access, or skin projection runs in the render callback.
#[derive(Clone, Copy, Hash, Eq, PartialEq)]
enum Source {
    Cached(Uuid),
    Current(Uuid),
}

struct Head;
impl Asset for Head {
    type Source = Source;
    type Output = Option<Arc<Image>>;
    fn load(source: Source, _: &mut App) -> impl Future<Output = Self::Output> + Send + 'static {
        async move {
            use crate::minecraft::account::head;
            let png = match source {
                Source::Cached(id) => head::cached(id).or_else(|| head::fallback(id).ok()),
                Source::Current(id) => head::saved(id),
            }?;
            Some(Arc::new(Image::from_bytes(ImageFormat::Png, png)))
        }
    }
}

pub(super) fn invalidate(id: Uuid, cx: &mut App) {
    cx.remove_asset::<Head>(&Source::Cached(id));
    cx.remove_asset::<Head>(&Source::Current(id));
}

pub(in crate::desktop) fn head(
    account: &Account,
    size: Pixels,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let id = account.uuid;
    let current = window.use_asset::<Head>(&Source::Current(id), cx);
    let image = match current {
        Some(Some(image)) => Some(image),
        None if account.kind == AccountKind::Offline => None,
        _ => window.use_asset::<Head>(&Source::Cached(id), cx).flatten(),
    };
    div()
        .size(size)
        .flex_shrink_0()
        .children(image.map(|image| img(image).size_full()))
        .into_any_element()
}

#[derive(Clone)]
struct Preview {
    skin: Skin,
    views: Arc<Image>,
    atlas: Arc<image::RgbaImage>,
}
impl Preview {
    fn new(skin: Skin, cape: Option<&skin::CapeTexture>) -> anyhow::Result<Self> {
        Ok(Self {
            atlas: Arc::new(skin.rgba()?),
            views: Arc::new(Image::from_bytes(ImageFormat::Png, skin.preview(cape)?)),
            skin,
        })
    }
}
struct Tile {
    name: String,
    preview: Preview,
    local: bool,
}

fn gallery(cape: Option<&skin::CapeTexture>) -> anyhow::Result<Vec<Tile>> {
    let mut tiles = Vec::new();
    for (name, model) in [("Steve", Model::Classic), ("Alex", Model::Slim)] {
        tiles.push(Tile {
            name: name.into(),
            preview: Preview::new(Skin::builtin(model)?, cape)?,
            local: false,
        });
    }
    for entry in skin::library::entries()? {
        tiles.push(Tile {
            name: entry.name,
            preview: Preview::new(entry.skin, cape)?,
            local: true,
        });
    }
    Ok(tiles)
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
    current: Option<Preview>,
    cape: Option<Arc<skin::CapeTexture>>,
    tiles: Vec<Tile>,
    pending: Option<usize>,
    player: Entity<player::Player>,
    busy: bool,
    error: Option<String>,
}

impl Form {
    fn sync_player(&self, cx: &mut Context<AppShell>) {
        let preview = self
            .pending
            .and_then(|i| self.tiles.get(i))
            .map(|t| &t.preview)
            .or(self.current.as_ref());
        self.player.update(cx, |player, cx| {
            player.select(preview, self.cape.clone(), cx)
        });
    }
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
            current: None,
            cape: None,
            tiles: Vec::new(),
            pending: None,
            player: cx.new(|cx| player::Player::new(window, cx)),
            busy: false,
            error: None,
        };
        self.accounts.appearance = Some(form);
        self.navigate(Route::Skins, window, cx);
        self.load_appearance(None, cx);
    }

    pub(in crate::desktop) fn close_skins(&mut self) {
        self.accounts.appearance = None;
    }

    fn skin_form(&mut self) -> Option<&mut Form> {
        self.accounts.appearance.as_mut()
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
            let read = if online {
                skin::wardrobe(uuid).map(|wardrobe| {
                    let cape = wardrobe.active_cape().map(Arc::new);
                    let skin = if wardrobe.active_model().is_some() {
                        wardrobe.active_skin()
                    } else {
                        crate::minecraft::account::head::default_skin(uuid).ok()
                    };
                    let current = skin.and_then(|s| Preview::new(s, cape.as_deref()).ok());
                    (Data::Online(wardrobe), current, cape)
                })
            } else {
                skin::offline(uuid).map(|skin| {
                    let model = skin.as_ref().map(|s| s.model);
                    let current = skin
                        .or_else(|| crate::minecraft::account::head::default_skin(uuid).ok())
                        .and_then(|s| Preview::new(s, None).ok());
                    (Data::Offline(model), current, None)
                })
            };
            Ok::<_, anyhow::Error>(read.and_then(|(data, current, cape)| {
                let tiles = gallery(cape.as_deref())?;
                Ok((data, current, cape, tiles))
            }))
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
                match result {
                    Err(e) => form.error = Some(format!("{e:#}")),
                    Ok(read) => {
                        form.pending = None;
                        match read {
                            Ok((data, current, cape, tiles)) => {
                                form.tiles = tiles;
                                form.data = Some(data);
                                form.current = current;
                                form.cape = cape;
                                form.sync_player(cx);
                            }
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

    fn choose_skin(&mut self, model: Model, window: &Window, cx: &mut Context<Self>) {
        let Some(form) = self.skin_form().filter(|form| !form.busy) else {
            return;
        };
        form.busy = true;
        form.error = None;
        let key = form.key.clone();
        let cape = form.cape.clone();
        let selection = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(tr!("选择 PNG 皮肤").into()),
        });
        cx.spawn_in(window, async move |view, cx| {
            let result: anyhow::Result<Option<Tile>> = async {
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
                        let entry = skin::library::Entry::import(path, model)?;
                        Ok::<_, anyhow::Error>(Some(Tile {
                            name: entry.name,
                            preview: Preview::new(entry.skin, cape.as_deref())?,
                            local: true,
                        }))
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
                    Ok(Some(tile)) => {
                        form.tiles
                            .retain(|old| !old.local || old.preview.skin != tile.preview.skin);
                        form.pending = Some(form.tiles.len());
                        form.tiles.push(tile);
                        form.sync_player(cx);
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

    fn remove_skin_copy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.skin_form() else { return };
        let Some(index) = form.pending else { return };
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
                    .filter(|f| Arc::ptr_eq(&key, &f.key) && f.pending == Some(index))
                else {
                    return;
                };
                match entry.remove() {
                    Ok(()) => {
                        form.tiles.remove(index);
                        form.pending = None;
                        form.sync_player(cx);
                        form.error = None;
                    }
                    Err(err) => form.error = Some(err.to_string()),
                }
                cx.notify();
            },
        );
    }

    pub(in crate::desktop) fn skins_page(
        &self,
        layout: WorkspaceLayout,
        cx: &Context<Self>,
    ) -> PageScaffold {
        let mut page = PageScaffold::new("skin-library", tr!("皮肤库"), DESKTOP_MAIN_PADDING);
        let Some(form) = self.accounts.appearance.as_ref() else {
            return page;
        };
        let uuid = form.uuid;
        let back = Button::back("skins-back", tr!("返回账户")).on_click(cx.listener(
            move |view, _, window, cx| {
                view.navigate_back(Route::Accounts, window, cx);
                view.focus_account(uuid, window, cx);
            },
        ));
        if let Some(back) = page.place_back(back, layout.compact) {
            page = page.actions(back);
        }
        let mut body = column().gap(SPACE_S4).children(
            form.error
                .clone()
                .map(|e| status(e, StatusTone::Danger, cx)),
        );
        if form.busy {
            return page.body(body.child(status(tr!("正在处理角色外观…"), StatusTone::Active, cx)));
        }
        let Some(data) = &form.data else {
            return page.body(
                body.child(
                    Button::new("reload-skin", tr!("重试"))
                        .tile()
                        .on_click(cx.listener(|view, _, _, cx| view.load_appearance(None, cx))),
                ),
            );
        };
        let current = match data {
            Data::Offline(model) => *model,
            Data::Online(wardrobe) => wardrobe.active_model(),
        };
        let pending = form.pending.and_then(|idx| form.tiles.get(idx));
        let preview = pending.map(|tile| &tile.preview).or(form.current.as_ref());
        let label = if pending.is_some() {
            tr!("待应用皮肤")
        } else if current.is_some() {
            tr!("当前皮肤")
        } else {
            tr!("默认皮肤")
        };
        let active = match data {
            Data::Online(w) => w.capes.iter().find(|c| c.active()),
            _ => None,
        };
        let width = f32::from(layout.width) / self.appearance.ui_scale();
        let stacked = width < 720.;
        let left_width = (width * 0.4).clamp(290., 420.);
        let colors = palette(cx);
        let mut left = self
            .workspace_panel(cx)
            .when_else(
                stacked,
                |d| d.w_full(),
                |d| d.w(ui_length(px(left_width))).flex_shrink_0(),
            )
            .child(self.detail_section("01", tr!("角色预览"), cx))
            .child(
                row()
                    .justify_between()
                    .child(TEXT_H3.apply(div().min_w_0().truncate().child(form.name.clone())))
                    .child(
                        TEXT_LABEL
                            .apply(div().flex_shrink_0().text_color(colors.accent).child(label)),
                    ),
            )
            .child(
                column()
                    .w_full()
                    .items_center()
                    .gap(SPACE_S2)
                    .children(preview.map(|_| {
                        div()
                            .w_full()
                            .max_w(ui_length(px(284.)))
                            .child(form.player.clone())
                    }))
                    .when(preview.is_none(), |d| {
                        d.child(muted(tr!("暂时无法预览皮肤"), cx))
                    })
                    .children(
                        preview.map(|p| TEXT_CAPTION.apply(muted(model_label(p.skin.model), cx))),
                    )
                    .children(active.map(|cape| {
                        muted(
                            if form.cape.is_some() {
                                format!("{} - {}", tr!("披风"), cape.alias)
                            } else {
                                tr!("暂时无法预览披风").to_string()
                            },
                            cx,
                        )
                    })),
            )
            .child(
                TEXT_CAPTION.apply(
                    muted(
                        if form.online {
                            tr!("上传会修改此微软账户的 Minecraft 皮肤。")
                        } else {
                            tr!("仅本机可见，下次启动时生效。首次使用需下载皮肤组件。")
                        },
                        cx,
                    )
                    .whitespace_normal(),
                ),
            );
        if form.pending.is_some() {
            left = left.child(
                row()
                    .flex_wrap()
                    .child(
                        Button::new("cancel-skin", tr!("取消"))
                            .tile()
                            .variant(ButtonVariant::Ghost)
                            .on_click(cx.listener(|view, _, _, cx| {
                                if let Some(f) = view.skin_form() {
                                    f.pending = None;
                                    f.sync_player(cx);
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
                                .and_then(|f| f.pending.and_then(|i| f.tiles.get(i)))
                                .map(|t| t.preview.skin.clone())
                            {
                                view.load_appearance(Some(Change::Upload(skin)), cx);
                            }
                        })),
                    ),
            );
        } else if current.is_some() {
            left = left.child(
                Button::new("reset-skin", tr!("恢复默认皮肤"))
                    .tile()
                    .variant(ButtonVariant::Outline)
                    .on_click(
                        cx.listener(|view, _, _, cx| view.load_appearance(Some(Change::Reset), cx)),
                    ),
            );
        }
        let surface = self.appearance.workspace_surface(cx);
        let available = width
            - 2. * f32::from(DESKTOP_MAIN_PADDING)
            - if stacked { 0. } else { left_width + 16. };
        let columns = ((available - 20.) / 154.).floor().clamp(1., 5.) as u16;
        let selection = form.pending.or_else(|| {
            let current = form.current.as_ref()?;
            form.tiles
                .iter()
                .position(|tile| tile.preview.skin == current.skin)
        });
        let tiles = div().grid().grid_cols(columns).gap(SPACE_S3).children(
            form.tiles.iter().enumerate().map(|(index, tile)| {
                let selected = selection == Some(index);
                let content = column()
                    .items_center()
                    .w_full()
                    .gap(SPACE_S1)
                    .child(
                        img(tile.preview.views.clone())
                            .w(ui_length(px(110.)))
                            .h(ui_length(px(88.))),
                    )
                    .child(TEXT_LABEL.apply(div().max_w_full().truncate().child(tile.name.clone())))
                    .child(TEXT_CAPTION.apply(muted(model_label(tile.preview.skin.model), cx)));
                Button::with_content(("skin-choice", index), tile.name.clone(), content)
                    .tile()
                    .full_width()
                    .padding(SPACE_S2, SPACE_S3)
                    .variant(ButtonVariant::Outline)
                    .selected_on_panel(selected, surface)
                    .on_click(cx.listener(move |view, _, _, cx| {
                        if let Some(f) = view.skin_form() {
                            f.pending = Some(index);
                            f.sync_player(cx);
                            f.error = None;
                            cx.notify();
                        }
                    }))
            }),
        );
        let mut collection = self
            .workspace_panel(cx)
            .child(self.detail_section("02", tr!("皮肤库"), cx).children(
                pending.filter(|t| t.local).map(|_| {
                    Button::new("remove-library-skin", tr!("移出皮肤库"))
                        .tile()
                        .variant(ButtonVariant::Ghost)
                        .on_click(
                            cx.listener(|view, _, window, cx| view.remove_skin_copy(window, cx)),
                        )
                }),
            ))
            .child(tiles);
        collection =
            collection.child(
                row()
                    .flex_wrap()
                    .justify_between()
                    .pt(SPACE_S3)
                    .border_t(STROKE_DIVIDER)
                    .border_color(self.appearance.workspace_divider(cx))
                    .child(
                        column()
                            .gap(SPACE_S1)
                            .flex_1()
                            .min_w(ui_length(px(154.)))
                            .child(TEXT_LABEL.apply(div().child(tr!("导入皮肤"))))
                            .child(
                                TEXT_CAPTION.apply(
                                    muted(tr!("选择 PNG 皮肤，64×32 仅支持粗手臂。"), cx)
                                        .whitespace_normal(),
                                ),
                            ),
                    )
                    .child(row().flex_wrap().children(
                        [Model::Classic, Model::Slim].into_iter().enumerate().map(
                            |(index, model)| {
                                Button::new(("choose-skin", index), model_label(model))
                                    .tile()
                                    .variant(ButtonVariant::Outline)
                                    .on_click(cx.listener(move |view, _, window, cx| {
                                        view.choose_skin(model, window, cx)
                                    }))
                            },
                        ),
                    )),
            );
        let mut right = column()
            .gap(SPACE_S4)
            .when_else(stacked, |d| d.w_full(), |d| d.flex_1())
            .child(collection);
        if let Data::Online(wardrobe) = data {
            let mut capes =
                self.workspace_panel(cx)
                    .child(self.detail_section("03", tr!("披风"), cx));
            if wardrobe.capes.is_empty() {
                capes = capes.child(muted(tr!("此账户暂无披风。"), cx));
            }
            for (index, cape) in wardrobe.capes.iter().enumerate() {
                let id = cape.id;
                let active = cape.active();
                capes = capes.child(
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
            right = right.child(capes);
        }
        body = body.child(
            div()
                .flex()
                .gap(SPACE_S4)
                .items_start()
                .when(stacked, |d| d.flex_col())
                .child(left)
                .child(right),
        );
        page.body(body)
    }
}
