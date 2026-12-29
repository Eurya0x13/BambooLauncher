//! Layer visibility shared by model renders, portraits and the roster.
use image::RgbaImage;

/// Unused hat texels on older skins were commonly filled with opaque black.
/// Modern skins may intentionally cover the entire second layer.
pub fn has_hat(atlas: &RgbaImage) -> bool {
    atlas.height() != 32 || (0..32).any(|y| (32..64).any(|x| atlas[(x, y)][3] < 128))
}
