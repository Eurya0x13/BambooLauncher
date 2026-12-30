//! Flat card surfaces share a continuous mask across both selection states.
use super::Card;
use bamboo_design::design_system::Curve;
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

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Key {
    colors: [Accent; 2],
    width: u32,
    height: u32,
    radius: f32,
    pub cols: u32,
}

impl Key {
    pub fn new(card: Card, colors: [Accent; 2], density: f32) -> Self {
        let height = card.height - card.reveal;
        let cols = card.width * ROWS as f32 / height;
        // Keep a full-width card inside the sprite atlas on high-DPI screens.
        let density = density.min(2048. / card.width);
        Self {
            colors,
            width: (card.width * density).round().max(1.) as u32,
            height: (height * density).round().max(1.) as u32,
            radius: card.radius * density,
            cols: cols.round().max(1.) as u32,
        }
    }

    pub fn render(self) -> [Surface; 2] {
        self.colors.map(|color| {
            let [_, r, g, b] = color.fill.to_be_bytes();
            let mut image =
                RgbaImage::from_pixel(self.width, self.height, image::Rgba([b, g, r, 255]));
            Curve::Uniform(px(self.radius)).mask_image(self.width, self.height, 1., |x, y, a| {
                image[(x, y)][3] = a;
            });
            Surface {
                title: color.ink(),
                detail: color.ink().blend(color.fill().opacity(0.11)),
                image: Arc::new(RenderImage::new(vec![Frame::new(image)])),
            }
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

    const COLORS: [Accent; 2] = [
        Accent {
            fill: 0x223344,
            ink: 0xffffff,
        },
        Accent {
            fill: 0x667788,
            ink: 0,
        },
    ];

    #[test]
    fn both_palettes_share_the_same_continuous_mask() {
        let desktop = Layout::new(1440., 900., 1.);
        let touch = Layout::with_shelf_scale(774., 360., 0.88, 1.);
        for (rail, density) in [(Rail::new(desktop, 5), 1.), (Rail::new(touch, 3), 3.)] {
            let card = rail.slot(0).0;
            let key = Key::new(card, COLORS, density);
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

    #[test]
    fn home_and_library_have_flat_fills_to_both_edges() {
        let home = Rail::new(Layout::new(1290., 797., 1.), 5).card;
        for card in [
            home,
            Card::gallery(190., 262., 1., false),
            Card::gallery(130., 170., 1., true),
        ] {
            let key = Key::new(card, COLORS, 1.);
            for (surface, color) in key.render().iter().zip(COLORS) {
                let [_, r, g, b] = color.fill.to_be_bytes();
                let pixels = surface.image.as_bytes(0).unwrap();
                let row = (key.height / 2 * key.width * 4) as usize;
                let middle = &pixels[row..row + key.width as usize * 4];
                assert!(middle.chunks_exact(4).all(|pixel| pixel == [b, g, r, 255]));
            }
        }
    }
}
