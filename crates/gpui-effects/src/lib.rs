//! Render effects as ordinary GPUI images. The renderer owns the textures and
//! GPUI still determines draw order, clipping and parent opacity.
use std::{cell::RefCell, rc::Rc, sync::Arc};

use gpui::{
    App, Bounds, Global, Hsla, Pixels, PlatformTextSystem, RenderGlyphParams, RenderImage,
    ShapedLine, Window, point, px, size,
};

#[cfg(any(target_os = "linux", target_os = "android", target_os = "freebsd"))]
mod gpu;

#[cfg(any(target_os = "linux", target_os = "android", target_os = "freebsd"))]
#[cfg(feature = "gallery")]
pub mod perspective;

#[cfg(windows)]
mod gpu {
    #[derive(Default)]
    pub struct Cache;
    pub struct Blur(gpui_renderer_d3d11::BlurredMask);

    impl Blur {
        pub fn new(
            _: &mut Cache,
            id: gpui::ImageId,
            size: [u32; 2],
            mask: std::sync::Arc<[u8]>,
        ) -> Result<Self, ()> {
            gpui_renderer_d3d11::BlurredMask::new(id, size, mask)
                .map(Self)
                .map_err(|_| ())
        }

        pub fn update(&self, color: [f32; 4], sigma: f32) -> Option<()> {
            self.0.update(color, sigma);
            Some(())
        }
    }

    pub fn device_id() -> Option<u64> {
        // The D3D11 atlas recreates its resources on device loss.
        Some(0)
    }
}

// TODO(macOS): bind an R8 mask and two Metal passes in GPUI's native atlas.
// Unsupported renderers keep the normal shaped text and opacity transition.
#[cfg(not(any(
    windows,
    target_os = "linux",
    target_os = "android",
    target_os = "freebsd"
)))]
mod gpu {
    pub fn device_id() -> Option<u64> {
        None
    }
    #[derive(Default)]
    pub struct Cache;
    pub struct Blur;
    impl Blur {
        pub fn new(
            _: &mut Cache,
            _: gpui::ImageId,
            _: [u32; 2],
            _: std::sync::Arc<[u8]>,
        ) -> Result<Self, ()> {
            Err(())
        }
        pub fn update(&self, _: [f32; 4], _: f32) -> Option<()> {
            None
        }
    }
}

struct Effects {
    fonts: Arc<dyn PlatformTextSystem>,
    cache: RefCell<gpu::Cache>,
}
impl Global for Effects {}

/// Must be the same font registry used by this application's text system.
pub fn install(cx: &mut App, fonts: Arc<dyn PlatformTextSystem>) {
    cx.set_global(Effects {
        fonts,
        cache: Default::default(),
    });
}

/// One slot per concurrently painted label. The owner keeps the binding alive
/// through scene submission, including when a transition reverses direction.
#[derive(Clone, Default)]
pub struct TextLayer(Rc<RefCell<Option<Surface>>>);

struct Surface {
    key: Key,
    image: Arc<RenderImage>,
    blur: gpu::Blur,
}

#[derive(PartialEq)]
struct Key {
    device: u64,
    scale: f32,
    height: Pixels,
    font_size: Pixels,
    layout: u64,
    padding: u32,
}

fn signature(line: &ShapedLine) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hash = DefaultHasher::new();
    line.text.hash(&mut hash);
    line.ascent.hash(&mut hash);
    line.descent.hash(&mut hash);
    line.width.hash(&mut hash);
    for run in &line.runs {
        run.font_id.hash(&mut hash);
        for glyph in run.glyphs.iter() {
            glyph.id.hash(&mut hash);
            glyph.position.hash(&mut hash);
        }
    }
    hash.finish()
}

pub struct BlurFrame {
    pub sigma: Pixels,
    pub max_sigma: Pixels,
    pub zoom: f32,
    pub color: Hsla,
}

impl TextLayer {
    pub fn paint(
        &self,
        line: &ShapedLine,
        bounds: Bounds<Pixels>,
        frame: BlurFrame,
        window: &mut Window,
        cx: &App,
    ) -> Option<()> {
        let scale = window.scale_factor();
        let key = Key {
            device: gpu::device_id()?,
            scale,
            height: bounds.size.height,
            font_size: line.font_size,
            layout: signature(line),
            padding: (3. * f32::from(frame.max_sigma) * scale).ceil() as u32,
        };
        let width = (f32::from(line.width) * scale).ceil() as u32;
        let height = (f32::from(key.height) * scale).ceil() as u32;
        let extent = [width + 2 * key.padding, height + 2 * key.padding];
        let mut state = self.0.borrow_mut();
        if state.as_ref().is_none_or(|s| s.key != key) {
            let effects = cx.try_global::<Effects>()?;
            let mask = rasterize(&*effects.fonts, line, &key, extent)?;
            // Only the ID travels through GPUI. The atlas resolves it before
            // asking for CPU pixels, just like the island renderer.
            let image = Arc::new(RenderImage::new(vec![image::Frame::new(
                image::RgbaImage::new(1, 1),
            )]));
            let blur = gpu::Blur::new(
                &mut effects.cache.borrow_mut(),
                image.id,
                extent,
                mask.into(),
            )
            .ok()?;
            log::debug!("GPUI title mask {extent:?} on device {}", key.device);
            *state = Some(Surface { key, image, blur });
        }
        let surface = state.as_ref()?;
        let color = frame.color.to_rgb();
        let sigma = f32::from(frame.sigma) * scale / frame.zoom;
        surface
            .blur
            .update([color.r, color.g, color.b, color.a], sigma)?;

        let pixel = frame.zoom / scale;
        let dim = size(px(extent[0] as f32 * pixel), px(extent[1] as f32 * pixel));
        let span = line.width.min(bounds.size.width);
        let center = point(bounds.left() + span * 0.5, bounds.center().y);
        let dest = Bounds::centered_at(center, dim);
        window
            .paint_image(
                dest,
                dest,
                Default::default(),
                surface.image.clone(),
                0,
                false,
            )
            .ok()
    }
}

fn rasterize(
    fonts: &dyn PlatformTextSystem,
    line: &ShapedLine,
    key: &Key,
    [width, height]: [u32; 2],
) -> Option<Vec<u8>> {
    if width == 0 || height == 0 || width > 4096 || height > 1024 {
        return None;
    }
    let mut mask = vec![0; (width * height) as usize];
    let baseline = (key.height + line.ascent - line.descent) * 0.5;
    let offset = |v: Pixels| (f32::from(v) * key.scale).round() as i32 + key.padding as i32;
    for run in &line.runs {
        for glyph in run.glyphs.iter() {
            if glyph.is_emoji {
                return None;
            }
            let params = RenderGlyphParams {
                font_id: run.font_id,
                glyph_id: glyph.id,
                font_size: line.font_size,
                scale_factor: key.scale,
                subpixel_variant: point(0, 0),
                subpixel_rendering: false,
                is_emoji: false,
                dilation: 0,
            };
            let rect = fonts.glyph_raster_bounds(&params).ok()?;
            if rect.size.width.0 <= 0 || rect.size.height.0 <= 0 {
                continue;
            }
            let (dim, bytes) = fonts.rasterize_glyph(&params, rect).ok()?;
            let stride = dim.width.0 as usize;
            if stride == 0 || bytes.len() != stride * dim.height.0 as usize {
                return None;
            }
            let left = offset(glyph.position.x) + rect.origin.x.0;
            let top = offset(baseline + glyph.position.y) + rect.origin.y.0;
            for (row, src) in bytes.chunks_exact(stride).enumerate() {
                let y = top + row as i32;
                if y < 0 || y >= height as i32 {
                    continue;
                }
                for (col, &a) in src.iter().enumerate() {
                    let x = left + col as i32;
                    if x >= 0 && x < width as i32 {
                        let dest = &mut mask[(y as u32 * width + x as u32) as usize];
                        *dest = a + ((255 - a as u16) * *dest as u16 / 255) as u8;
                    }
                }
            }
        }
    }
    Some(mask)
}
