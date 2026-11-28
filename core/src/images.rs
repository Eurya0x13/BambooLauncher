use std::io::Cursor;

use image::{ImageFormat, ImageReader, Limits, imageops::FilterType};

pub fn thumbnail_png(bytes: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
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
    let thumbnail = reader
        .decode()
        .ok()?
        .resize_to_fill(width, height, FilterType::Lanczos3);
    let mut png = Cursor::new(Vec::new());
    thumbnail.write_to(&mut png, ImageFormat::Png).ok()?;
    Some(png.into_inner())
}
