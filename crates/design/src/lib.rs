#[macro_use]
extern crate bamboo_i18n;

#[cfg(target_os = "android")]
pub mod android;
#[cfg(target_os = "android")]
pub mod android_insets;
pub mod design_system;
pub mod i18n;
pub mod page_scaffold;
pub mod pointer;
#[cfg(any(test, target_os = "android"))]
pub mod touch;
