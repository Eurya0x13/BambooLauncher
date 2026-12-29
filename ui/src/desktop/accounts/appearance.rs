mod grid;
mod library;
mod menu;
mod stage;
mod sync;

use super::*;
use crate::design_system::ButtonState;
use crate::minecraft::account::skin::{self, Change, Model, Wardrobe};
pub(super) use bamboo_ui_accounts::invalidate;
use bamboo_ui_player::{
    gallery::{
        CapePreview, Preview, Thumbnails, Tile, backup_names, cape_preview, gallery, load_cape,
    },
    player,
};
use gpui_kit::AppContext as _;
use gpui_kit::{App, Pixels, img};
use gpui_kit::{UniformListScrollHandle, px};

enum Data {
    Offline(Option<Model>),
    Online(Arc<Wardrobe>),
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
    pub(super) online: bool,
    data: Option<Data>,
    current: Option<Preview>,
    cape: Option<Uuid>,
    local_capes: Vec<(Uuid, String)>,
    cape_previews: HashMap<Uuid, Option<CapePreview>>,
    saving_cape: Option<Uuid>,
    trying_cape: Option<Uuid>,
    /// Wear the tried cape once the skin has been saved.
    cape_next: bool,
    columns: std::cell::Cell<usize>,
    skin_gesture: std::rc::Rc<std::cell::Cell<Option<Pixels>>>,
    cape_gesture: std::rc::Rc<std::cell::Cell<Option<Pixels>>>,
    skin_scroll: UniformListScrollHandle,
    cape_scroll: UniformListScrollHandle,
    editing_library: bool,
    loading_gallery: bool,
    loading_local_capes: bool,
    local_requests: std::cell::RefCell<std::collections::HashSet<Uuid>>,
    thumbnails: Entity<Thumbnails>,
    pending_pixels: Option<Arc<image::RgbaImage>>,
    tried_at: Option<Instant>,
    tiles: Vec<Tile>,
    pending: Option<usize>,
    player: Entity<player::Player>,
    refreshing: bool,
    stale: bool,
    busy: bool,
    error: Option<String>,
}

impl Form {
    // A Microsoft profile refresh reads the network, while a local skin import
    // writes only to the shared library. Neither should cancel the other.
    fn can_import(&self, skin: bool) -> bool {
        if self.editing_library {
            return false;
        }

        if skin {
            !self.loading_gallery && (!self.busy || self.refreshing)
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
        // Keep the selected pixels alive independently of scrolling the grid.
        self.pending_pixels = if let Some(i) = pending {
            let Some(atlas) = self.thumbnails.read(cx).pixels(&self.tiles[i].preview) else {
                return;
            };
            Some(atlas)
        } else {
            None
        };

        self.pending = pending;
        self.tried_at = pending
            .filter(|_| !cx.reduce_motion())
            .map(|_| Instant::now());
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

    fn request_local_cape(&self, id: Uuid, owner: gpui_kit::WeakEntity<AppShell>, cx: &App) {
        if self.online
            || self.cape_previews.contains_key(&id)
            || !self.local_requests.borrow_mut().insert(id)
        {
            return;
        }

        let key = self.key.clone();
        let work = cx
            .background_executor()
            .spawn(async move { cape_preview(skin::capes::local_texture(id).ok()?) });
        cx.spawn(async move |cx| {
            let preview = work.await;
            let _ = owner.update(cx, |view, cx| {
                let Some(f) = view.skin_form().filter(|f| Arc::ptr_eq(&key, &f.key)) else {
                    return;
                };
                if !f.local_requests.borrow_mut().remove(&id) {
                    return;
                }

                f.cape_previews.entry(id).or_insert(preview);
                if f.selected_cape() == Some(id) {
                    f.sync_player(cx);
                }

                cx.notify();
            });
        })
        .detach();
    }

    fn sync_player(&self, cx: &mut Context<AppShell>) {
        if let Some(id) = self.selected_cape() {
            self.request_local_cape(id, cx.weak_entity(), cx);
        }

        let skin = match self.pending.and_then(|i| self.tiles.get(i)) {
            Some(t) => self
                .pending_pixels
                .as_ref()
                .map(|a| (a, t.preview.skin.model)),
            None => self
                .current
                .as_ref()
                .and_then(|p| p.atlas.as_ref().map(|a| (a, p.skin.model))),
        };

        self.player.update(cx, |player, cx| {
            let cape = self
                .selected_cape()
                .and_then(|id| self.cape_previews.get(&id)?.as_ref())
                .map(|p| p.texture.clone());
            player.select(skin, cape, cx)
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
    fn prepare_appearance(
        &mut self,
        id: ItemId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(account) = self
            .library
            .accounts
            .iter()
            .find(|a| a.id == id && a.kind != AccountKind::External)
        else {
            return false;
        };

        let form = Form {
            import: None,
            key: Arc::new(()),
            uuid: account.uuid,
            online: account.kind == AccountKind::Microsoft,
            data: None,
            current: None,
            cape: None,
            local_capes: Vec::new(),
            cape_previews: HashMap::new(),
            saving_cape: None,
            trying_cape: None,
            cape_next: false,
            columns: std::cell::Cell::new(1),
            skin_gesture: Default::default(),
            cape_gesture: Default::default(),
            skin_scroll: UniformListScrollHandle::new(),
            cape_scroll: UniformListScrollHandle::new(),
            editing_library: false,
            loading_gallery: true,
            loading_local_capes: account.kind == AccountKind::Offline,
            local_requests: Default::default(),
            thumbnails: cx.new(|cx| Thumbnails::new(window, cx)),
            pending_pixels: None,
            tried_at: None,
            tiles: Vec::new(),
            pending: None,
            player: cx.new(|cx| player::Player::new(window, cx)),
            refreshing: true,
            stale: false,
            busy: false,
            error: None,
        };
        self.accounts.appearance = Some(form);
        true
    }

    pub(in crate::desktop) fn close_skins(&mut self) {
        self.accounts.appearance = None;
        self.accounts.view = AccountView::Current;
        self.accounts.workspace = ScrollHandle::new();
    }

    fn skin_form(&mut self) -> Option<&mut Form> {
        self.accounts.appearance.as_mut()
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
