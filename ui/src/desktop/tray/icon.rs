//! The tray has no theme signal. Composite before resizing so the edges
//! stay opaque on both light and dark system panels.
use std::sync::LazyLock;

use image::{Rgb, RgbImage, imageops};

static TILE: LazyLock<RgbImage> = LazyLock::new(|| {
    let mark = image::load_from_memory(include_bytes!("../../../assets/desktop/bamboo-dark.png"))
        .expect("embedded BambooLauncher mark")
        .into_rgba8();
    let mut tile =
        image::RgbaImage::from_pixel(mark.width(), mark.height(), image::Rgba([19, 51, 45, 255]));
    imageops::overlay(&mut tile, &mark, 0, 0);
    image::DynamicImage::ImageRgba8(tile).into_rgb8()
});

pub(super) fn argb(size: usize) -> Vec<u8> {
    let tile = imageops::resize(
        &*TILE,
        size as u32,
        size as u32,
        imageops::FilterType::Lanczos3,
    );
    let mut data = Vec::with_capacity(size * size * 4);

    for &Rgb([r, g, b]) in tile.pixels() {
        data.extend([255, r, g, b]);
    }

    data
}
