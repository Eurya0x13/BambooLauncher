//! GPUI snaps both edges of an image to the pixel grid. Animating those edges
//! separately makes a small model walk sideways and change size in whole steps.
//! Keep the destination fixed and move the sampling window in subpixels instead.
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, OnceLock},
};

#[cfg(not(target_os = "android"))]
use std::sync::atomic::{AtomicBool, Ordering};

use gpui_kit::{
    App, Bounds, ElementId, IntoElement, RenderImage, RenderOnce, Styled, Window, canvas, point,
    px, size,
};
use image::{GrayImage, Luma, RgbaImage, imageops::FilterType};

use crate::terrain::World;

struct Levels(Vec<RgbaImage>);

type Key = (World, bool, bool);
struct Posters {
    ready: VecDeque<(Key, Arc<Levels>)>,
    pending: Vec<Key>,
}

static CACHE: Mutex<Posters> = Mutex::new(Posters {
    ready: VecDeque::new(),
    pending: Vec::new(),
});

impl Levels {
    fn get(world: World, night: bool, large: bool, cx: &App) -> Option<Arc<Self>> {
        if let World::Island { seed, biome } = world {
            let key = (world, night, large);
            let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(i) = cache.ready.iter().position(|(k, _)| *k == key) {
                let item = cache.ready.remove(i)?;
                let levels = item.1.clone();
                cache.ready.push_front(item);
                return Some(levels);
            }

            // Island painting shares the terrain generator's serial FIELD with the
            // live scene. More queued painters only delay its first mesh on desktop.
            let limit = if cfg!(target_os = "android") { 3 } else { 1 };
            if cache.pending.len() < limit && !cache.pending.contains(&key) {
                cache.pending.push(key);
                cx.background_executor()
                    .spawn(async move {
                        let image = crate::terrain::generator::paint(seed, biome, night, large);
                        let levels = Arc::new(Self::from_image(image, large));
                        let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
                        cache.pending.retain(|k| *k != key);
                        cache.ready.push_front((key, levels));
                        cache.ready.truncate(24);
                    })
                    .detach();
            }

            return None;
        }

        #[cfg(target_os = "android")]
        return Some(Self::classic(world, night));

        #[cfg(not(target_os = "android"))]
        {
            // Home warms both palettes serially. Never wait for its OnceLock on the
            // paint thread. Prioritize at most one visible cold asset alongside warmup.
            static BUSY: AtomicBool = AtomicBool::new(false);
            let asset = Self::asset(world, night);
            if let Some(levels) = asset.get() {
                return Some(levels.clone());
            }
            if !BUSY.swap(true, Ordering::Relaxed) {
                cx.background_executor()
                    .spawn(async move {
                        Self::classic(world, night);
                        BUSY.store(false, Ordering::Relaxed);
                    })
                    .detach();
            }

            None
        }
    }

    fn cached(world: World, night: bool, large: bool) -> Option<Arc<Self>> {
        if !matches!(world, World::Island { .. }) {
            return Self::asset(world, night).get().cloned();
        }

        let cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        cache
            .ready
            .iter()
            .find(|(key, _)| *key == (world, night, large))
            .map(|(_, levels)| levels.clone())
    }

    fn asset(world: World, night: bool) -> &'static OnceLock<Arc<Self>> {
        static ASSETS: [OnceLock<Arc<Levels>>; World::ALL.len() * 2] =
            [const { OnceLock::new() }; World::ALL.len() * 2];
        &ASSETS[world.index() * 2 + usize::from(night)]
    }

    fn classic(world: World, night: bool) -> Arc<Self> {
        Self::asset(world, night)
            .get_or_init(|| {
                let image = image::load_from_memory_with_format(
                    world.still(night, true),
                    image::ImageFormat::WebP,
                )
                .expect("bundled landscape")
                .into_rgba8();

                Arc::new(Self::from_image(image, false))
            })
            .clone()
    }

    fn from_image(mut image: RgbaImage, large: bool) -> Self {
        // Filter straight-alpha WebP in premultiplied space. GPUI expects BGRA.
        for pixel in image.pixels_mut() {
            let a = u16::from(pixel[3]);
            pixel.0.swap(0, 2);
            for channel in &mut pixel.0[..3] {
                *channel = ((u16::from(*channel) * a + 127) / 255) as u8;
            }
        }

        let mut levels = vec![image];
        // The shelf directly samples the full plate just once. Resampling a
        // prefiltered level here erases the one-pixel details of the roofs.
        if large {
            return Self(levels);
        }

        for (w, h) in [(240, 225), (160, 150), (112, 105), (80, 75)] {
            levels.push(image::imageops::resize(
                &levels[0],
                w,
                h,
                FilterType::Triangle,
            ));
        }

        Self(levels)
    }

    fn level(&self, width: f32) -> &RgbaImage {
        // Base selection only on layout, never on the current animation scale.
        self.0
            .iter()
            .rev()
            .find(|level| level.width() as f32 >= width)
            .unwrap_or(&self.0[0])
    }
}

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

pub fn warm(night: bool) {
    for world in World::ALL {
        Levels::classic(world, night);
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Pose {
    world: World,
    night: bool,
    side: u32,
    span: f32,
    scale: f32,
    shift: f32,
    shadow: f32,
    shelf: Option<Shelf>,
}

impl Pose {
    fn draw(self, levels: &Levels) -> Arc<RenderImage> {
        let source = levels.level(self.span);
        let step = source.width() as f32 / (self.span * self.scale);
        let center = (self.side as f32 - 1.) * 0.5;
        let sample = |i: u32, offset: f32, half: f32| {
            let coord = (i as f32 - center - offset) * step + half;
            let ix = coord.floor();
            (ix as i32, ((coord - ix) * 256.) as u32)
        };
        let w = source.width() as usize;
        let h = source.height() as usize;
        let xs: Vec<_> = (0..self.side)
            .map(|x| sample(x, 0., (w - 1) as f32 * 0.5))
            .collect();
        let mut rgba = RgbaImage::new(self.side, self.side);
        let data = source.as_raw();

        for (y, row) in rgba.rows_mut().enumerate() {
            let (j, fy) = sample(y as u32, self.shift, (h - 1) as f32 * 0.5);
            if j < 0 || j as usize + 1 >= h {
                continue;
            }

            let top = &data[j as usize * w * 4..];
            let bottom = &top[w * 4..];
            for (&(i, fx), out) in xs.iter().zip(row) {
                if i < 0 || i as usize + 1 >= w {
                    continue;
                }

                let read = |c: usize| {
                    let offset = i as usize * 4 + c;
                    let lerp = |r: &[u8]| {
                        u32::from(r[offset]) * (256 - fx) + u32::from(r[offset + 4]) * fx
                    };
                    (lerp(top) * (256 - fy) + lerp(bottom) * fy + 32768) >> 16
                };
                let a = read(3);
                if a == 0 {
                    continue;
                }

                for (c, channel) in out.0[..3].iter_mut().enumerate() {
                    let value = read(c);
                    *channel = if a == 255 {
                        value as u8
                    } else {
                        ((value * 255 + a / 2) / a).min(255) as u8
                    };
                }
                out[3] = a as u8;
            }
        }

        if self.shadow > 0. {
            card_shadow(&mut rgba, self.shadow, self.night, self.shelf);
        }

        Arc::new(RenderImage::new(vec![image::Frame::new(rgba)]))
    }
}

// Match the silhouette of the still, including holes between trees. Do this
// once per cached size and lighting, never in response to the shelf lift.
fn card_shadow(image: &mut RgbaImage, density: f32, night: bool, shelf: Option<Shelf>) {
    let (width, height) = image.dimensions();
    let (offset, sigma, tint, opacity) = match shelf {
        Some(Shelf::Landscape) => (4., 3., [19, 21, 28], 39),
        Some(Shelf::Regular) => (10., 7., [15, 20, 27], 41),
        None if night => (7., 6., [0, 0, 0], 136),
        None => (7., 5., [40, 44, 25], 51),
    };
    let shift = (density * offset).round() as u32;
    let small_w = (width / 2).max(1);
    let small_h = (height / 2).max(1);
    let mask = GrayImage::from_fn(small_w, small_h, |sx, sy| {
        let x0 = (sx * 2).min(width - 1);
        let x1 = (x0 + 1).min(width - 1);
        let y0 = (sy * 2).min(height - 1);
        let y1 = (y0 + 1).min(height - 1);
        let sample = |x, y: u32| {
            y.checked_sub(shift)
                .map_or(0, |row| u32::from(image[(x, row)][3]))
        };
        let avg = (sample(x0, y0) + sample(x1, y0) + sample(x0, y1) + sample(x1, y1) + 2) / 4;
        Luma([avg as u8])
    });
    let soft = image::imageops::fast_blur(&mask, (sigma * density * 0.5).max(0.5));
    let sw = small_w as usize;
    let sh = small_h as usize;
    let soft_raw = soft.as_raw();

    for (y, row) in image.rows_mut().enumerate() {
        let fy = (y as f32 + 0.5) * 0.5 - 0.5;
        let y0 = (fy.floor().max(0.) as usize).min(sh - 1);
        let y1 = (y0 + 1).min(sh - 1);
        let ty = ((fy - y0 as f32).clamp(0., 1.) * 256.) as u32;
        let r0 = &soft_raw[y0 * sw..];
        let r1 = &soft_raw[y1 * sw..];

        for (x, pixel) in row.enumerate() {
            let front = u32::from(pixel[3]);
            if front == 255 {
                continue;
            }

            let fx = (x as f32 + 0.5) * 0.5 - 0.5;
            let x0 = (fx.floor().max(0.) as usize).min(sw - 1);
            let x1 = (x0 + 1).min(sw - 1);
            let tx = ((fx - x0 as f32).clamp(0., 1.) * 256.) as u32;
            let top = u32::from(r0[x0]) * (256 - tx) + u32::from(r0[x1]) * tx;
            let bot = u32::from(r1[x0]) * (256 - tx) + u32::from(r1[x1]) * tx;
            let coverage = (top * (256 - ty) + bot * ty + 32768) >> 16;
            let back = (coverage * opacity * (255 - front) + 32512) / 65025;
            if back == 0 {
                continue;
            }

            let total = front + back;
            for (channel, color) in pixel.0[..3].iter_mut().zip(tint) {
                *channel = ((u32::from(*channel) * front + color * back + total / 2) / total) as u8;
            }
            pixel[3] = total as u8;
        }
    }
}

#[derive(Default)]
struct SlotCache {
    ready: Option<(Pose, Arc<RenderImage>)>,
    pending: Option<Pose>,
    generation: u64,
    retired: Vec<Arc<RenderImage>>,
}

impl SlotCache {
    // On desktop pending holds the latest requested pose while a single worker
    // runs. Its completion refreshes the window to pick up any newer request.
    fn select(&mut self, pose: Pose) -> bool {
        if !cfg!(target_os = "android") && self.pending.is_some() {
            self.pending = Some(pose);
        }
        self.ready.as_ref().is_some_and(|(last, _)| *last == pose)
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
}

type Cache = Arc<Mutex<SlotCache>>;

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
struct ShelfThumbnail(Thumbnail, Shelf);

impl RenderOnce for ShelfThumbnail {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        self.0.render_image(Some(self.1), window, cx)
    }
}

impl RenderOnce for Thumbnail {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        self.render_image(None, window, cx)
    }
}

impl Thumbnail {
    pub fn on_shelf(self, shelf: Shelf) -> impl IntoElement {
        ShelfThumbnail(self, shelf)
    }

    fn render_image(
        self,
        shelf: Option<Shelf>,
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
            })
            .detach();

            Cache::default()
        });

        canvas(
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

                if !slot.select(pose) {
                    let mut levels = Levels::get(pose.world, pose.night, shelf.is_some(), cx);
                    if levels.is_none() {
                        // Keep the same world visible while the other lighting loads.
                        // Never borrow a different seed when a list item reuses a slot.
                        window.request_animation_frame();
                        pose.night = !pose.night;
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
                                let work = cx.background_executor().spawn(async move {
                                    let image = pose.draw(&levels);
                                    let mut guard =
                                        store_bg.lock().unwrap_or_else(|e| e.into_inner());
                                    if !guard.finish(pose, generation) {
                                        // A discarded desktop result never reached GPUI.
                                        #[cfg(target_os = "android")]
                                        guard.retired.push(image);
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
                                    let _ = handle.update(cx, |_, window, _| window.refresh());
                                })
                                .detach();
                            }
                        } else {
                            #[cfg(target_os = "android")]
                            {
                                slot.generation = slot.generation.wrapping_add(1);
                                slot.pending = None;
                            }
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
                let origin = bounds.center() - point(edge * 0.5, edge * 0.5);
                let dest = Bounds::new(origin, size(edge, edge));
                let image = image.clone();
                drop(slot);
                let _ = window.paint_image(dest, dest, Default::default(), image, 0, false);
            },
        )
        .absolute()
        .inset_0()
    }
}

#[cfg(all(test, not(target_os = "android")))]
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

/// One background job for the creation wizard. The original poster supplies the
/// antialiased colors, while the mesh supplies depth, height and material.
pub mod assembly {
    use super::*;
    use flate2::read::GzDecoder;
    use std::io::Read;

    const W: usize = 768;
    const H: usize = 720;

    pub struct Pieces {
        pub stages: [Arc<RenderImage>; 4],
        pub layers: Vec<Layer>,
    }

    pub struct Layer {
        pub image: Arc<RenderImage>,
        pub bounds: [f32; 4],
        pub phase: f32,
    }

    struct Face {
        origin: [f32; 3],
        u: [f32; 3],
        v: [f32; 3],
        material: u8,
    }

    fn faces(world: World) -> (Vec<Face>, f32) {
        let visible = |code: u8| matches!(code & 7, 1 | 2 | 5);
        if let World::Island { seed, biome } = world {
            let field = crate::terrain::generator::field(seed, biome);
            let faces = field
                .faces
                .as_chunks::<17>()
                .0
                .iter()
                .filter(|f| visible(f[3]))
                .map(|f| {
                    let axis = usize::from(f[3] & 7) / 2;
                    let mut u = [0.; 3];
                    let mut v = [0.; 3];
                    u[(axis + 1) % 3] = f32::from(f[4]);
                    v[(axis + 2) % 3] = f32::from(f[5]);

                    Face {
                        origin: [f[0], f[1], f[2]].map(f32::from),
                        u,
                        v,
                        material: f[3] / 8,
                    }
                })
                .collect();

            // Match the poster camera in ridge.hh and light.hh. The mesh
            // generator reflects the model itself for mirrored landscapes.
            let mut v = if seed == 0 { 78 } else { seed };
            v ^= v << 13;
            v ^= v >> 17;
            v ^= v << 5;
            let yaw = 0.69 + (v as f32 / u32::MAX as f32 - 0.5) * (6.28 * 0.038);
            return (
                faces,
                if field.anchors[19] == 0. {
                    yaw
                } else {
                    std::f32::consts::FRAC_PI_2 - yaw
                },
            );
        }

        let mut decoder = GzDecoder::new(world.mesh());
        let mut maps = vec![0; 36 * 36 + 288 * 288];
        decoder
            .read_exact(&mut maps)
            .expect("bundled height and shadow maps");
        let mut bytes = Vec::new();
        decoder
            .read_to_end(&mut bytes)
            .expect("bundled landscape geometry");
        let faces = bytes
            .as_chunks::<84>()
            .0
            .iter()
            .filter_map(|bytes| {
                let q: [f32; 21] = bytemuck::pod_read_unaligned(bytes);
                let code = q[3] as u16;
                (code < 24 * 8 && visible(code as u8)).then(|| Face {
                    origin: [q[0], q[1], q[2]],
                    u: [q[4], q[5], q[6]],
                    v: [q[7], q[8], q[9]],
                    material: (code / 8) as u8,
                })
            })
            .collect();

        (faces, 0.64)
    }

    // A lake can end below the tree line of a mountain. Choose cut heights by
    // visible area (roughly 40%, 36%, 24%) and keep each terrace in one piece.
    fn terraces(heights: &[u8]) -> [u8; 256] {
        let mut counts = [0usize; 256];
        for &z in heights {
            counts[usize::from(z)] += 1;
        }

        let area = heights.len() - counts[255];
        let mut below = 0;
        counts.map(|count| {
            let midpoint = (below * 2 + count) * 50;
            below += count;
            [12, 25, 40, 52, 64, 76, 84, 92].partition_point(|p| p * area < midpoint) as u8
        })
    }

    fn group(material: u8, terrace: u8) -> u8 {
        match (terrace, material) {
            (0..6, _) => terrace,
            (_, 2 | 4 | 19 | 20) => 8,
            (_, 3 | 9 | 14 | 22) => terrace.max(7),
            _ => terrace,
        }
    }

    fn classify(world: World, pixels: &[u8]) -> Vec<u8> {
        let (faces, yaw) = faces(world);
        let (s, c) = yaw.sin_cos();
        let (st, ct) = 0.52f32.sin_cos();
        let project = |[x, y, z]: [f32; 3]| {
            let d = c * x - s * y;
            [s * x + c * y, st * d - ct * z, ct * d + st * z]
        };

        let mut left = W;
        let mut right = 0;
        let mut bottom = 0;
        for (i, p) in pixels.chunks_exact(4).enumerate() {
            if p[3] > 127 {
                left = left.min(i % W);
                right = right.max(i % W);
                bottom = bottom.max(i / W);
            }
        }

        let mut bounds = [f32::MAX, f32::MIN, f32::MIN];
        for face in &faces {
            let [x, y, _] = project(face.origin);
            let u = project(face.u);
            let v = project(face.v);
            bounds[0] = bounds[0].min(x);
            bounds[1] = bounds[1].max(x + u[0] + v[0]);
            bounds[2] = bounds[2].max(y + u[1].max(0.) + v[1].max(0.));
        }

        let scale = (right - left + 1) as f32 / (bounds[1] - bounds[0]);
        let mut groups = vec![u8::MAX; W * H];
        let mut heights = vec![u8::MAX; W * H];
        let mut depth = vec![f32::MIN; W * H];
        for face in faces {
            let [x, y, z] = project(face.origin);
            let x = left as f32 + (x - bounds[0]) * scale;
            let y = bottom as f32 + 1. + (y - bounds[2]) * scale;
            let [a, b, du] = project(face.u);
            let [c, d, dv] = project(face.v);
            let det = (a * d - b * c) * scale;
            if det.abs() < 1e-5 {
                continue;
            }

            let rows = |v: f32| (y + v * scale).clamp(0., H as f32);
            let y0 = rows(b.min(0.) + d.min(0.)) as usize;
            let y1 = rows(b.max(0.) + d.max(0.)).ceil() as usize;
            let x1 = ((x + (a + c) * scale).ceil() as usize).min(W);
            for j in y0..y1 {
                let dy = j as f32 + 0.5 - y;
                for i in x as usize..x1 {
                    let dx = i as f32 + 0.5 - x;
                    let u = (dx * d - dy * c) / det;
                    let v = (dy * a - dx * b) / det;
                    if !(0.0..=1.).contains(&u) || !(0.0..=1.).contains(&v) {
                        continue;
                    }

                    let index = j * W + i;
                    let distance = z + du * u + dv * v;
                    if distance > depth[index] {
                        depth[index] = distance;
                        let height = face.origin[2] + u * face.u[2] + v * face.v[2];
                        heights[index] = height as u8;
                        groups[index] = face.material;
                    }
                }
            }
        }

        let levels = terraces(&heights);
        for (material, z) in groups.iter_mut().zip(heights) {
            if z != u8::MAX {
                *material = group(*material, levels[usize::from(z)]);
            }
        }

        // The poster resolves four samples per pixel. At the silhouette its
        // coverage can extend just past the mesh sample at the pixel center.
        for (i, pixel) in pixels.chunks_exact(4).enumerate() {
            if groups[i] == u8::MAX && pixel[3] != 0 {
                let neighbors = [i.saturating_sub(W), i.saturating_sub(1), i + 1, i + W];
                groups[i] = neighbors
                    .iter()
                    .filter_map(|&n| groups.get(n).copied())
                    .filter(|&g| g != u8::MAX)
                    .min()
                    .unwrap_or(8);
            }
        }

        groups
    }

    pub fn prepare(world: World, night: bool) -> Pieces {
        let complete = closeup(world, night);
        let pixels = complete.as_bytes(0).expect("landscape poster");
        let groups = classify(world, pixels);
        let image = |rgba| Arc::new(RenderImage::new(vec![image::Frame::new(rgba)]));
        let mut bounds = [[W, H, 0, 0]; 9];
        let mut ghost = RgbaImage::new(W as u32, H as u32);

        for (i, (p, ghost)) in pixels.chunks_exact(4).zip(ghost.pixels_mut()).enumerate() {
            if p[3] == 0 {
                continue;
            }
            let [x, y] = [i % W, i / W];
            let r = &mut bounds[groups[i] as usize];
            r[0] = r[0].min(x);
            r[1] = r[1].min(y);
            r[2] = r[2].max(x + 1);
            r[3] = r[3].max(y + 1);

            let gray = (u16::from(p[0]) + 3 * u16::from(p[1]) + 2 * u16::from(p[2])) / 6;
            let shade = (gray * 3 / 4 + 57) as u8;
            *ghost = image::Rgba([shade, shade, shade, (u16::from(p[3]) * 42 / 100) as u8]);
        }

        // Draw just one plate at rest. Independent texture filtering at fractional
        // sizes would otherwise leave hairline seams between adjacent pieces.
        let mut terrain = ghost.clone();
        let mut structures = ghost.clone();
        for (i, (ground, building)) in terrain
            .pixels_mut()
            .zip(structures.pixels_mut())
            .enumerate()
        {
            let part = groups[i];
            let color = &pixels[i * 4..][..4];
            if part < 3 {
                ground.0.copy_from_slice(color);
            }
            if part < 6 {
                building.0.copy_from_slice(color);
            }
        }

        let mut layers = Vec::new();
        for (id, [x, y, right, bottom]) in bounds.into_iter().enumerate() {
            if x >= right || y >= bottom {
                continue;
            }
            let w = right - x;
            let h = bottom - y;
            let part = RgbaImage::from_fn(w as u32, h as u32, |col, row| {
                let i = (row as usize + y) * W + x + col as usize;
                if groups[i] as usize == id {
                    image::Rgba(pixels[i * 4..][..4].try_into().unwrap())
                } else {
                    image::Rgba([0; 4])
                }
            });

            layers.push(Layer {
                bounds: [
                    x as f32 / W as f32,
                    y as f32 / H as f32,
                    w as f32 / W as f32,
                    h as f32 / H as f32,
                ],
                phase: (id / 3) as f32 + (id % 3) as f32 * 0.19,
                image: image(part),
            });
        }

        Pieces {
            stages: [image(ghost), image(terrain), image(structures), complete],
            layers,
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn assembly_keeps_low_terraces_contiguous_regardless_of_material() {
            let levels = terraces(&(0..100).collect::<Vec<_>>());
            for material in 0..24 {
                for (z, &level) in levels.iter().take(76).enumerate() {
                    let step = group(material, level) / 3;
                    assert_eq!(step, u8::from(z >= 40));
                }
            }
        }

        #[test]
        fn assembly_layers_reconstruct_each_island_without_missing_or_duplicate_pixels() {
            // Layouts use three bits of the seed (see planScene in layouts.hh).
            let generated = (0..8).map(|layout| World::Island {
                seed: 0x1901_2020 | (layout << 21),
                biome: (layout % 6) as u8,
            });

            for world in World::ALL.into_iter().chain(generated) {
                let pieces = prepare(world, matches!(world, World::Island { .. }));
                let mut result = vec![0; W * H * 4];
                let mut counts = [0usize; 3];

                for layer in pieces.layers {
                    let [x, y, w, _] = layer.bounds;
                    let x = (x * W as f32).round() as usize;
                    let y = (y * H as f32).round() as usize;
                    let width = (w * W as f32).round() as usize;
                    let pixels = layer.image.as_bytes(0).unwrap();

                    for (i, p) in pixels.chunks_exact(4).enumerate() {
                        if p[3] == 0 {
                            continue;
                        }

                        let offset = ((y + i / width) * W + x + i % width) * 4;
                        assert_eq!(result[offset + 3], 0);
                        result[offset..offset + 4].copy_from_slice(p);
                        counts[layer.phase as usize] += 1;
                    }
                }

                let total = counts.iter().sum::<usize>();
                assert!(
                    counts.iter().all(|n| *n > total / 20),
                    "{world:?}: {counts:?}"
                );
                let original = pieces.stages[3].as_bytes(0).unwrap();
                for (a, b) in original.chunks_exact(4).zip(result.chunks_exact(4)) {
                    assert!(a == b || a[3] == 0 && b[3] == 0);
                }
            }
        }
    }
}
