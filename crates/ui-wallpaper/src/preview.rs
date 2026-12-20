use image::RgbaImage;

const MAX_EDGE: u32 = 256;
const HEADER: usize = 12;
pub(super) const MAX_BYTES: usize = HEADER + (MAX_EDGE * MAX_EDGE * 4) as usize;

pub(super) fn encode(image: &RgbaImage) -> Vec<u8> {
    let scale = image.width().max(image.height()).div_ceil(MAX_EDGE).max(1);
    let (width, height) = (
        image.width().div_ceil(scale),
        image.height().div_ceil(scale),
    );
    let mut out = Vec::with_capacity(HEADER + (width * height * 4) as usize);

    for value in [width, height, scale] {
        out.extend_from_slice(&value.to_le_bytes());
    }

    if scale == 1 {
        out.extend_from_slice(image.as_raw());
    } else {
        out.extend_from_slice(image::imageops::thumbnail(image, width, height).as_raw());
    }

    out
}

pub(super) fn decode(bytes: &[u8]) -> Option<(RgbaImage, u32)> {
    let (header, pixels) = bytes.split_at_checked(HEADER)?;
    let width = u32::from_le_bytes(header[..4].try_into().ok()?);
    let height = u32::from_le_bytes(header[4..8].try_into().ok()?);
    let scale = u32::from_le_bytes(header[8..].try_into().ok()?);

    if scale == 0
        || width.min(height) == 0
        || width.max(height) > MAX_EDGE
        || pixels.len() != (width * height * 4) as usize
    {
        return None;
    }

    Some((RgbaImage::from_raw(width, height, pixels.to_vec())?, scale))
}
