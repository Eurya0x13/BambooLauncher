use std::io::Cursor;

use image::{DynamicImage, ImageFormat, ImageReader, Limits, RgbaImage, imageops::FilterType};

pub(crate) fn decode(bytes: &[u8]) -> Option<DynamicImage> {
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;

    if !matches!(
        reader.format(),
        Some(ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP | ImageFormat::Gif)
    ) {
        return None;
    }

    let mut limits = Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);

    // Dynamic image decoding reads the GIF's first frame for a static thumbnail.
    reader.decode().ok()
}

pub(crate) fn png(thumbnail: DynamicImage) -> Option<Vec<u8>> {
    let mut png = Cursor::new(Vec::new());
    thumbnail.write_to(&mut png, ImageFormat::Png).ok()?;
    Some(png.into_inner())
}

pub fn thumbnail_rgba(bytes: &[u8], width: u32, height: u32) -> Option<RgbaImage> {
    Some(
        decode(bytes)?
            .resize_to_fill(width, height, FilterType::Lanczos3)
            .into_rgba8(),
    )
}

pub fn thumbnail_png(bytes: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    png(decode(bytes)?.resize_to_fill(width, height, FilterType::Lanczos3))
}

/// Upper bound for in-memory launcher icon variants, in physical pixels.
pub const MAX_ICON_EDGE: u32 = 256;

/// Fit the artwork in a square without cropping. Use a cheap area reduction
/// before filtering very large sources so a tiny row does not need a wide kernel.
pub fn icon_at_size(image: &DynamicImage, edge: u32) -> RgbaImage {
    let edge = edge.clamp(1, MAX_ICON_EDGE);
    let longest = image.width().max(image.height());

    if longest == edge {
        return image.to_rgba8();
    }

    let filter = if longest <= 32 && edge.is_multiple_of(longest) {
        FilterType::Nearest
    } else {
        FilterType::CatmullRom
    };

    if longest > edge * 4 {
        image
            .thumbnail(edge * 2, edge * 2)
            .resize(edge, edge, filter)
            .into_rgba8()
    } else {
        image.resize(edge, edge, filter).into_rgba8()
    }
}
