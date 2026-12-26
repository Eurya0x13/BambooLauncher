//! Rasterize the six landscape layers once per world, geometry and lighting.
//! The normal and selected surfaces use the same occupancy map.
use super::{Card, landscape::Scene};
use bamboo_design::design_system::Curve;
use bamboo_design::design_system::tokens::{
    RECENT_DAY, RECENT_DAY_INK, RECENT_NIGHT, RECENT_NIGHT_INK, RECENT_SELECTED_DAY,
    RECENT_SELECTED_NIGHT, RECENT_SKY,
};
use gpui_kit::{Hsla, RenderImage, px, rgb};
use image::{Frame, RgbaImage};
use std::sync::Arc;

pub(super) const ROWS: u32 = 50;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Accent {
    fill: u32,
    ink: u32,
}

impl Accent {
    pub fn new(night: bool, pocket: bool) -> Self {
        let shades = selected(night);
        Self {
            fill: shades[pocket as usize],
            ink: shades[2],
        }
    }

    pub fn custom(fill: Hsla, ink: Hsla) -> Self {
        Self {
            fill: u32::from(fill.to_rgb()) >> 8,
            ink: u32::from(ink.to_rgb()) >> 8,
        }
    }

    pub fn fill(self) -> Hsla {
        rgb(self.fill).into()
    }

    pub fn ink(self) -> Hsla {
        rgb(self.ink).into()
    }
}

fn selected(night: bool) -> [u32; 8] {
    if night {
        RECENT_SELECTED_NIGHT
    } else {
        RECENT_SELECTED_DAY
    }
}

// CSS color-mix and SVG path opacity in the reference are both in sRGB.
#[derive(Clone, Copy, Default)]
struct Color([f32; 3]);

impl Color {
    fn new(hex: u32) -> Self {
        let [_, r, g, b] = hex.to_be_bytes();
        Self([b as f32, g as f32, r as f32])
    }

    fn mix(self, other: Self, t: f32) -> Self {
        Self(std::array::from_fn(|i| {
            self.0[i] + (other.0[i] - self.0[i]) * t
        }))
    }

    fn bytes(self) -> [u8; 3] {
        self.0.map(|c| (c + 0.5) as u8)
    }

    fn ink(self) -> Hsla {
        let [b, g, r] = self.bytes();
        rgb(u32::from_be_bytes([0, r, g, b])).into()
    }
}

struct Paint {
    fill: Color,
    text: Color,
    halo: Color,
    glow: f32,
    near: Color,
    far: Color,
    sun: Color,
    sky: Color,
}

impl Paint {
    fn theme(accent: Accent, night: bool) -> Self {
        let [_, _, _, near, far, sky, sun, halo] = selected(night);
        Self {
            fill: Color::new(accent.fill),
            text: Color::new(accent.ink),
            halo: Color::new(halo),
            glow: if night { 77. } else { 61. } / 255.,
            near: Color::new(near),
            far: Color::new(far),
            sun: Color::new(sun),
            sky: Color::new(sky),
        }
    }

    fn world(scene: Scene, night: bool) -> Self {
        let i = (scene.biome as usize).min(RECENT_DAY.len() - 1);
        let (tones, inks) = if night {
            (RECENT_NIGHT, RECENT_NIGHT_INK)
        } else {
            (RECENT_DAY, RECENT_DAY_INK)
        };
        let fill = Color::new(tones[i]);
        let text = Color::new(inks[i]);
        let white = Color([255.; 3]);
        let near = if night {
            Color::new(RECENT_SKY[3])
        } else {
            text
        };

        Self {
            fill,
            text,
            halo: white,
            glow: if night { 20. } else { 56. } / 255.,
            near,
            far: near.mix(fill, if night { 0.48 } else { 0.5 }),
            sun: Color::new(RECENT_SKY[night as usize]),
            sky: if night {
                Color::new(RECENT_SKY[2])
            } else {
                white
            },
        }
    }

    /// Precompose the 64 possible sets of layers. Overlapping blocks in one
    /// layer form one path, so a shared pixel must not be darkened twice.
    fn layers(&self, night: bool) -> [(Color, f32); 64] {
        let colors = [self.sky, self.sun, self.far, self.sky, self.near, self.near];
        let sky = if night { 0.26 } else { 0.58 };
        let sun = if night { 0.69 } else { 0.84 };
        let opacity = [sky, sun, 0.39, 0.54, 0.24, 0.34];

        std::array::from_fn(|bits| {
            let mut color = Color::default();
            let mut alpha = 0.;
            for (i, layer) in colors.into_iter().enumerate() {
                if bits & (1 << i) != 0 {
                    let a = opacity[i];
                    alpha += (1. - alpha) * a;
                    color = color.mix(layer, a / alpha);
                }
            }
            (color, alpha)
        })
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Key {
    scene: Scene,
    night: bool,
    accent: Accent,
    pocket: bool,
    wide: bool,
    compact: bool,
    width: u32,
    height: u32,
    bottom: u32,
    radius: f32,
    pub cols: u32,
}

fn ramp(x: f32, a: f32, b: f32) -> f32 {
    ((x - a) / (b - a)).clamp(0., 1.)
}

impl Key {
    pub fn new(card: Card, scene: Scene, night: bool, accent: Accent, density: f32) -> Self {
        let height = card.height - card.reveal;
        let cols = card.width * ROWS as f32 / height;
        // A single wide card on a high-DPI screen can exceed the sprite atlas.
        let density = density.min(2048. / card.width);
        let bottom = if card.pocket { 1. } else { 2. } * card.scale;
        Self {
            scene,
            night,
            accent,
            pocket: card.pocket,
            wide: card.wide,
            compact: !card.wide && !card.trio,
            width: (card.width * density).round().max(1.) as u32,
            height: (height * density).round().max(1.) as u32,
            bottom: (bottom * density).round() as u32,
            radius: card.radius * density,
            cols: cols.round().max(1.) as u32,
        }
    }

    fn cells(self) -> Vec<u8> {
        let mut grid = vec![0; (self.cols * ROWS) as usize];
        for block in self
            .scene
            .blocks(self.cols as i32, self.compact, self.night)
        {
            let left = block.x.max(0);
            let right = (block.x + block.width).min(self.cols as i32);
            let bottom = (block.y + block.height).min(ROWS as i32);
            if left >= right {
                continue;
            }

            for y in block.y.max(0)..bottom {
                let start = (y * self.cols as i32) as usize;
                for cell in &mut grid[start + left as usize..start + right as usize] {
                    *cell |= 1 << block.layer;
                }
            }
        }
        grid
    }

    fn mask(self, x: f32, y: f32, horizontal: f32) -> f32 {
        if self.wide {
            return if self.pocket {
                ramp(x, 0.22, 0.70)
            } else {
                ramp(x, 0.09, 0.49)
            };
        }
        if self.pocket {
            let vertical = (12. - 3. * ramp(y, 0., 0.14) - 8. * ramp(y, 0.14, 0.28)
                + 7. * ramp(y, 0.60, 0.87)
                + 3. * ramp(y, 0.87, 1.))
                / 15.;
            return vertical + (1. - vertical) * ramp(x, 0.36, 0.83);
        }

        let t = x * horizontal + y * (1. - horizontal);
        1. - 0.4 * ramp(t, 0.42, 0.59) - (7. / 15.) * ramp(t, 0.59, 0.93)
    }

    pub fn render(self) -> [Surface; 2] {
        let cells = self.cells();
        let plain = Paint::world(self.scene, self.night);
        let active = Paint::theme(self.accent, self.night);
        let mut images = [plain, active].map(|paint| {
            let layers = paint.layers(self.night);
            (paint, layers, RgbaImage::new(self.width, self.height))
        });
        let dx = self.width as f32 * 10_f32.to_radians().tan();
        let horizontal = dx / (dx + self.height as f32);
        let shade = if self.pocket { 17. } else { 12. } / 255.;

        for j in 0..self.height {
            let y = (j as f32 + 0.5) / self.height as f32;
            let row = (y * ROWS as f32) as usize * self.cols as usize;
            let dy = (y - 0.03) / 0.93;
            let bottom = j >= self.height.saturating_sub(self.bottom);
            for i in 0..self.width {
                let x = (i as f32 + 0.5) / self.width as f32;
                let bits = cells[row + (x * self.cols as f32) as usize] as usize;
                let dx = (x - 0.52) / 0.87;
                let halo = (1. - (dx * dx + dy * dy).sqrt()).max(0.);
                let mask = self.mask(x, y, horizontal);

                for ((paint, layers, image), opacity) in images.iter_mut().zip([0.8, 1.]) {
                    let (land, alpha) = layers[bits];
                    let base = paint.fill.mix(paint.halo, halo * paint.glow);
                    let mut color = base.mix(land, alpha * opacity * mask);
                    if bottom {
                        color = color.mix(Color::default(), shade);
                    }

                    let [b, g, r] = color.bytes();
                    image.put_pixel(i, j, image::Rgba([b, g, r, 255]));
                }
            }
        }

        let curve = Curve::Uniform(px(self.radius));
        curve.mask_image(self.width, self.height, 1., |x, y, alpha| {
            for (_, _, image) in &mut images {
                image[(x, y)][3] = alpha;
            }
        });

        images.map(|(paint, _, rgba)| Surface {
            title: paint.text.ink(),
            detail: paint.text.mix(paint.fill, 0.11).ink(),
            image: Arc::new(RenderImage::new(vec![Frame::new(rgba)])),
        })
    }
}

pub(super) struct Surface {
    pub title: Hsla,
    pub detail: Hsla,
    pub image: Arc<RenderImage>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{layout::Layout, recent::Rail};

    #[test]
    fn both_palettes_share_the_same_continuous_mask() {
        let scene = Scene { seed: 7, biome: 3 };
        let desktop = Layout::new(1440., 900., 1., false);
        let touch = Layout::with_shelf_scale(774., 360., 0.88, true, 1.);
        for (rail, density) in [(Rail::new(desktop, 5), 1.), (Rail::new(touch, 3), 3.)] {
            let card = rail.slot(0).0;
            let accent = Accent::new(false, card.pocket);
            let key = Key::new(card, scene, false, accent, density);
            let surfaces = key.render();
            let [plain, active] = surfaces.each_ref().map(|s| s.image.as_bytes(0).unwrap());
            assert_ne!(plain, active);
            assert_eq!(plain[3], 0);
            assert_eq!(plain[plain.len() - 1], 0);
            assert!(
                plain
                    .iter()
                    .skip(3)
                    .step_by(4)
                    .eq(active.iter().skip(3).step_by(4))
            );

            let p = (key.radius * 0.25) as u32;
            let alpha = plain[((p * key.width + p) * 4 + 3) as usize];
            assert!(alpha > 127, "a circular crop clips this part of the card");
        }
    }
}
