#[macro_use]
extern crate bamboo_i18n;

use bamboo_install::Control;
#[cfg(not(target_os = "android"))]
use bamboo_install::{RUNTIME_WORKER, download};

pub mod java;
