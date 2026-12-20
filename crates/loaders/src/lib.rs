#[macro_use]
extern crate bamboo_i18n;

use bamboo_download as transfer;
use bamboo_install::{Control, Stage, download, files, mirror};
use bamboo_instance::{manifest, settings};
use bamboo_java::java;

mod loaders;

pub use loaders::*;
