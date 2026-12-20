#[macro_use]
extern crate bamboo_i18n;

#[cfg(any(target_os = "android", all(test, target_os = "linux")))]
use bamboo_download as download;
use bamboo_i18n as i18n;
#[cfg(target_os = "android")]
use bamboo_platform::android;

mod minecraft;

pub use minecraft::{java_requirement, launch};
