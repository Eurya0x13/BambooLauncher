//! GPUI snaps both edges of an image to the pixel grid. Animating those edges
//! separately makes a small model walk sideways and change size in whole steps.
//! Keep the destination fixed and move the sampling window in subpixels instead.
use std::{
    cell::RefCell,
    sync::{Arc, OnceLock},
};

use gpui_kit::{
    App, Bounds, ElementId, IntoElement, RenderImage, RenderOnce, Styled, Window, canvas, point,
    px, size,
};
use image::{RgbaImage, imageops::FilterType};

use crate::terrain::World;

struct Levels(Vec<RgbaImage>);

impl Levels {
    fn get(world: World, night: bool) -> &'static Self {
        static ASSETS: [OnceLock<Levels>; 10] = [const { OnceLock::new() }; 10];
        ASSETS[world.index() * 2 + usize::from(night)].get_or_init(|| {
            let mut image = image::load_from_memory_with_format(
                world.still(night, true),
                image::ImageFormat::WebP,
            )
            .expect("bundled landscape")
            .into_rgba8();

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
        })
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

pub fn warm(night: bool) {
    for world in World::ALL {
        Levels::get(world, night);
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
}

impl Pose {
    fn draw(self) -> Arc<RenderImage> {
        let source = Levels::get(self.world, self.night).level(self.span);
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

        Arc::new(RenderImage::new(vec![image::Frame::new(rgba)]))
    }
}

type Cache = RefCell<Option<(Pose, Arc<RenderImage>)>>;

#[derive(IntoElement)]
pub struct Thumbnail {
    pub id: ElementId,
    pub world: World,
    pub night: bool,
    pub scale: f32,
    pub shift: f32,
}

impl RenderOnce for Thumbnail {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let cache = window.use_keyed_state(self.id, cx, |window, cx| {
            cx.on_release_in(window, |cache: &mut Cache, window, cx| {
                if let Some((_, image)) = cache.take() {
                    cx.drop_image(image, Some(window));
                }
            })
            .detach();

            Cache::default()
        });

        canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                let density = window.scale_factor();
                let width = bounds.size.width.min(bounds.size.height * (16. / 15.));
                let span = (f32::from(width) * density).clamp(1., 400.);
                let side = (span * 1.08 + 10. * density).ceil() as u32;
                let pose = Pose {
                    world: self.world,
                    night: self.night,
                    side,
                    span,
                    scale: self.scale,
                    shift: self.shift * density,
                };
                let mut slot = cache.read(cx).borrow_mut();

                if slot.as_ref().is_none_or(|(last, _)| *last != pose) {
                    if let Some((_, old)) = slot.replace((pose, pose.draw())) {
                        let _ = window.drop_image(old);
                    }
                }

                let edge = px(side as f32 / density);
                let origin = bounds.center() - point(edge * 0.5, edge * 0.5);
                let dest = Bounds::new(origin, size(edge, edge));
                let image = slot.as_ref().unwrap().1.clone();
                let _ = window.paint_image(dest, dest, Default::default(), image, 0, false);
            },
        )
        .absolute()
        .inset_0()
    }
}
