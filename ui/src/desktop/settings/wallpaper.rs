use std::{
    fs::{self, File},
    io::{self, BufReader, Cursor, Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
    time::UNIX_EPOCH,
};

use anyhow::{Result, ensure};
use gpui_kit::RenderImage;
use image::{
    ExtendedColorType, Frame, ImageEncoder, ImageFormat, ImageReader, RgbaImage,
    codecs::png::PngEncoder,
};

mod preview;

const BUILTIN: &[u8] = include_bytes!("../../../docs/previews/appearance-bamboo-wallpaper.png");
const BUILTIN_PREVIEW: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/wallpaper-preview.rgba"));
const MAX_FILE_SIZE: u64 = 32 * 1024 * 1024;
const MAX_DIMENSION: u32 = 8192;
const MAX_RENDER_DIMENSION: u32 = 1920;

pub(super) fn builtin() -> Result<RgbaImage> {
    decode(ImageReader::with_format(
        Cursor::new(BUILTIN),
        ImageFormat::Png,
    ))
}

pub(super) fn first_frame(custom: Option<&Path>, blur: u8) -> Option<Arc<RenderImage>> {
    let (small, scale) = if let Some(path) = custom {
        let file = File::open(path).ok()?;
        PreviewCache::for_source(path, &file)?.read()?
    } else {
        preview::decode(BUILTIN_PREVIEW)?
    };

    Some(render(
        &small,
        (f32::from(blur) / scale as f32).round() as u8,
    ))
}

pub(super) fn open(path: &Path) -> Result<RgbaImage> {
    let file = File::open(path)?;
    read_image(file)
}

fn read_image(file: File) -> Result<RgbaImage> {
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

// Keep the managed PNG as the source of truth for imports and older installations.
fn source_stamp(file: &File) -> io::Result<[u8; 20]> {
    let metadata = file.metadata()?;
    let time = metadata
        .modified()?
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?;
    let mut stamp = [0; 20];

    stamp[..8].copy_from_slice(&metadata.len().to_le_bytes());
    stamp[8..16].copy_from_slice(&time.as_secs().to_le_bytes());
    stamp[16..].copy_from_slice(&time.subsec_nanos().to_le_bytes());

    Ok(stamp)
}

pub(super) struct PreviewCache {
    path: PathBuf,
    stamp: [u8; 20],
}

impl PreviewCache {
    fn for_source(path: &Path, file: &File) -> Option<Self> {
        Some(Self {
            path: path.with_file_name("wallpaper-preview-v1.rgba"),
            stamp: source_stamp(file).ok()?,
        })
    }

    fn read(&self) -> Option<(RgbaImage, u32)> {
        let mut file = BufReader::new(File::open(&self.path).ok()?);
        let mut stamp = [0; 20];
        file.read_exact(&mut stamp).ok()?;
        let length = file.get_ref().metadata().ok()?.len();
        if stamp != self.stamp || length > (preview::MAX_BYTES + stamp.len()) as u64 {
            return None;
        }

        let mut bytes = Vec::with_capacity(length as usize);
        file.take(preview::MAX_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .ok()?;

        preview::decode(&bytes)
    }

    pub(super) fn write(&self, image: &RgbaImage) -> Result<()> {
        let mut temp = tempfile::NamedTempFile::new_in(self.path.parent().unwrap())?;
        temp.write_all(&self.stamp)?;
        temp.write_all(&preview::encode(image))?;
        temp.persist(&self.path)?;

        Ok(())
    }
}

// Backfill the preview for existing PNGs after their full image is ready to draw.
pub(super) fn open_managed(
    path: &Path,
    needs_preview: bool,
) -> Result<(RgbaImage, Option<PreviewCache>)> {
    let file = File::open(path)?;
    let cache = if needs_preview {
        PreviewCache::for_source(path, &file)
    } else {
        None
    };

    Ok((read_image(file)?, cache))
}

pub(super) fn save(image: &RgbaImage, path: &Path) -> Result<()> {
    let parent = path.parent().expect("managed wallpaper path has a parent");
    fs::create_dir_all(parent)?;
    let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
    PngEncoder::new(&mut temporary).write_image(
        image,
        image.width(),
        image.height(),
        ExtendedColorType::Rgba8,
    )?;
    temporary.as_file().sync_all()?;
    let file = temporary.persist(path)?;
    if let Some(cache) = PreviewCache::for_source(path, &file) {
        let _ = cache.write(image);
    }

    Ok(())
}

pub(super) fn render(image: &RgbaImage, blur: u8) -> Arc<RenderImage> {
    let mut image = if blur == 0 {
        image.clone()
    } else {
        // Preserve full resolution for fine detail. Larger Gaussian radii are already
        // band-limited: average source pixels first, then let the compositor scale the result.
        let factor = match blur {
            0..=5 => 1,
            6..=11 => 2,
            12..=23 => 4,
            _ => 8,
        };
        let factor = factor.min(image.width().min(image.height()) / 32).max(1);
        let reduced;

        let source = if factor > 1 {
            reduced = image::imageops::thumbnail(
                image,
                image.width().div_ceil(factor),
                image.height().div_ceil(factor),
            );
            &reduced
        } else {
            image
        };

        image::imageops::fast_blur(source, f32::from(blur) / factor as f32)
    };

    // GPUI uploads RenderImage frames in BGRA order.
    for pixel in image.pixels_mut() {
        pixel.0.swap(0, 2);
    }

    Arc::new(RenderImage::new(vec![Frame::new(image)]))
}

#[cfg(test)]
#[path = "../../../../test/ui/desktop/wallpaper.rs"]
mod tests;
