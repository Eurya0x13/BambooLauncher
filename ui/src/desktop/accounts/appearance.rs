mod model;
mod player;
use super::*;
use crate::design_system::ButtonState;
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
    views: Arc<gpui_kit::RenderImage>,
    atlas: Arc<image::RgbaImage>,
}
impl Preview {
    fn new(skin: Skin) -> anyhow::Result<Self> {
        let atlas = Arc::new(skin.rgba()?);
        let frame = model::thumbnail(&atlas, skin.model);
        Ok(Self {
            atlas,
            views: Arc::new(gpui_kit::RenderImage::new(vec![image::Frame::new(frame)])),
            skin,
        })
    }
}
struct Tile {
    name: String,
    preview: Preview,
    local: bool,
}

// Imported files keep their names, including numeric ones.
fn backup_names(taken: std::collections::HashSet<usize>) -> impl Iterator<Item = String> {
    (1usize..)
        .filter(move |n| !taken.contains(n))
        .map(|n| format!("{n:02}"))
}

fn gallery() -> anyhow::Result<Vec<Tile>> {
    let mut tiles = Vec::new();
    for (name, model) in [("Steve", Model::Classic), ("Alex", Model::Slim)] {
        tiles.push(Tile {
            name: name.into(),
            preview: Preview::new(Skin::builtin(model)?)?,
            local: false,
        });
    }
    let entries = skin::library::entries()?;
    let mut names = backup_names(entries.iter().filter_map(|e| e.name.parse().ok()).collect());
    for mut entry in entries {
        // Older copies used "account · YYYY-MM-DD HH:MM:SS". Only shorten their display label.
        if let Some((_, stamp)) = entry.name.rsplit_once(" · ")
            && stamp.len() == 19
            && chrono::NaiveDateTime::parse_from_str(stamp, "%Y-%m-%d %H:%M:%S").is_ok()
        {
            entry.name = names.next().unwrap();
        }
        tiles.push(Tile {
            name: entry.name,
            preview: Preview::new(entry.skin)?,
            local: true,
        });
    }
    Ok(tiles)
}

enum Imported {
    Skin(Tile),
    Cape(Uuid, String, Option<CapePreview>),
}

enum Data {
    Offline(Option<Model>),
    Online(Arc<Wardrobe>),
}
fn load_cape(source: &Wardrobe, id: Uuid) -> Option<CapePreview> {
    cape_preview(source.cape_texture(id)?)
}

fn cape_preview(texture: skin::CapeTexture) -> Option<CapePreview> {
    let texture = Arc::new(texture);
    let image = Arc::new(Image::from_bytes(
        ImageFormat::Png,
        texture.thumbnail().ok()?,
    ));
    Some(CapePreview { texture, image })
}

struct CapePreview {
    texture: Arc<skin::CapeTexture>,
    image: Arc<Image>,
}

pub(super) struct Form {
    key: Arc<()>,
    uuid: Uuid,
    name: String,
    pub(super) online: bool,
    data: Option<Data>,
    current: Option<Preview>,
    cape: Option<Uuid>,
    local_capes: Vec<(Uuid, String)>,
    cape_previews: HashMap<Uuid, Option<CapePreview>>,
    saving_cape: Option<Uuid>,
    trying_cape: Option<Uuid>,
    tiles: Vec<Tile>,
    pending: Option<usize>,
    player: Entity<player::Player>,
    refreshing: bool,
    stale: bool,
    busy: bool,
    error: Option<String>,
}

impl Form {
    fn equipped_skin(&self) -> Option<usize> {
        let current = self.current.as_ref()?;
        self.tiles
            .iter()
            .position(|t| t.preview.skin == current.skin)
    }

    // While trying a skin, the same slot returns to the equipped texture.
    // Keep the underlying library intact until the change has succeeded.
    fn skin_choices(&self) -> impl Iterator<Item = (usize, &str, &Preview)> {
        let equipped = self.equipped_skin();
        self.tiles.iter().enumerate().filter_map(move |(i, tile)| {
            if self
                .current
                .as_ref()
                .is_some_and(|p| p.skin == tile.preview.skin)
            {
                return None;
            }
            if self.pending == Some(i)
                && let Some(current) = &self.current
            {
                let name = equipped
                    .map(|idx| self.tiles[idx].name.as_str())
                    .unwrap_or(&self.name);
                return Some((i, name, current));
            }
            Some((i, tile.name.as_str(), &tile.preview))
        })
    }

    fn selected_skin(&self) -> Option<usize> {
        self.pending.or_else(|| self.equipped_skin())
    }

    fn selected_cape(&self) -> Option<Uuid> {
        self.trying_cape.or(self.cape)
    }

    fn load_capes(
        &self,
        mut first: Option<gpui_kit::Task<Option<CapePreview>>>,
        cx: &mut Context<AppShell>,
    ) {
        let Some(Data::Online(wardrobe)) = &self.data else {
            return;
        };
        let mut ids: Vec<_> = wardrobe
            .capes
            .iter()
            .map(|c| c.id)
            .filter(|id| !matches!(self.cape_previews.get(id), Some(Some(_))))
            .collect();
        ids.sort_by_key(|id| Some(*id) != self.cape);
        let key = self.key.clone();
        let wardrobe = wardrobe.clone();
        let executor = cx.background_executor().clone();
        cx.spawn(async move |view, cx| {
            use futures_util::{StreamExt, stream};
            let mut requests = stream::iter(ids)
                .map(|id| {
                    let source = wardrobe.clone();
                    let task = first
                        .take()
                        .unwrap_or_else(|| executor.spawn(async move { load_cape(&source, id) }));
                    async move { (id, task.await) }
                })
                .buffer_unordered(3);
            while let Some((id, preview)) = requests.next().await {
                if view
                    .update(cx, |view, cx| {
                        let form = view.skin_form().filter(|f| Arc::ptr_eq(&key, &f.key))?;
                        form.cape_previews.insert(id, preview);
                        if form.selected_cape() == Some(id) {
                            form.sync_player(cx);
                        }
                        cx.notify();
                        Some(())
                    })
                    .ok()
                    .flatten()
                    .is_none()
                {
                    break;
                }
            }
        })
        .detach();
    }

    fn sync_player(&self, cx: &mut Context<AppShell>) {
        let preview = self
            .pending
            .and_then(|i| self.tiles.get(i))
            .map(|t| &t.preview)
            .or(self.current.as_ref());
        self.player.update(cx, |player, cx| {
            let cape = self
                .selected_cape()
                .and_then(|id| self.cape_previews.get(&id)?.as_ref())
                .map(|p| p.texture.clone());
            player.select(preview, cape, cx)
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
            local_capes: Vec::new(),
            cape_previews: HashMap::new(),
            saving_cape: None,
            trying_cape: None,
            tiles: Vec::new(),
            pending: None,
            player: cx.new(|cx| player::Player::new(window, cx)),
            refreshing: true,
            stale: false,
            busy: false,
            error: None,
        };
        self.accounts.appearance = Some(form);
        self.navigate(Route::Skins, window, cx);
        self.prime_appearance(cx);
    }

    pub(in crate::desktop) fn close_skins(&mut self) {
        self.accounts.appearance = None;
    }

    fn skin_form(&mut self) -> Option<&mut Form> {
        self.accounts.appearance.as_mut()
    }

    fn toggle_cape(&mut self, id: Uuid, cx: &mut Context<Self>) {
        let Some(form) = self.skin_form().filter(|f| !f.busy) else {
            return;
        };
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
    fn prime_appearance(&mut self, cx: &mut Context<Self>) {
        let Some(form) = self.skin_form() else { return };
        let key = form.key.clone();
        let uuid = form.uuid;
        let online = form.online;
        let executor = cx.background_executor().clone();
        let gallery_job = executor.spawn(async { gallery() });
        let local = (!online).then(|| {
            executor.spawn(async {
                Ok::<_, anyhow::Error>(
                    skin::capes::entries()?
                        .into_iter()
                        .map(|c| (c.id, c.alias, cape_preview(c.texture)))
                        .collect::<Vec<_>>(),
                )
            })
        });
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
            let mut capes = HashMap::new();
            for cape in &wardrobe.capes {
                if let Some(preview) = wardrobe.cached_cape(cape.id).and_then(cape_preview) {
                    capes.insert(cape.id, Some(preview));
                }
            }
            Some((Arc::new(wardrobe), current, capes))
        });
        cx.spawn(async move |view, cx| {
            let tiles = gallery_job.await;
            let _ = view.update(cx, |view, cx| {
                let Some(f) = view.skin_form().filter(|f| Arc::ptr_eq(&key, &f.key)) else {
                    return;
                };
                match tiles {
                    Ok(tiles) => f.tiles = tiles,
                    Err(error) => f.error = Some(error.to_string()),
                }
                cx.notify();
            });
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
                    match result {
                        Ok(items) => {
                            for (id, alias, preview) in items {
                                f.local_capes.push((id, alias));
                                f.cape_previews.insert(id, preview);
                            }
                        }
                        Err(e) => f.error = Some(e.to_string()),
                    }
                }
                if let Some((wardrobe, current, capes)) = cached {
                    f.cape = wardrobe.capes.iter().find(|c| c.active()).map(|c| c.id);
                    f.cape_previews = capes;
                    f.data = Some(Data::Online(wardrobe));
                    f.current = current;
                    f.stale = true;
                    f.sync_player(cx);
                }
                view.load_appearance(None, cx);
            });
        })
        .detach();
    }

    fn load_appearance(&mut self, action: Option<Change>, cx: &mut Context<Self>) {
        let Some(form) = self.skin_form().filter(|form| !form.busy) else {
            return;
        };
        form.busy = true;
        if action.is_some() || form.data.is_some() {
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
                            executor.spawn(async move { load_cape(&source, id) })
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
                                    form.trying_cape = form
                                        .trying_cape
                                        .filter(|id| new.capes.iter().any(|c| c.id == *id));
                                }
                                form.stale = current.is_none();
                                if let Some(preview) = current {
                                    form.current = Some(preview);
                                    if form
                                        .pending
                                        .and_then(|idx| form.tiles.get(idx))
                                        .is_some_and(|tile| {
                                            form.current
                                                .as_ref()
                                                .is_some_and(|p| p.skin == tile.preview.skin)
                                        })
                                    {
                                        form.pending = None;
                                    }
                                } else {
                                    form.error = Some(tr!("暂时无法预览皮肤").into());
                                }
                                form.data = Some(data);
                                form.cape = cape;
                                form.load_capes(first, cx);
                            }
                            Err(e) => {
                                form.stale = true;
                                form.error = Some(format!("{e:#}"));
                            }
                        }
                        form.sync_player(cx);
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

    fn choose_texture(&mut self, model: Option<Model>, window: &Window, cx: &mut Context<Self>) {
        let Some(form) = self.skin_form().filter(|form| !form.busy) else {
            return;
        };
        form.busy = true;
        form.error = None;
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
                form.busy = false;
                match result {
                    Ok(Some(Imported::Cape(id, alias, preview))) => {
                        form.local_capes.retain(|c| c.0 != id);
                        form.local_capes.push((id, alias));
                        form.cape_previews.insert(id, preview);
                        form.trying_cape = (form.cape != Some(id)).then_some(id);
                        form.sync_player(cx);
                        form.player.update(cx, |p, cx| p.show_back(cx));
                    }
                    Ok(Some(Imported::Skin(tile))) => {
                        form.tiles
                            .retain(|old| !old.local || old.preview.skin != tile.preview.skin);
                        form.pending = (!form
                            .current
                            .as_ref()
                            .is_some_and(|p| p.skin == tile.preview.skin))
                        .then_some(form.tiles.len());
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

    fn remove_local_cape(&mut self, id: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.skin_form() else { return };
        let key = form.key.clone();
        self.confirm(
            tr!("移出披风库"),
            tr!("移除这件披风的本地副本？原文件不受影响。").into(),
            Vec::new(),
            tr!("移除"),
            ButtonVariant::Danger,
            window,
            cx,
            move |view, _, cx| {
                let Some(form) = view
                    .skin_form()
                    .filter(|f| Arc::ptr_eq(&key, &f.key) && !f.busy && !f.online)
                else {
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
                                f.cape_previews.remove(&id);
                                f.trying_cape = None;
                                f.error = None;
                                f.sync_player(cx);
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

    fn remove_skin_copy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.skin_form() else { return };
        let Some(index) = form.selected_skin() else {
            return;
        };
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
                    .filter(|f| Arc::ptr_eq(&key, &f.key) && f.selected_skin() == Some(index))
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
        window: &Window,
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
        if form.stale && !form.refreshing {
            body = body.child(
                Button::new("reload-skin", tr!("重试"))
                    .tile()
                    .on_click(cx.listener(|view, _, _, cx| view.load_appearance(None, cx))),
            );
        }
        let current = match &form.data {
            Some(Data::Offline(model)) => *model,
            Some(Data::Online(wardrobe)) => wardrobe.active_model(),
            None => None,
        };
        let locked = form.busy && !form.refreshing && form.saving_cape.is_none();
        let write_locked = form.busy || form.refreshing || form.stale;
        let pending = form.pending.and_then(|idx| form.tiles.get(idx));
        let preview = pending.map(|tile| &tile.preview).or(form.current.as_ref());
        let label = if let Some(tile) = pending {
            tile.name.as_str()
        } else if form.refreshing {
            tr!("正在同步外观…")
        } else if form.stale && form.current.is_some() {
            tr!("上次同步")
        } else if current.is_some() {
            tr!("当前皮肤")
        } else {
            tr!("默认皮肤")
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
            .child(
                self.detail_section("01", tr!("角色预览"), cx).child(
                    TEXT_LABEL.apply(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_color(colors.accent)
                            .child(label.to_owned()),
                    ),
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
                        let height = f32::from(window.viewport_size().height) * 16.
                            / f32::from(window.rem_size());
                        let placeholder = div()
                            .w_full()
                            .h(ui_length(px((height - 282.).clamp(128., 284.) + 36.)))
                            .flex()
                            .items_center()
                            .justify_center();
                        d.child(if form.refreshing {
                            placeholder.child(loading_spinner(ICON_MEDIUM, cx))
                        } else {
                            placeholder.child(muted(tr!("暂时无法预览皮肤"), cx))
                        })
                    }),
            )
            .child(
                TEXT_CAPTION.apply(
                    muted(
                        if form.online {
                            tr!("上传会修改此微软账户的 Minecraft 皮肤。")
                        } else {
                            tr!("仅本机可见，下次启动时生效。")
                        },
                        cx,
                    )
                    .whitespace_normal(),
                ),
            );
        if pending.is_some() {
            left = left.child(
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
                .state(ButtonState::disabled_if(write_locked))
                .on_click(cx.listener(|view, _, _, cx| {
                    if let Some(skin) = view
                        .skin_form()
                        .and_then(|f| f.pending.and_then(|i| f.tiles.get(i)))
                        .map(|t| t.preview.skin.clone())
                    {
                        view.load_appearance(Some(Change::Upload(skin)), cx);
                    }
                })),
            );
        } else if current.is_some() {
            left = left.child(
                Button::new("reset-skin", tr!("恢复默认皮肤"))
                    .state(ButtonState::disabled_if(write_locked))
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
        let selection = form.selected_skin();
        let tiles =
            div()
                .grid()
                .grid_cols(columns)
                .gap(SPACE_S3)
                .children(form.skin_choices().map(|(index, name, preview)| {
                    let name = name.to_owned();
                    let restore = form.pending == Some(index) && form.current.is_some();
                    let content = column()
                        .items_center()
                        .w_full()
                        .gap(SPACE_S1)
                        .child(img(preview.views.clone()).size(ui_length(px(100.))))
                        .child(TEXT_LABEL.apply(div().max_w_full().truncate().child(name.clone())))
                        .child(TEXT_CAPTION.apply(muted(
                            if restore {
                                tr!("当前皮肤")
                            } else {
                                model_label(preview.skin.model)
                            },
                            cx,
                        )));
                    Button::with_content(("skin-choice", index), name, content)
                        .state(ButtonState::disabled_if(locked))
                        .tile()
                        .full_width()
                        .padding(SPACE_S2, SPACE_S3)
                        .variant(ButtonVariant::Outline)
                        .selected_on_panel(form.pending == Some(index), surface)
                        .on_click(cx.listener(move |view, _, _, cx| {
                            if let Some(f) = view.skin_form() {
                                f.pending = (f.pending != Some(index)).then_some(index);
                                f.sync_player(cx);
                                if !f.stale {
                                    f.error = None;
                                }
                                cx.notify();
                            }
                        }))
                }));
        let mut collection = self
            .workspace_panel(cx)
            .child(
                self.detail_section("02", tr!("皮肤库"), cx)
                    .child(TEXT_LABEL.apply(div().min_w_0().truncate().child(form.name.clone())))
                    .children(
                        selection
                            .and_then(|idx| form.tiles.get(idx))
                            .filter(|t| t.local)
                            .map(|_| {
                                Button::new("remove-library-skin", tr!("移出皮肤库"))
                                    .state(ButtonState::disabled_if(locked))
                                    .tile()
                                    .variant(ButtonVariant::Ghost)
                                    .on_click(cx.listener(|view, _, window, cx| {
                                        view.remove_skin_copy(window, cx)
                                    }))
                            }),
                    ),
            )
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
                                    .state(ButtonState::disabled_if(form.busy || form.refreshing))
                                    .tile()
                                    .variant(ButtonVariant::Outline)
                                    .on_click(cx.listener(move |view, _, window, cx| {
                                        view.choose_texture(Some(model), window, cx)
                                    }))
                            },
                        ),
                    )),
            );
        let mut right = column()
            .gap(SPACE_S4)
            .when_else(stacked, |d| d.w_full(), |d| d.flex_1())
            .child(collection);
        if form.online && form.data.is_none() && form.refreshing {
            right = right.child(
                self.workspace_panel(cx)
                    .child(self.detail_section("03", tr!("披风库"), cx))
                    .child(loading_spinner(ICON_MEDIUM, cx)),
            );
        }
        if let Some(data) = &form.data {
            let items: Vec<_> = match data {
                Data::Online(w) => w.capes.iter().map(|c| (c.id, &c.alias)).collect(),
                Data::Offline(_) => form
                    .local_capes
                    .iter()
                    .map(|(id, name)| (*id, name))
                    .collect(),
            };
            let choice = form
                .selected_cape()
                .filter(|id| items.iter().any(|c| c.0 == *id))
                .or_else(|| items.first().map(|c| c.0));
            let heading = self
                .detail_section("03", tr!("披风库"), cx)
                .children(choice.map(|id| {
                    Button::new(
                        "toggle-cape",
                        if form.cape == Some(id) {
                            tr!("隐藏披风")
                        } else {
                            tr!("穿戴披风")
                        },
                    )
                    .variant(ButtonVariant::Outline)
                    .tile()
                    .size(ControlSize::Small)
                    .state(if form.saving_cape.is_some() {
                        ButtonState::Loading
                    } else {
                        ButtonState::disabled_if(write_locked)
                    })
                    .on_click(cx.listener(move |view, _, _, cx| view.toggle_cape(id, cx)))
                }));
            let mut capes = self.workspace_panel(cx).child(heading);
            if items.is_empty() && form.online {
                capes = capes.child(muted(tr!("此账户暂无披风。"), cx));
            } else if !items.is_empty() {
                capes = capes.child(div().grid().grid_cols(columns).gap(SPACE_S3).children(
                    items.into_iter().enumerate().map(|(index, (id, alias))| {
                        let thumbnail = div()
                            .size(ui_length(px(100.)))
                            .flex()
                            .items_center()
                            .justify_center();
                        let thumbnail = match form.cape_previews.get(&id) {
                            Some(Some(p)) => thumbnail.child(
                                img(p.image.clone())
                                    .w(ui_length(px(50.)))
                                    .h(ui_length(px(80.))),
                            ),
                            Some(None) => thumbnail.child(
                                TEXT_CAPTION
                                    .apply(muted(tr!("暂时无法预览披风"), cx))
                                    .whitespace_normal(),
                            ),
                            None => thumbnail.child(loading_spinner(ICON_MEDIUM, cx)),
                        };
                        let caption = if form.cape == Some(id) {
                            tr!("已穿戴")
                        } else if form.trying_cape == Some(id) {
                            tr!("试穿中")
                        } else {
                            " "
                        };
                        let content = column()
                            .items_center()
                            .w_full()
                            .gap(SPACE_S1)
                            .child(thumbnail)
                            .child(
                                TEXT_LABEL
                                    .apply(div().max_w_full().truncate().child(alias.clone())),
                            )
                            .child(TEXT_CAPTION.apply(muted(caption, cx)));
                        Button::with_content(("cape-choice", index), alias.clone(), content)
                            .tile()
                            .full_width()
                            .padding(SPACE_S2, SPACE_S3)
                            .variant(ButtonVariant::Outline)
                            .selected_on_panel(choice == Some(id), surface)
                            .state(ButtonState::disabled_if(
                                locked || form.saving_cape.is_some(),
                            ))
                            .on_click(cx.listener(move |view, _, _, cx| {
                                if let Some(f) =
                                    view.skin_form().filter(|f| !f.busy || f.refreshing)
                                {
                                    f.trying_cape = (f.cape != Some(id)
                                        && f.trying_cape != Some(id))
                                    .then_some(id);
                                    f.sync_player(cx);
                                    f.player.update(cx, |player, cx| player.show_back(cx));
                                    cx.notify();
                                }
                            }))
                    }),
                ));
            }
            if !form.online {
                capes = capes.child(
                    row()
                        .flex_wrap()
                        .justify_between()
                        .gap(SPACE_S2)
                        .child(TEXT_CAPTION.apply(
                            muted(tr!("64×32 PNG，仅本机离线游戏可见。"), cx).whitespace_normal(),
                        ))
                        .child(
                            row()
                                .flex_wrap()
                                .gap(SPACE_S2)
                                .children(choice.filter(|id| Some(*id) != form.cape).map(|id| {
                                    Button::new("remove-local-cape", tr!("移出披风库"))
                                        .tile()
                                        .variant(ButtonVariant::Ghost)
                                        .state(ButtonState::disabled_if(write_locked))
                                        .on_click(cx.listener(move |v, _, w, cx| {
                                            v.remove_local_cape(id, w, cx)
                                        }))
                                }))
                                .child(
                                    Button::new("import-cape", tr!("导入披风"))
                                        .tile()
                                        .variant(ButtonVariant::Outline)
                                        .state(ButtonState::disabled_if(write_locked))
                                        .on_click(
                                            cx.listener(|v, _, w, cx| {
                                                v.choose_texture(None, w, cx)
                                            }),
                                        ),
                                ),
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

#[cfg(test)]
mod tests {
    use super::backup_names;
    #[test]
    fn short_backup_names_skip_existing_numbers() {
        let mut names = backup_names([2, 4].into_iter().collect());
        assert_eq!(names.next().as_deref(), Some("01"));
        assert_eq!(names.next().as_deref(), Some("03"));
        assert_eq!(names.nth(95).as_deref(), Some("100"));
    }
}
