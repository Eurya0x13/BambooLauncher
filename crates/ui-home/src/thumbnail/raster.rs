use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

use gpui_kit::{App, RenderImage};
use image::{GrayImage, Luma, RgbaImage, imageops::FilterType};

use crate::terrain::World;

use super::Shelf;

pub(super) struct Levels(Vec<RgbaImage>);

type Key = (World, bool, bool);
const POSTER_BUDGET: usize = if cfg!(target_os = "android") { 6 } else { 24 } * 1024 * 1024;

struct Pending {
    key: Key,
    wanted: bool,
}

#[derive(Default)]
struct Posters {
    ready: VecDeque<(Key, Arc<Levels>)>,
    pending: Vec<Pending>,
    bytes: usize,
}

static CACHE: std::sync::LazyLock<Mutex<Posters>> = std::sync::LazyLock::new(Mutex::default);

impl Posters {
    fn get(&mut self, key: Key) -> Option<Arc<Levels>> {
        let i = self.ready.iter().position(|(k, _)| *k == key)?;
        let item = self.ready.remove(i)?;
        let levels = item.1.clone();
        self.ready.push_front(item);
        Some(levels)
    }

    fn begin(&mut self, key: Key, limit: usize) -> bool {
        if let Some(job) = self.pending.iter_mut().find(|job| job.key == key) {
            // A quick return can still use the in-flight decode after a trim.
            if cfg!(target_os = "android") {
                job.wanted = true;
            }
            return false;
        }

        // Three 768x720 RGBA islands would evict the first before the next
        // frame can sample it. Leave the third Android slot for a small image.
        if self.pending.len() >= limit
            || (key.2 && self.pending.iter().filter(|job| job.key.2).count() >= 2)
        {
            return false;
        }

        self.pending.push(Pending { key, wanted: true });
        true
    }

    // Only the job itself may retire its entry. A quick return can renew it up to this check.
    fn still_wanted(&mut self, key: Key) -> bool {
        let Some(index) = self.pending.iter().position(|job| job.key == key) else {
            return false;
        };
        if self.pending[index].wanted {
            return true;
        }

        self.pending.swap_remove(index);
        false
    }

    fn finish(&mut self, key: Key, levels: Levels, budget: usize) {
        let Some(index) = self.pending.iter().position(|job| job.key == key) else {
            return;
        };
        if !self.pending.swap_remove(index).wanted {
            return;
        }

        self.bytes += levels.bytes();
        self.ready.push_front((key, Arc::new(levels)));
        while self.bytes > budget {
            let (_, old) = self.ready.pop_back().unwrap();
            self.bytes -= old.bytes();
        }
    }

    fn clear(&mut self) {
        self.ready.clear();
        self.bytes = 0;
        // Outstanding jobs still count towards the concurrency limit.
        for job in &mut self.pending {
            job.wanted = false;
        }
    }
}

pub(crate) fn clear() {
    CACHE.lock().unwrap_or_else(|e| e.into_inner()).clear();
}

impl Levels {
    fn bytes(&self) -> usize {
        self.0.iter().map(|image| image.as_raw().capacity()).sum()
    }

    fn key(world: World, night: bool, large: bool) -> Key {
        // Classic worlds use one bundled still for both shelf and list.
        (world, night, large && matches!(world, World::Island { .. }))
    }

    pub(super) fn get(world: World, night: bool, large: bool, cx: &App) -> Option<Arc<Self>> {
        let key = Self::key(world, night, large);
        let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(levels) = cache.get(key) {
            return Some(levels);
        }

        // Painting competes with live geometry for FIELD. Decode only visible
        // posters off the UI thread, with no speculative work for the other palette.
        let limit = if cfg!(target_os = "android") { 3 } else { 1 };
        if cache.begin(key, limit) {
            cx.background_executor()
                .spawn(async move {
                    let wanted = || {
                        !cfg!(target_os = "android")
                            || CACHE
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .still_wanted(key)
                    };
                    if !wanted() {
                        return;
                    }

                    let image = match world {
                        World::Island { seed, biome } => {
                            let Some(image) = crate::terrain::generator::paint_if(
                                seed, biome, night, large, wanted,
                            ) else {
                                return;
                            };
                            image
                        }
                        _ => image::load_from_memory_with_format(
                            world.still(night, true),
                            image::ImageFormat::WebP,
                        )
                        .expect("bundled landscape")
                        .into_rgba8(),
                    };
                    if !wanted() {
                        return;
                    }
                    let levels = Self::from_image(image, key.2);
                    CACHE.lock().unwrap_or_else(|e| e.into_inner()).finish(
                        key,
                        levels,
                        POSTER_BUDGET,
                    );
                })
                .detach();
        }

        None
    }

    pub(super) fn cached(world: World, night: bool, large: bool) -> Option<Arc<Self>> {
        CACHE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(Self::key(world, night, large))
    }

    pub(super) fn from_image(mut image: RgbaImage, large: bool) -> Self {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn poster_eviction_counts_mips_and_preserves_the_last_lookup() {
        let mut cache = Posters::default();
        let a = Levels::key(World::Mesa, false, false);
        let b = Levels::key(World::Frost, false, false);
        let c = Levels::key(World::Spruce, false, true);
        assert_eq!(c, Levels::key(World::Spruce, false, false));

        let poster = || Levels(vec![RgbaImage::new(4, 4), RgbaImage::new(2, 2)]);
        assert!(cache.begin(a, 1));
        cache.finish(a, poster(), 160);
        assert!(cache.begin(b, 1));
        cache.finish(b, poster(), 160);
        assert_eq!(cache.bytes, 160);
        assert!(cache.get(a).is_some());
        assert!(cache.begin(c, 1));
        cache.finish(c, poster(), 160);
        assert!(cache.get(b).is_none());
        assert!(cache.get(a).is_some());
        assert!(cache.get(c).is_some());
    }

    #[test]
    fn cancelled_decode_releases_capacity_before_building_levels() {
        let mut cache = Posters::default();
        let key = Levels::key(World::Mesa, false, false);
        assert!(cache.begin(key, 1));
        assert!(cache.still_wanted(key));
        cache.clear();
        assert!(!cache.still_wanted(key));
        assert!(cache.pending.is_empty());
        assert!(cache.begin(key, 1));
        assert!(cache.still_wanted(key));
    }

    #[test]
    fn trim_discards_late_posters_and_allows_reloading() {
        let mut cache = Posters::default();
        let key = Levels::key(World::Island { seed: 3, biome: 0 }, true, true);
        let poster = || Levels(vec![RgbaImage::new(4, 4)]);
        assert!(cache.begin(key, 1));
        cache.clear();
        cache.finish(key, poster(), 64);
        assert!(cache.pending.is_empty());
        assert!(cache.ready.is_empty());
        assert_eq!(cache.bytes, 0);
        assert!(cache.begin(key, 1));
        cache.finish(key, poster(), 64);
        assert!(cache.get(key).is_some());
    }

    #[test]
    fn only_two_full_size_islands_can_finish_in_one_batch() {
        let mut cache = Posters::default();
        let key = |seed, large| Levels::key(World::Island { seed, biome: 0 }, false, large);
        assert!(cache.begin(key(1, true), 3));
        assert!(cache.begin(key(2, true), 3));
        assert!(!cache.begin(key(3, true), 3));
        assert!(cache.begin(key(3, false), 3));
        assert!(!cache.begin(key(4, false), 3));
    }

    #[test]
    #[cfg(target_os = "android")]
    fn return_after_trim_reuses_only_requested_jobs_even_when_full() {
        let mut cache = Posters::default();
        let first = Levels::key(World::Mesa, false, false);
        let second = Levels::key(World::Frost, false, false);
        assert!(cache.begin(first, 2));
        assert!(cache.begin(second, 2));
        cache.clear();
        assert!(!cache.begin(first, 2));
        assert!(cache.still_wanted(first));
        cache.finish(first, Levels(vec![RgbaImage::new(4, 4)]), 160);
        cache.finish(second, Levels(vec![RgbaImage::new(4, 4)]), 160);
        assert!(cache.get(first).is_some());
        assert!(cache.get(second).is_none());
    }
}
