#[macro_use]
extern crate bamboo_i18n;

use bamboo_images as images;
mod minecraft;

pub use minecraft::modrinth;

#[cfg(any(target_os = "linux", target_os = "android"))]
pub mod dedup;
