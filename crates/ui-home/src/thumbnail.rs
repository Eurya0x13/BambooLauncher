//! GPUI snaps both edges of an image to the pixel grid. Animating those edges
//! separately makes a small model walk sideways and change size in whole steps.
//! Keep the destination fixed and move the sampling window in subpixels instead.
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, OnceLock},
};

use gpui_kit::{
    App, Bounds, ElementId, IntoElement, RenderImage, RenderOnce, Styled, Window, canvas, point,
    px, size,
};
use image::{GrayImage, Luma, RgbaImage, imageops::FilterType};

use crate::terrain::World;

struct Levels(Vec<RgbaImage>);

type Key = (World, bool);
struct Posters {
    ready: VecDeque<(Key, Arc<Levels>)>,
    pending: Vec<Key>,
}

static CACHE: Mutex<Posters> = Mutex::new(Posters {
    ready: VecDeque::new(),
    pending: Vec::new(),
});

impl Levels {
    fn get(world: World, night: bool, cx: &App) -> Option<Arc<Self>> {
        if let World::Island { seed, biome } = world {
            let key = (world, night);
            let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(i) = cache.ready.iter().position(|(k, _)| *k == key) {
                let item = cache.ready.remove(i)?;
                let levels = item.1.clone();
                cache.ready.push_front(item);
                return Some(levels);
            }

            // A fast scroll must not enqueue every island in a large library.
            if cache.pending.len() < 3 && !cache.pending.contains(&key) {
                cache.pending.push(key);
                cx.background_executor()
                    .spawn(async move {
                        let image = crate::terrain::generator::poster(seed, biome, night);
                        let levels = Arc::new(Self::from_image(image));
                        let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
                        cache.pending.retain(|k| *k != key);
                        cache.ready.push_front((key, levels));
                        cache.ready.truncate(24);
                    })
                    .detach();
            }

            return None;
        }

        Some(Self::classic(world, night))
    }

    fn cached(world: World, night: bool) -> Option<Arc<Self>> {
        let cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        cache
            .ready
            .iter()
            .find(|(key, _)| *key == (world, night))
            .map(|(_, levels)| levels.clone())
    }

    fn classic(world: World, night: bool) -> Arc<Self> {
        static ASSETS: [OnceLock<Arc<Levels>>; 10] = [const { OnceLock::new() }; 10];
        ASSETS[world.index() * 2 + usize::from(night)]
            .get_or_init(|| {
                let image = image::load_from_memory_with_format(
                    world.still(night, true),
                    image::ImageFormat::WebP,
                )
                .expect("bundled landscape")
                .into_rgba8();

                Arc::new(Self::from_image(image))
            })
            .clone()
    }

    fn from_image(mut image: RgbaImage) -> Self {
        // Filter straight-alpha WebP in premultiplied space. GPUI expects BGRA.
        for pixel in image.pixels_mut() {
            let a = u16::from(pixel[3]);
            pixel.0.swap(0, 2);
            for channel in &mut pixel.0[..3] {
                *channel = ((u16::from(*channel) * a + 127) / 255) as u8;
            }
        }

        let mut levels = vec![image];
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
            card_shadow(&mut rgba, self.shadow, self.night);
        }

        Arc::new(RenderImage::new(vec![image::Frame::new(rgba)]))
    }
}

// Match the silhouette of the still, including holes between trees. Only
// management cards request this pass, once per cached size and lighting.
fn card_shadow(image: &mut RgbaImage, density: f32, night: bool) {
    let (width, height) = image.dimensions();
    let shift = (density * 7.).round() as u32;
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
    let (sigma, tint, opacity) = if night {
        (6., [0, 0, 0], 136)
    } else {
        (5., [40, 44, 25], 51)
    };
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

impl RenderOnce for Thumbnail {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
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
                let side = (span * 1.08 + 10. * density).ceil() as u32;
                let mut pose = Pose {
                    world: self.world,
                    night: self.night,
                    side,
                    span,
                    scale: self.scale,
                    shift: self.shift * density,
                    shadow: if self.card_shadow { density } else { 0. },
                };
                let store = cache.read(cx).clone();
                let mut slot = store.lock().unwrap_or_else(|e| e.into_inner());
                for old in slot.retired.drain(..) {
                    let _ = window.drop_image(old);
                }

                let matches_ready = slot.ready.as_ref().is_some_and(|(last, _)| *last == pose);
                if !matches_ready {
                    let mut levels = Levels::get(pose.world, pose.night, cx);
                    if levels.is_none() {
                        // Keep the same island visible during a lighting change. Never
                        // borrow a different seed, even if a list item reused this slot.
                        window.request_animation_frame();
                        pose.night = !pose.night;
                        if slot.ready.as_ref().is_none_or(|(last, _)| *last != pose) {
                            levels = Levels::cached(pose.world, pose.night);
                        }
                    }

                    if let Some(levels) = levels {
                        let async_draw = self.card_shadow || side > 220;
                        if async_draw {
                            if slot.pending != Some(pose) {
                                slot.generation = slot.generation.wrapping_add(1);
                                let generation = slot.generation;
                                slot.pending = Some(pose);
                                let store_bg = store.clone();
                                let handle = window.window_handle();
                                let work = cx.background_executor().spawn(async move {
                                    let image = pose.draw(&levels);
                                    let mut guard =
                                        store_bg.lock().unwrap_or_else(|e| e.into_inner());
                                    if guard.generation != generation {
                                        guard.retired.push(image);
                                        return;
                                    }
                                    guard.pending = None;
                                    if let Some((_, old)) = guard.ready.replace((pose, image)) {
                                        guard.retired.push(old);
                                    }
                                });
                                cx.spawn(async move |cx| {
                                    work.await;
                                    let _ = handle.update(cx, |_, window, _| window.refresh());
                                })
                                .detach();
                            }
                        } else {
                            slot.generation = slot.generation.wrapping_add(1);
                            slot.pending = None;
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
