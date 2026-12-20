#[macro_use]
extern crate bamboo_i18n;

pub use bamboo_i18n::{i18n, tr, tr_format};
#[cfg(target_os = "android")]
pub mod android;
pub use bamboo_download as download;
pub use bamboo_images as images;
pub mod minecraft;
pub mod scripting;
pub mod touch_controls;
pub mod update;
