//! A wardrobe owns its rendered thumbnails, including their GPUI atlas tiles.
use super::Preview;
use crate::model;
use gpui_kit::{App, Context, RenderImage, Task, WeakEntity, Window};
use std::{
    cell::RefCell,
    collections::VecDeque,
    sync::{Arc, OnceLock},
};

// At most nine visible skins. Retain two more screens for a quick reversal.
// Each slot holds at most 144 KiB of BGRA plus 16 KiB of decoded skin pixels.
const LIMIT: usize = 27;

pub enum ThumbnailState {
    Loading,
    Ready(Arc<RenderImage>),
    Unavailable,
}

struct Thumbnail {
    atlas: Arc<image::RgbaImage>,
    frame: Arc<RenderImage>,
}

struct Slot {
    key: Arc<()>,
    image: Arc<OnceLock<Option<Thumbnail>>>,
    // Cancels a queued projection when its page or cache slot disappears.
    _load: Task<()>,
}

impl Slot {
    fn ready(&self) -> Option<&Thumbnail> {
        self.image.get()?.as_ref()
    }

    fn release(self, window: Option<&mut Window>, cx: &mut App) {
        if let Some(item) = self.ready() {
            cx.drop_image(item.frame.clone(), window);
        }
    }
}

fn touch<'a>(recent: &'a mut VecDeque<Slot>, key: &Arc<()>) -> Option<&'a Slot> {
    let i = recent.iter().position(|s| Arc::ptr_eq(&s.key, key))?;
    let slot = recent.remove(i)?;
    recent.push_back(slot);
    recent.back()
}

fn admit(recent: &mut VecDeque<Slot>, slot: Slot) -> Option<Slot> {
    recent.push_back(slot);
    if recent.len() > LIMIT {
        recent.pop_front()
    } else {
        None
    }
}

#[derive(Default)]
pub struct Thumbnails {
    recent: RefCell<VecDeque<Slot>>,
}

impl Thumbnails {
    pub fn new(window: &Window, cx: &mut Context<Self>) -> Self {
        cx.on_release_in(window, |cache, window, cx| {
            for item in cache.recent.get_mut().drain(..) {
                item.release(Some(window), cx);
            }
        })
        .detach();
        Self::default()
    }

    pub fn forget(&mut self, preview: &Preview, cx: &mut Context<Self>) {
        let recent = self.recent.get_mut();
        if let Some(i) = recent
            .iter()
            .position(|s| Arc::ptr_eq(&preview.key, &s.key))
            && let Some(slot) = recent.remove(i)
        {
            slot.release(None, cx);
        }
    }

    pub fn pixels(&self, preview: &Preview) -> Option<Arc<image::RgbaImage>> {
        preview.atlas.clone().or_else(|| {
            self.recent
                .borrow()
                .iter()
                .find(|s| Arc::ptr_eq(&s.key, &preview.key))?
                .ready()
                .map(|t| t.atlas.clone())
        })
    }

    pub fn image<T: 'static>(
        &self,
        preview: &Preview,
        owner: WeakEntity<T>,
        cx: &App,
    ) -> ThumbnailState {
        let mut recent = self.recent.borrow_mut();
        if let Some(item) = touch(&mut recent, &preview.key) {
            return match item.image.get() {
                Some(Some(t)) => ThumbnailState::Ready(t.frame.clone()),
                Some(None) => ThumbnailState::Unavailable,
                None => ThumbnailState::Loading,
            };
        }

        let image = Arc::new(OnceLock::new());
        let slot = Arc::downgrade(&image);
        let queued = slot.clone();
        let preview = preview.clone();
        let key = preview.key.clone();
        let job = cx.background_executor().spawn(async move {
            // A background worker can run before the foreground executor
            // processes cancellation. Don't decode an already evicted item.
            if queued.strong_count() == 0 {
                return None;
            }

            let atlas = match preview.atlas {
                Some(atlas) => atlas,
                None => Arc::new(preview.skin.rgba().ok()?),
            };
            let frame = model::thumbnail(&atlas, preview.skin.model);
            Some(Thumbnail {
                atlas,
                frame: Arc::new(RenderImage::new(vec![image::Frame::new(frame)])),
            })
        });
        let load = cx.spawn(async move |cx| {
            let result = job.await;
            if let Some(slot) = slot.upgrade() {
                let _ = slot.set(result);
                let _ = owner.update(cx, |_, cx| cx.notify());
            }
        });

        let entry = Slot {
            key,
            image,
            _load: load,
        };
        if let Some(old) = admit(&mut recent, entry)
            && let Some(item) = old.ready()
        {
            // Only the atlas release requires a mutable App after paint.
            // Let the slot and its queued job expire immediately.
            let frame = item.frame.clone();
            cx.spawn(async move |cx| cx.update(|cx| cx.drop_image(frame, None)))
                .detach();
        }
        ThumbnailState::Loading
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item() -> Slot {
        Slot {
            key: Arc::new(()),
            image: Arc::default(),
            _load: Task::ready(()),
        }
    }

    #[test]
    fn eviction_preserves_an_item_revisited_after_scrolling() {
        let mut items = VecDeque::new();
        for _ in 0..LIMIT {
            assert!(admit(&mut items, item()).is_none());
        }

        let first = items[0].key.clone();
        let second = items[1].key.clone();
        let worker = Arc::downgrade(&items[1].image);
        assert!(touch(&mut items, &first).is_some());
        let evicted = admit(&mut items, item()).unwrap();
        assert!(Arc::ptr_eq(&evicted.key, &second));
        drop(evicted);
        assert!(worker.upgrade().is_none());

        for _ in 0..1000 {
            assert!(admit(&mut items, item()).is_some());
        }

        assert_eq!(items.len(), LIMIT);
        assert!(touch(&mut items, &first).is_none());
    }
}
