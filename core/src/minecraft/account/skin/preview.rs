use super::{Model, Skin, Wardrobe};
use crate::minecraft::account::head::{local_texture, official_texture};
use image::{ImageFormat, Pixel, RgbaImage};
use std::io::Cursor;

#[derive(Clone)]
pub struct CapeTexture(RgbaImage);

impl CapeTexture {
    pub fn thumbnail(&self) -> anyhow::Result<Vec<u8>> {
        let back = image::imageops::crop_imm(&self.0, 1, 1, 10, 16).to_image();
        let mut png = Cursor::new(Vec::new());
        image::imageops::resize(&back, 60, 96, image::imageops::FilterType::Nearest)
            .write_to(&mut png, ImageFormat::Png)?;
        Ok(png.into_inner())
    }

    pub fn rgba(&self) -> &RgbaImage {
        &self.0
    }
}

impl Wardrobe {
    pub fn cached_skin(&self) -> Option<Skin> {
        let current = self.skins.iter().find(|s| s.state == "ACTIVE")?;

        local_texture(&current.url, |bytes| {
            Skin::new(bytes, self.active_model()?).ok()
        })
    }

    pub fn active_skin(&self) -> Option<Skin> {
        let current = self.skins.iter().find(|s| s.state == "ACTIVE")?;

        official_texture(&current.url, |bytes| {
            Skin::new(bytes, self.active_model()?).ok()
        })
    }

    pub fn cape_texture(&self, id: uuid::Uuid) -> Option<CapeTexture> {
        let cape = self.capes.iter().find(|c| c.id == id)?;
        official_texture(&cape.url, CapeTexture::decode)
    }

    pub fn cached_cape(&self, id: uuid::Uuid) -> Option<CapeTexture> {
        let cape = self.capes.iter().find(|c| c.id == id)?;
        local_texture(&cape.url, CapeTexture::decode)
    }
}
impl CapeTexture {
    pub(super) fn decode(bytes: &[u8]) -> Option<Self> {
        let reader = image::ImageReader::with_format(Cursor::new(bytes), ImageFormat::Png);
        if reader.into_dimensions().ok()? != (64, 32) {
            return None;
        }

        Some(CapeTexture(
            image::load_from_memory_with_format(bytes, ImageFormat::Png)
                .ok()?
                .into_rgba8(),
        ))
    }
}

impl Skin {
    /// Two orthographic views, in native texels before nearest-neighbour scaling.
    pub fn preview(&self) -> anyhow::Result<Vec<u8>> {
        let atlas = self.rgba()?;
        let views = render(&atlas, self.model);
        let mut png = Cursor::new(Vec::new());

        image::imageops::resize(&views, 200, 160, image::imageops::FilterType::Nearest)
            .write_to(&mut png, ImageFormat::Png)?;

        Ok(png.into_inner())
    }
}

fn render(src: &RgbaImage, model: Model) -> RgbaImage {
    let mut out = RgbaImage::new(40, 32);
    let legacy = src.height() == 32;
    let hat = !legacy || (0..32).any(|y| (32..64).any(|x| src.get_pixel(x, y)[3] < 128));
    let arm = if model == Model::Slim { 3 } else { 4 };

    for back in [false, true] {
        // UV points to the front face. The rear follows the side on the same strip.
        let mut part = |x: u32,
                        y: u32,
                        w: u32,
                        h: u32,
                        depth: u32,
                        uv: (u32, u32),
                        outer: Option<(u32, u32)>,
                        mirror: bool| {
            let left = if back { 40 - x - w } else { x };
            for dy in 0..h {
                for dx in 0..w {
                    let u = if back { depth + w } else { 0 } + if mirror { w - 1 - dx } else { dx };

                    let mut pixel = *src.get_pixel(uv.0 + u, uv.1 + dy);
                    pixel[3] = 255;

                    if let Some((ox, oy)) = outer {
                        pixel.blend(src.get_pixel(ox + u, oy + dy));
                    }

                    out.put_pixel(left + dx, y + dy, pixel);
                }
            }
        };

        part(4, 0, 8, 8, 8, (8, 8), hat.then_some((40, 8)), false);
        part(
            4,
            8,
            8,
            12,
            4,
            (20, 20),
            (!legacy).then_some((20, 36)),
            false,
        );
        part(
            4 - arm,
            8,
            arm,
            12,
            4,
            (44, 20),
            (!legacy).then_some((44, 36)),
            false,
        );
        part(
            4,
            20,
            4,
            12,
            4,
            (4, 20),
            (!legacy).then_some((4, 36)),
            false,
        );

        if legacy {
            part(12, 8, 4, 12, 4, (44, 20), None, true);
            part(8, 20, 4, 12, 4, (4, 20), None, true);
        } else {
            part(12, 8, arm, 12, 4, (36, 52), Some((52, 52)), false);
            part(8, 20, 4, 12, 4, (20, 52), Some((4, 52)), false);
        }
    }

    out
}

#[cfg(test)]
#[path = "../../../../../test/core/minecraft/skin_preview.rs"]
mod tests;
