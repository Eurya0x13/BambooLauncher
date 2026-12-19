mod grid;
mod menu;
mod model;
mod player;
use super::*;
use crate::design_system::ButtonState;
use crate::desktop::app_shell::Route;
use crate::minecraft::account::skin::{self, Change, Model, Skin, Wardrobe};
use gpui_kit::AppContext as _;
use gpui_kit::{App, Asset, Image, ImageFormat, PathPromptOptions, Pixels, img};
use gpui_kit::{UniformListScrollHandle, px};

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
    thumbnail: Arc<grid::Thumbnail>,
    atlas: Arc<image::RgbaImage>,
}
impl Preview {
    fn new(skin: Skin) -> anyhow::Result<Self> {
        let atlas = skin.rgba()?;
        Ok(Self::decoded(skin, atlas))
    }

    fn decoded(skin: Skin, atlas: image::RgbaImage) -> Self {
        Self {
            atlas: Arc::new(atlas),
            thumbnail: Default::default(),
            skin,
        }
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

fn builtin_preview(model: Model) -> anyhow::Result<Preview> {
    use std::sync::OnceLock;

    static CLASSIC: OnceLock<Preview> = OnceLock::new();
    static SLIM: OnceLock<Preview> = OnceLock::new();
    let slot = match model {
        Model::Classic => &CLASSIC,
        Model::Slim => &SLIM,
    };

    if let Some(preview) = slot.get() {
        return Ok(preview.clone());
    }

    let preview = Preview::new(Skin::builtin(model)?)?;

    Ok(slot.get_or_init(|| preview).clone())
}

fn gallery() -> anyhow::Result<Vec<Tile>> {
    let mut tiles = Vec::new();
    for (name, model) in [("Steve", Model::Classic), ("Alex", Model::Slim)] {
        tiles.push(Tile {
            name: name.into(),
            preview: builtin_preview(model)?,
            local: false,
        });
    }

    let builtin_count = tiles.len();
    let entries = skin::library::previews()?;
    let mut names = backup_names(
        entries
            .iter()
            .filter_map(|(e, _)| e.name.parse().ok())
            .collect(),
    );

    for (mut entry, atlas) in entries {
        // An imported copy of a bundled skin must not create a second slot.
        if tiles[..builtin_count]
            .iter()
            .any(|tile| tile.preview.skin == entry.skin)
        {
            continue;
        }

        // Older copies used "account · YYYY-MM-DD HH:MM:SS". Only shorten their display label.
        if let Some((_, stamp)) = entry.name.rsplit_once(" · ")
            && stamp.len() == 19
            && chrono::NaiveDateTime::parse_from_str(stamp, "%Y-%m-%d %H:%M:%S").is_ok()
        {
            entry.name = names.next().unwrap();
        }

        tiles.push(Tile {
            name: entry.name,
            preview: Preview::decoded(entry.skin, atlas),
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

pub(super) struct SkinImport {
    focus: FocusHandle,
    first: FocusHandle,
    return_focus: Option<FocusHandle>,
}

pub(super) struct Form {
    pub(super) import: Option<SkinImport>,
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
    columns: std::cell::Cell<usize>,
    skin_gesture: std::rc::Rc<std::cell::Cell<Option<Pixels>>>,
    cape_gesture: std::rc::Rc<std::cell::Cell<Option<Pixels>>>,
    skin_scroll: UniformListScrollHandle,
    cape_scroll: UniformListScrollHandle,
    editing_library: bool,
    loading_gallery: bool,
    loading_local_capes: bool,
    tiles: Vec<Tile>,
    pending: Option<usize>,
    player: Entity<player::Player>,
    refreshing: bool,
    stale: bool,
    busy: bool,
    error: Option<String>,
}

impl Form {
    // The equipped skin occupies the preview, never a second slot in the grid.
    fn gallery_pending(&self) -> bool {
        self.loading_gallery || (self.refreshing && self.current.is_none())
    }

    // A Microsoft profile refresh reads the network, while a local skin import
    // writes only to the shared library. Neither should cancel the other.
    fn can_import(&self, skin: bool) -> bool {
        if self.editing_library {
            return false;
        }

        if skin {
            !self.gallery_pending() && (!self.busy || self.refreshing)
        } else {
            !self.online && !self.busy && !self.refreshing && !self.loading_local_capes
        }
    }

    fn write_locked(&self) -> bool {
        self.busy || self.refreshing || self.stale || self.editing_library
    }

    fn equipped_skin(&self) -> Option<usize> {
        let current = self.current.as_ref()?;

        self.tiles
            .iter()
            .position(|t| t.preview.skin == current.skin)
    }

    fn preview_skin(&mut self, pending: Option<usize>, cx: &mut Context<AppShell>) {
        self.pending = pending;
        self.player.update(cx, |player, cx| player.try_skin(cx));
        self.sync_player(cx);

        if !self.stale {
            self.error = None;
        }

        cx.notify();
    }

    fn selected_cape(&self) -> Option<Uuid> {
        self.trying_cape.or(self.cape)
    }

    fn load_capes(
        &self,
        cache_only: bool,
        mut first: Option<(Uuid, gpui_kit::Task<Option<CapePreview>>)>,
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

                    // Another request can have completed between prefetch and this snapshot.
                    let task = match first.take() {
                        Some((prefetched, task)) if prefetched == id => task,
                        _ if cache_only => executor.spawn(async move {
                            source.cached_cape(id).and_then(cape_preview)
                        }),
                        _ => executor.spawn(async move { load_cape(&source, id) }),
                    };
                    async move { (id, task.await) }
                })
                .buffer_unordered(3);

            while let Some((id, preview)) = requests.next().await {
                if view
                    .update(cx, |view, cx| {
                        let form = view.skin_form().filter(|f| Arc::ptr_eq(&key, &f.key))?;

                        // A later sync may have replaced or removed this cape on the same page.
                        if !matches!(&form.data, Some(Data::Online(current)) if Arc::ptr_eq(current, &wardrobe)) {
                            return None;
                        }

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

fn selection_after_removal(selected: Option<usize>, removed: usize) -> Option<usize> {
    selected
        .filter(|i| *i != removed)
        .map(|i| i - usize::from(i > removed))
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
            import: None,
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
            columns: std::cell::Cell::new(1),
            skin_gesture: Default::default(),
            cape_gesture: Default::default(),
            skin_scroll: UniformListScrollHandle::new(),
            cape_scroll: UniformListScrollHandle::new(),
            editing_library: false,
            loading_gallery: true,
            loading_local_capes: account.kind == AccountKind::Offline,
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

    pub(in crate::desktop) fn leave_skins(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let uuid = self.accounts.appearance.as_ref().map(|form| form.uuid);
        self.navigate_back(Route::Accounts, window, cx);

        if let Some(uuid) = uuid {
            self.focus_account(uuid, window, cx);
        }
    }

    fn skin_form(&mut self) -> Option<&mut Form> {
        self.accounts.appearance.as_mut()
    }

    fn toggle_cape(&mut self, id: Uuid, cx: &mut Context<Self>) {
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
    fn prime_appearance(&mut self, cx: &mut Context<Self>) {
        let Some(form) = self.skin_form() else { return };

        let key = form.key.clone();
        let uuid = form.uuid;
        let online = form.online;
        let executor = cx.background_executor().clone();

        if !online {
            self.load_appearance(None, cx);
        }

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
                        Ok(items) => {
                            for (id, alias, preview) in items {
                                f.local_capes.push((id, alias));
                                f.cape_previews.insert(id, preview);
                            }
                        }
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

    fn load_appearance(&mut self, action: Option<Change>, cx: &mut Context<Self>) {
        let Some(form) = self.skin_form().filter(|form| {
            !form.busy && (action.is_none() || (!form.write_locked() && !form.loading_gallery))
        }) else {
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
                    }
                }

                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn open_skin_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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

    pub(super) fn dismiss_skin_import(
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

    pub(super) fn skin_import_dialog(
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
        let body = column()
            .gap(SPACE_S2)
            .children(choices.into_iter().enumerate().map(|(i, (model, detail))| {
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
            }));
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

    fn choose_texture(&mut self, model: Option<Model>, window: &Window, cx: &mut Context<Self>) {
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

    fn remove_local_cape(&mut self, id: Uuid, window: &mut Window, cx: &mut Context<Self>) {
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

    fn remove_skin_copy(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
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
                                form.tiles.remove(index);
                                let removed_preview = form.pending == Some(index);
                                form.pending = selection_after_removal(form.pending, index);

                                if removed_preview {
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

    pub(in crate::desktop) fn skins_page(
        &self,
        layout: WorkspaceLayout,
        safe_height: Pixels,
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
        let write_locked = form.write_locked() || form.loading_gallery;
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
        let height = f32::from(safe_height) / self.appearance.ui_scale();
        let short = height < 620.;
        let stacked = width < if short { 560. } else { 720. };

        let left_width = (width * if height < 440. { 0.38 } else { 0.4 })
            .clamp(if short { 210. } else { 290. }, 420.);

        if short {
            page = page
                .header_padding(SPACE_S2, SPACE_S2)
                .body_bottom(SPACE_S1);
        }

        let colors = palette(cx);
        let mut left = self
            .workspace_panel(cx)
            .when(short, |panel| panel.p(SPACE_S2).gap(SPACE_S1))
            .when_else(
                stacked,
                |d| d.w_full(),
                |d| d.w(ui_length(px(left_width))).flex_shrink_0(),
            )
            .child(
                self.detail_section("01", tr!("角色预览"), cx)
                    .flex_nowrap()
                    .child(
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
                        let placeholder = div()
                            .w_full()
                            .h(ui_length(px(player::stage_height(height) + 36.)))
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

        let available = width
            - 2. * f32::from(DESKTOP_MAIN_PADDING)
            - if stacked { 0. } else { left_width + 16. };

        let right = self.libraries(form, available, height, stacked, cx);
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
    use super::{backup_names, selection_after_removal};

    #[test]
    fn removing_a_sibling_keeps_the_same_preview() {
        assert_eq!(selection_after_removal(Some(3), 1), Some(2));
        assert_eq!(selection_after_removal(Some(3), 4), Some(3));
        assert_eq!(selection_after_removal(Some(3), 3), None);
        assert_eq!(selection_after_removal(None, 1), None);
    }

    #[test]
    fn short_backup_names_skip_existing_numbers() {
        let mut names = backup_names([2, 4].into_iter().collect());
        assert_eq!(names.next().as_deref(), Some("01"));
        assert_eq!(names.next().as_deref(), Some("03"));
        assert_eq!(names.nth(95).as_deref(), Some("100"));
    }
}
