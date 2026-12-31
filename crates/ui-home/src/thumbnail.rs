//! GPUI snaps both edges of an image to the pixel grid. Animating those edges
//! separately makes a small model walk sideways and change size in whole steps.
//! Move the cached shelf image vertically after layout, leaving its raster and size unchanged.
pub mod assembly;
mod raster;

use std::{
    sync::{Arc, Mutex},
    time::Instant,
};

use bamboo_design::design_system::{palette, skeleton_pulse, tokens::MOTION_FADE_IN};
use gpui_kit::{
    App, Bounds, ElementId, IntoElement, ParentElement as _, PathBuilder, RenderImage, RenderOnce,
    Styled, Window, canvas, div, point, px, size,
};
#[cfg(test)]
use image::RgbaImage;

use crate::terrain::World;

use raster::{Levels, Pose};

/// Called on the background executor only for an explicit inspection.
pub fn closeup(world: World, night: bool) -> Arc<RenderImage> {
    let mut image = match world {
        World::Island { seed, biome } => crate::terrain::generator::paint(seed, biome, night, true),
        _ => {
            image::load_from_memory_with_format(world.still(night, false), image::ImageFormat::WebP)
                .expect("bundled landscape")
                .into_rgba8()
        }
    };
    for pixel in image.pixels_mut() {
        pixel.0.swap(0, 2);
    }

    Arc::new(RenderImage::new(vec![image::Frame::new(image)]))
}

/// Letterbox the full plate inside the available area. Intrinsic asset
/// dimensions must not expand the sheet on a short window.
pub fn fitted(image: Arc<RenderImage>) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let pixels = image.size(0);
            let aspect = pixels.width.0 as f32 / pixels.height.0 as f32;
            let w = bounds.size.width.min(bounds.size.height * aspect);
            let h = w / aspect;
            let dest = Bounds::new(bounds.center() - point(w * 0.5, h * 0.5), size(w, h));
            let _ = window.paint_image(dest, dest, Default::default(), image, 0, false);
        },
    )
    .absolute()
    .inset_0()
}

pub(crate) use raster::clear;

impl Pose {
    fn alternate_lighting(self) -> Self {
        Self {
            night: !self.night,
            ..self
        }
    }
}

#[derive(Default)]
struct SlotCache {
    ready: Option<(Pose, Arc<RenderImage>)>,
    reveal: Option<Instant>,
    pending: Option<Pose>,
    generation: u64,
    // Keep queued pixels with the slot so release can drop them before the worker runs.
    #[cfg(any(target_os = "android", test))]
    queued: Option<Arc<Levels>>,
    retired: Vec<Arc<RenderImage>>,
}

impl SlotCache {
    // Reuse a ready image during resize or relighting, but never flash a different island.
    fn visibility(&mut self, world: World, now: Instant, reduced: bool) -> Option<f32> {
        if !self
            .ready
            .as_ref()
            .is_some_and(|(pose, _)| pose.world == world)
        {
            self.reveal = None;
            return None;
        }
        let start = *self.reveal.get_or_insert(now);
        if reduced {
            return Some(1.);
        }
        let t = (now.saturating_duration_since(start).as_secs_f32() / MOTION_FADE_IN.as_secs_f32())
            .min(1.);
        Some(t * t * (3. - 2. * t))
    }

    // Pending holds the latest requested pose while a single worker
    // runs. Its completion refreshes the window to pick up any newer request.
    fn select(&mut self, pose: Pose) -> bool {
        if self.pending.is_some() {
            self.pending = Some(pose);
        }
        self.ready.as_ref().is_some_and(|(last, _)| *last == pose)
    }

    fn needs_levels(&mut self, pose: Pose) -> bool {
        #[cfg(target_os = "android")]
        if self.pending == Some(pose.alternate_lighting())
            && self
                .ready
                .as_ref()
                .is_none_or(|(old, _)| old.world != pose.world)
            && Levels::cached(pose.world, pose.night, pose.shelf.is_some()).is_none()
        {
            // Do not invalidate the only drawable fallback on each loading frame.
            return false;
        }

        // Android refreshes the window on completion. While drawing, keep only
        // the latest pose and avoid reloading levels evicted by a memory trim.
        !self.select(pose) && (!cfg!(target_os = "android") || self.pending.is_none())
    }

    fn request(&mut self, pose: Pose) -> Option<u64> {
        if self.pending == Some(pose) {
            return None;
        }

        self.generation = self.generation.wrapping_add(1);
        self.pending = Some(pose);
        Some(self.generation)
    }

    fn finish(&mut self, pose: Pose, generation: u64) -> bool {
        if self.generation != generation {
            return false;
        }
        self.pending.take() == Some(pose)
    }

    #[cfg(any(target_os = "android", test))]
    fn take_draw(&mut self, pose: Pose, generation: u64) -> Option<Arc<Levels>> {
        if self.generation != generation {
            return None;
        }
        let levels = self.queued.take();
        if self.pending == Some(pose) {
            return levels;
        }

        // The next paint must be free to schedule the replacement pose.
        self.pending = None;
        None
    }
}

type Cache = Arc<Mutex<SlotCache>>;

/// A quiet isometric base occupies the same slot as the pending landscape.
fn island_placeholder(cx: &App) -> impl IntoElement {
    let ink = palette(cx).text_muted;
    let base = canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let side = bounds.size.width.min(bounds.size.height);
            let at = |x: f32, y: f32| bounds.center() + point(side * x, side * y);
            let left = at(-0.42, 0.);
            let right = at(0.42, 0.);
            let front = at(0., 0.22);
            let depth = point(px(0.), side * 0.11);
            for (corners, alpha) in [
                ([left, at(0., -0.22), right, front], 0.13),
                ([left, front, front + depth, left + depth], 0.21),
                ([front, right, right + depth, front + depth], 0.28),
            ] {
                let mut face = PathBuilder::fill();
                face.move_to(corners[0]);
                for corner in &corners[1..] {
                    face.line_to(*corner);
                }
                face.close();
                if let Ok(path) = face.build() {
                    window.paint_path(path, ink.opacity(alpha));
                }
            }
        },
    )
    .absolute()
    .inset_0();
    skeleton_pulse("island-loading", div().absolute().inset_0().child(base), cx)
}

#[derive(IntoElement)]
pub struct Thumbnail {
    pub id: ElementId,
    pub world: World,
    pub night: bool,
    pub scale: f32,
    pub shift: f32,
    pub card_shadow: bool,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Shelf {
    Regular,
    Landscape,
}

#[derive(IntoElement)]
struct ShelfThumbnail(Thumbnail, Shelf, f32);

impl RenderOnce for ShelfThumbnail {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        self.0.render_image(Some(self.1), self.2, window, cx)
    }
}

impl RenderOnce for Thumbnail {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        self.render_image(None, 0., window, cx)
    }
}

impl Thumbnail {
    pub fn on_shelf(self, shelf: Shelf, offset_y: f32) -> impl IntoElement {
        ShelfThumbnail(self, shelf, offset_y)
    }

    fn render_image(
        self,
        shelf: Option<Shelf>,
        offset_y: f32,
        window: &mut Window,
        cx: &mut App,
    ) -> impl IntoElement {
        let cache = window.use_keyed_state(self.id, cx, |window, cx| {
            cx.on_release_in(window, |cache: &mut Cache, window, cx| {
                let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
                if let Some((_, image)) = guard.ready.take() {
                    cx.drop_image(image, Some(window));
                }
                for old in guard.retired.drain(..) {
                    cx.drop_image(old, Some(window));
                }
                guard.pending = None;
                #[cfg(target_os = "android")]
                {
                    guard.queued = None;
                    guard.generation = guard.generation.wrapping_add(1);
                }
            })
            .detach();

            Cache::default()
        });

        let visibility = if shelf.is_some() {
            let store = cache.read(cx).clone();
            let mut slot = store.lock().unwrap_or_else(|e| e.into_inner());
            slot.visibility(self.world, Instant::now(), cx.reduce_motion())
        } else {
            Some(1.)
        };
        let opacity = visibility.unwrap_or(0.);
        if visibility.is_some() && opacity < 1. {
            window.request_animation_frame();
        }
        let placeholder = (opacity < 1.).then(|| {
            div()
                .absolute()
                .inset_0()
                .opacity(1. - opacity)
                .child(island_placeholder(cx))
        });
        let image = canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                let density = window.scale_factor();
                let width = bounds.size.width.min(bounds.size.height * (16. / 15.));
                let desired = (f32::from(width) * density).max(1.);
                let span = desired.min(400.);
                let side = match shelf {
                    Some(Shelf::Regular) => span + 60. * density,
                    Some(Shelf::Landscape) => span + 24. * density,
                    None => span * 1.08 + 10. * density,
                };
                let side = side.ceil() as u32;
                let mut pose = Pose {
                    world: self.world,
                    night: self.night,
                    side,
                    span,
                    scale: self.scale,
                    shift: self.shift * density,
                    shadow: if self.card_shadow || shelf.is_some() {
                        density
                    } else {
                        0.
                    },
                    shelf,
                };
                let store = cache.read(cx).clone();
                let mut slot = store.lock().unwrap_or_else(|e| e.into_inner());
                for old in slot.retired.drain(..) {
                    let _ = window.drop_image(old);
                }

                if slot.needs_levels(pose) {
                    let mut levels = Levels::get(pose.world, pose.night, shelf.is_some(), cx);
                    if levels.is_none() {
                        // Keep the same world visible while the other lighting loads.
                        // Never borrow a different seed when a list item reuses a slot.
                        window.request_animation_frame();
                        pose = pose.alternate_lighting();
                        if !slot.select(pose) {
                            levels = Levels::cached(pose.world, pose.night, shelf.is_some());
                        }
                    }

                    if let Some(levels) = levels {
                        let async_draw = pose.shadow > 0. || side > 220;
                        if async_draw {
                            if let Some(generation) = slot.request(pose) {
                                let store_bg = store.clone();
                                let handle = window.window_handle();
                                #[cfg(not(target_os = "android"))]
                                let owner = window.current_view();
                                #[cfg(target_os = "android")]
                                let owner = {
                                    slot.queued = Some(levels);
                                    Arc::downgrade(&store)
                                };
                                let work = cx.background_executor().spawn(async move {
                                    #[cfg(target_os = "android")]
                                    let Some(levels) = store_bg
                                        .lock()
                                        .unwrap_or_else(|e| e.into_inner())
                                        .take_draw(pose, generation)
                                    else {
                                        return;
                                    };

                                    let image = pose.draw(&levels);
                                    let mut guard =
                                        store_bg.lock().unwrap_or_else(|e| e.into_inner());
                                    if !guard.finish(pose, generation) {
                                        // An unpublished result has no GPUI texture to retire.
                                        return;
                                    }
                                    if let Some((_, old)) = guard.ready.replace((pose, image)) {
                                        guard.retired.push(old);
                                    }
                                });
                                cx.spawn(async move |cx| {
                                    work.await;
                                    // Preserve cached views unrelated to this thumbnail.
                                    #[cfg(not(target_os = "android"))]
                                    let _ = handle.update(cx, |_, _, cx| cx.notify(owner));
                                    #[cfg(target_os = "android")]
                                    if owner.upgrade().is_some_and(|store| {
                                        store.lock().unwrap_or_else(|e| e.into_inner()).generation
                                            == generation
                                    }) {
                                        let _ = handle.update(cx, |_, window, _| window.refresh());
                                    }
                                })
                                .detach();
                            }
                        } else {
                            if let Some((_, old)) = slot.ready.replace((pose, pose.draw(&levels))) {
                                let _ = window.drop_image(old);
                            }
                        }
                    }
                }

                let Some((drawn_pose, image)) = slot.ready.as_ref() else {
                    return;
                };
                if drawn_pose.world != self.world {
                    return;
                }

                let edge = px(drawn_pose.side as f32 / density * (desired / span));
                let mut origin = bounds.center() - point(edge * 0.5, edge * 0.5);
                if shelf.is_some() {
                    // Round travel independently so both edges move on the same frame.
                    origin.y = window.pixel_snap(origin.y) + window.pixel_snap(px(offset_y));
                }
                let dest = Bounds::new(origin, size(edge, edge));
                let image = image.clone();
                drop(slot);
                let _ = window.paint_image(dest, dest, Default::default(), image, 0, false);
            },
        )
        .absolute()
        .inset_0();
        if opacity >= 1. {
            return image.into_any_element();
        }
        // The canvas schedules the raster job during paint, even before an image exists.
        div()
            .absolute()
            .inset_0()
            .children(placeholder)
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .opacity(visibility.unwrap_or(1.))
                    .child(image),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pose(world: World) -> Pose {
        Pose {
            world,
            night: false,
            side: 224,
            span: 198.,
            scale: 1.,
            shift: 0.,
            shadow: 0.,
            shelf: None,
        }
    }

    #[test]
    fn placeholders_only_yield_to_the_requested_world() {
        let mut slot = SlotCache::default();
        let now = Instant::now();
        assert_eq!(slot.visibility(World::Mesa, now, false), None);
        let image = RenderImage::new(vec![image::Frame::new(RgbaImage::new(1, 1))]);
        slot.ready = Some((pose(World::Mesa), Arc::new(image)));
        assert_eq!(slot.visibility(World::Mesa, now, false), Some(0.));
        let end = now + MOTION_FADE_IN;
        assert_eq!(slot.visibility(World::Mesa, end, false), Some(1.));
        assert_eq!(slot.visibility(World::Spruce, end, false), None);
        assert_eq!(slot.visibility(World::Mesa, end, true), Some(1.));
    }

    #[test]
    fn updating_a_visible_island_does_not_restart_its_reveal() {
        let mut slot = SlotCache::default();
        let world = World::Spruce;
        let original = Pose {
            shelf: Some(Shelf::Landscape),
            ..pose(world)
        };
        let image = RenderImage::new(vec![image::Frame::new(RgbaImage::new(1, 1))]);
        slot.ready = Some((original, Arc::new(image)));
        let start = Instant::now();
        assert_eq!(slot.visibility(world, start, false), Some(0.));
        let visible = start + MOTION_FADE_IN;
        assert_eq!(slot.visibility(world, visible, false), Some(1.));

        let resized = Pose {
            side: original.side + 1,
            ..original
        };
        let running = slot.request(resized).unwrap();
        assert_eq!(slot.visibility(world, visible, false), Some(1.));
        assert!(slot.finish(resized, running));
        slot.ready.as_mut().unwrap().0 = resized;
        assert_eq!(slot.visibility(world, visible, false), Some(1.));
    }

    #[test]
    fn superseded_draw_frees_the_slot_without_cancelling_a_newer_job() {
        let mut slot = SlotCache::default();
        let first = pose(World::Mesa);
        let next = pose(World::Frost);
        let old = slot.request(first).unwrap();
        let pixels = || Arc::new(Levels::from_image(RgbaImage::new(1, 1), true));
        slot.queued = Some(pixels());
        let weak = Arc::downgrade(slot.queued.as_ref().unwrap());
        assert!(!slot.select(next));
        assert!(slot.take_draw(first, old).is_none());
        assert!(weak.upgrade().is_none());

        let current = slot.request(next).unwrap();
        slot.queued = Some(pixels());
        assert!(slot.take_draw(first, old).is_none());
        assert!(slot.take_draw(next, current).is_some());
        assert!(slot.finish(next, current));
    }

    #[test]
    fn pending_draw_is_coalesced_and_stale_result_discarded() {
        let mut slot = SlotCache::default();
        let first = pose(World::Mesa);
        let last = pose(World::Frost);
        let running = slot.request(first).unwrap();

        for _ in 0..10 {
            assert!(!slot.select(last));
            assert!(slot.request(last).is_none());
        }
        assert!(!slot.finish(first, running));

        let current = slot.request(last).unwrap();
        assert!(slot.finish(last, current));
    }

    #[test]
    #[cfg(target_os = "android")]
    fn pending_draw_does_not_reload_evicted_levels() {
        let mut slot = SlotCache::default();
        let first = pose(World::Mesa);
        let next = pose(World::Frost);
        let running = slot.request(first).unwrap();
        assert!(!slot.needs_levels(first));
        assert!(!slot.needs_levels(next));
        assert!(!slot.finish(first, running));
        assert!(slot.needs_levels(next));
    }

    #[test]
    #[cfg(target_os = "android")]
    fn delayed_lighting_keeps_the_inflight_fallback_for_the_same_world() {
        let mut slot = SlotCache::default();
        let day = pose(World::Island {
            seed: 97321,
            biome: 1,
        });
        let night = day.alternate_lighting();
        let running = slot.request(night).unwrap();
        for _ in 0..4 {
            assert!(!slot.needs_levels(day));
        }
        assert!(slot.finish(night, running));

        let running = slot.request(night).unwrap();
        assert!(!slot.needs_levels(Pose {
            side: day.side + 1,
            ..day
        }));
        assert!(!slot.finish(night, running));
    }

    #[test]
    fn returning_to_a_ready_pose_keeps_it_visible() {
        let mut slot = SlotCache::default();
        let original = pose(World::Spruce);
        let alternate = Pose {
            night: true,
            ..original
        };
        let image = RenderImage::new(vec![image::Frame::new(RgbaImage::new(1, 1))]);
        slot.ready = Some((original, Arc::new(image)));

        let running = slot.request(alternate).unwrap();
        assert!(slot.select(original));
        assert!(!slot.finish(alternate, running));
        assert!(slot.select(original));
    }
}
