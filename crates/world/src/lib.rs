#[macro_use]
extern crate bamboo_i18n;

use bamboo_install::{Control, Stage, files};
#[cfg(target_os = "android")]
use bamboo_platform::private_data_dir;

pub mod world;
