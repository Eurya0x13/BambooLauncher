use bamboo_curseforge::curseforge;
#[cfg(target_os = "android")]
use bamboo_diagnostics::diagnostics;
use bamboo_game::{InstalledVersion, install};
#[cfg(not(target_os = "android"))]
use bamboo_install::files;
use bamboo_install::{Control, Stage, version_catalog};
#[cfg(not(target_os = "android"))]
use bamboo_instance::settings;
use bamboo_instance::{
    Loader, LoaderSelection,
    manifest::{self, Version},
};
use bamboo_modpack::pack;
use bamboo_modrinth::modrinth;
use bamboo_world::world;

pub mod migration;
