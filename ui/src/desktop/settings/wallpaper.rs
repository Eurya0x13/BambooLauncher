use std::{
    fs::{self, File},
    io::{BufReader, Cursor},
    path::Path,
    sync::Arc,
};

use anyhow::{Result, ensure};
use gpui_kit::RenderImage;
use image::{DynamicImage, Frame, ImageFormat, ImageReader, RgbaImage};

const BUILTIN: &[u8] = include_bytes!("../../../docs/previews/appearance-bamboo-wallpaper.png");
const MAX_FILE_SIZE: u64 = 32 * 1024 * 1024;
const MAX_DIMENSION: u32 = 8192;
const MAX_RENDER_DIMENSION: u32 = 1920;

pub(super) fn builtin() -> Result<RgbaImage> {
    decode(ImageReader::with_format(
        Cursor::new(BUILTIN),
        ImageFormat::Png,
    ))
}

pub(super) fn open(path: &Path) -> Result<RgbaImage> {
    let file = File::open(path)?;
    let metadata = file.metadata()?;
    ensure!(metadata.is_file(), tr!("请选择本地图片文件。"));
    ensure!(
        metadata.len() <= MAX_FILE_SIZE,
        tr!("请选择不超过 32 MB 的图片。")
    );
    decode(ImageReader::new(BufReader::new(file)).with_guessed_format()?)
}

fn decode(mut reader: ImageReader<impl std::io::BufRead + std::io::Seek>) -> Result<RgbaImage> {
    ensure!(
        matches!(
            reader.format(),
            Some(ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP)
        ),
        tr!("请选择 PNG、JPEG 或 WebP 图片。")
    );
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_DIMENSION);
    limits.max_image_height = Some(MAX_DIMENSION);
    limits.max_alloc = Some(MAX_DIMENSION as u64 * MAX_DIMENSION as u64 * 4);
    reader.limits(limits);
    let image = reader.decode()?;
    let (width, height) = (image.width(), image.height());
    let image = if width.max(height) > MAX_RENDER_DIMENSION {
        image.thumbnail(MAX_RENDER_DIMENSION, MAX_RENDER_DIMENSION)
    } else {
        image
    };
    Ok(image.into_rgba8())
}

pub(super) fn save(image: &RgbaImage, path: &Path) -> Result<()> {
    let parent = path.parent().expect("managed wallpaper path has a parent");
    fs::create_dir_all(parent)?;
    let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
    DynamicImage::from(image.clone()).write_to(&mut temporary, ImageFormat::Png)?;
    temporary.as_file().sync_all()?;
    temporary.persist(path)?;
    Ok(())
}

pub(super) fn render(image: &RgbaImage, blur: u8) -> Arc<RenderImage> {
    let mut image = if blur == 0 {
        image.clone()
    } else {
        image::imageops::fast_blur(image, f32::from(blur))
    };
    // GPUI uploads RenderImage frames in BGRA order.
    for pixel in image.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Arc::new(RenderImage::new(vec![Frame::new(image)]))
}
