#[cfg(not(target_os = "android"))]
use std::sync::atomic::{AtomicBool, Ordering};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, OnceLock},
};

use gpui_kit::{App, RenderImage};
use image::{GrayImage, Luma, RgbaImage, imageops::FilterType};

use crate::terrain::World;

use super::Shelf;

pub(super) struct Levels(Vec<RgbaImage>);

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
    pub(super) fn get(world: World, night: bool, large: bool, cx: &App) -> Option<Arc<Self>> {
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

    pub(super) fn cached(world: World, night: bool, large: bool) -> Option<Arc<Self>> {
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

    pub(super) fn classic(world: World, night: bool) -> Arc<Self> {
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

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Pose {
    pub(super) world: World,
    pub(super) night: bool,
    pub(super) side: u32,
    pub(super) span: f32,
    pub(super) scale: f32,
    pub(super) shift: f32,
    pub(super) shadow: f32,
    pub(super) shelf: Option<Shelf>,
}

impl Pose {
    pub(super) fn draw(self, levels: &Levels) -> Arc<RenderImage> {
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
