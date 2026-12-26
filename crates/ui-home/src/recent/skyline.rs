//! A cropped strip of the selected world's terrain, using the recent cards' layer order,
//! day/night palette and moving pixel edge. Only the current and outgoing textures are live.
use super::{artwork::ROWS, landscape::Scene, selection::edge};
use bamboo_design::design_system::{
    Curve,
    tokens::{RECENT_NIGHT, RECENT_SELECTED_DAY, RECENT_SELECTED_NIGHT, RECENT_SKY},
};
use gpui_kit::{
    App, Bounds, ContentMask, IntoElement, Pixels, RenderImage, RenderOnce, Styled, Window, canvas,
    point,
};
use image::{Frame, Rgba, RgbaImage};
use std::{cell::RefCell, rc::Rc, sync::Arc};

#[derive(Clone, Copy, PartialEq, Eq)]
struct FrameKey {
    scene: Scene,
    night: bool,
    phone: bool,
    size: [u32; 2],
    scale: u32,
}

fn columns(phone: bool) -> u32 {
    if phone { 84 } else { 162 }
}

fn mix(a: u32, b: u32, strength: f32) -> u32 {
    let a = a.to_be_bytes();
    let b = b.to_be_bytes();
    u32::from_be_bytes(std::array::from_fn(|i| {
        (a[i] as f32 + (b[i] as f32 - a[i] as f32) * strength).round() as u8
    }))
}

impl FrameKey {
    fn render(self) -> Arc<RenderImage> {
        let [w, h] = self.size;
        let night = self.night;
        let cols = columns(self.phone) as usize;
        let mut field = vec![6usize; cols * ROWS as usize];
        let parts = self.scene.blocks(cols as i32, self.phone, night);
        let sun_x = parts
            .iter()
            .filter(|p| p.layer == 1)
            .map(|p| p.x)
            .min()
            .unwrap_or(0);
        for b in parts {
            let mut x0 = b.x;
            let mut x1 = b.x + b.width;
            let mut y0 = b.y;
            let mut y1 = b.y + b.height;
            match b.layer {
                0 => {
                    y0 = (b.y * 2 / 3).max(2);
                    y1 = y0 + if night { 3 } else { 2 };
                }
                1 => {
                    let x = if self.phone { cols * 3 / 4 } else { cols - 7 } as i32;
                    x0 = x + (b.x - sun_x) / 2;
                    x1 = x + (b.x + b.width - sun_x + 1) / 2;
                    y1 = y0 + b.height + 1;
                }
                _ => {
                    y0 = 16 + (y0 * 7) / 10;
                    y1 = 16 + (y1 * 7 + 9) / 10;
                }
            }
            for y in y0.max(0)..y1.min(ROWS as i32) {
                for x in x0.max(0)..x1.min(cols as i32) {
                    let cell = &mut field[y as usize * cols + x as usize];
                    if b.layer != 0 || *cell == 6 {
                        *cell = b.layer as usize;
                    }
                }
            }
        }

        let tint = if night {
            RECENT_SELECTED_NIGHT
        } else {
            RECENT_SELECTED_DAY
        };
        let base = if night {
            mix(RECENT_NIGHT[5], RECENT_SKY[3], 0.45)
        } else {
            mix(tint[self.phone as usize], tint[7], 0.07)
        };
        let shade = if night { RECENT_SKY[3] } else { tint[3] };
        let palette = [
            mix(base, tint[5], if night { 0.42 } else { 0.23 }),
            mix(base, tint[6], 0.87),
            mix(base, tint[4], if night { 0.30 } else { 0.38 }),
            mix(base, tint[5], 0.53),
            mix(base, shade, 0.38),
            mix(base, shade, 0.72),
            base,
        ];
        let mut img = RgbaImage::from_fn(w, h, |x, y| {
            let col = x as usize * cols / w as usize;
            let row = y as usize * ROWS as usize / h as usize;
            let layer = field[row * cols + col];
            let mut color = palette[layer];
            if (2..=5).contains(&layer) && row < 38 {
                let amount = ((38 - row) as f32 / 12.).min(1.) * 0.80;
                color = mix(color, base, amount);
            }
            let [_, r, g, b] = color.to_be_bytes();
            Rgba([b, g, r, 255])
        });
        Curve::Panel.mask_image(w, h, f32::from_bits(self.scale), |x, y, a| {
            img[(x, y)][3] = a;
        });
        Arc::new(RenderImage::new(vec![Frame::new(img)]))
    }
}

#[derive(Default)]
struct Pair {
    latest: Option<(FrameKey, Arc<RenderImage>)>,
    previous: Option<Arc<RenderImage>>,
}

type Cache = Rc<RefCell<Pair>>;

#[derive(IntoElement)]
pub struct Skyline {
    pub scene: Scene,
    pub night: bool,
    pub phone: bool,
    pub ink: f32,
}

impl Skyline {
    fn paint(self, bounds: Bounds<Pixels>, cache: Cache, window: &mut Window) {
        let scale = window.scale_factor();
        let key = FrameKey {
            scene: self.scene,
            night: self.night,
            phone: self.phone,
            size: [bounds.size.width, bounds.size.height]
                .map(|n| (f32::from(n) * scale).round().max(1.) as u32),
            scale: scale.to_bits(),
        };
        let mut pair = cache.borrow_mut();
        if pair.latest.as_ref().is_none_or(|(k, _)| *k != key) {
            if let Some(old) = pair.previous.take() {
                let _ = window.drop_image(old);
            }
            if let Some((last, old)) = pair.latest.replace((key, key.render())) {
                let same_canvas = last.size == key.size
                    && last.scale == key.scale
                    && last.phone == key.phone
                    && last.night == key.night;
                if self.ink < 1. && last.scene != key.scene && same_canvas {
                    pair.previous = Some(old);
                } else {
                    let _ = window.drop_image(old);
                }
            }
        }

        let paint = |img: &Arc<RenderImage>, win: &mut Window| {
            let _ = win.paint_image(bounds, bounds, Default::default(), img.clone(), 0, false);
        };
        if self.ink >= 1.
            && let Some(old) = pair.previous.take()
        {
            let _ = window.drop_image(old);
        }
        let current = &pair.latest.as_ref().unwrap().1;
        let Some(previous) = pair.previous.as_ref() else {
            paint(current, window);
            return;
        };
        if self.ink <= 0. {
            paint(previous, window);
            return;
        }

        let cols = columns(self.phone);
        let snap = |pos: Pixels| (pos * scale).round() / scale;
        for row in 0..16 {
            let advance = edge(self.ink, row * 3, cols) as f32 / cols as f32;
            let fraction = if self.phone { 1. - advance } else { advance };
            let edge = snap(bounds.left() + bounds.size.width * fraction);
            let i = if self.phone { 15 - row } else { row };
            let y = |n| snap(bounds.top() + bounds.size.height * (n as f32 / 16.));
            let images = if self.phone {
                [previous, current]
            } else {
                [current, previous]
            };
            let spans = [(snap(bounds.left()), edge), (edge, snap(bounds.right()))];
            for (img, (start, end)) in images.into_iter().zip(spans) {
                if end <= start || y(i + 1) <= y(i) {
                    continue;
                }
                let bounds = Bounds::from_corners(point(start, y(i)), point(end, y(i + 1)));
                window.with_content_mask(Some(ContentMask { bounds }), |window| paint(img, window));
            }
        }
    }
}

impl RenderOnce for Skyline {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state("topbar-scene", cx, |window, cx| {
            cx.on_release_in(window, |cache: &mut Cache, window, cx| {
                let pair = cache.take();
                if let Some((_, img)) = pair.latest {
                    cx.drop_image(img, Some(window));
                }
                if let Some(img) = pair.previous {
                    cx.drop_image(img, Some(window));
                }
            })
            .detach();
            Cache::default()
        });
        let cache = state.read(cx).clone();
        canvas(|_, _, _| (), move |b, _, w, _| self.paint(b, cache, w))
            .absolute()
            .inset_0()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_tracks_seed_biome_and_lighting_without_losing_the_panel_mask() {
        for phone in [false, true] {
            let size = if phone { [546, 108] } else { [434, 46] };
            let key = FrameKey {
                scene: Scene { seed: 42, biome: 0 },
                night: false,
                phone,
                size,
                scale: if phone { 3_f32 } else { 1_f32 }.to_bits(),
            };
            let pixels = |k: FrameKey| k.render().as_bytes(0).unwrap().to_vec();
            let baseline = pixels(key);
            let [width, height] = size;
            let center = (height / 2 * width + width / 2) as usize * 4;

            assert_eq!(baseline[3], 0);
            assert_eq!(baseline[center + 3], 255);
            assert_eq!(baseline, pixels(key));
            let night = FrameKey { night: true, ..key };
            assert_ne!(baseline, pixels(night));

            let mut landscapes = std::collections::HashSet::new();
            for biome in 0..=5 {
                for seed in [42, 2026] {
                    let scene = Scene { seed, biome };
                    assert!(landscapes.insert(pixels(FrameKey { scene, ..key })));
                }
            }
        }
    }
}
