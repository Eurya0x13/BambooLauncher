#[macro_use]
extern crate bamboo_i18n;

use bamboo_install::files;
use bamboo_instance::Loader;
#[cfg(not(target_os = "android"))]
use bamboo_instance::game_directory;
use bamboo_storage::snapshots;
use bamboo_world::world;

pub mod lan;
