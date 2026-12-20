use bamboo_curseforge::curseforge;
#[cfg(target_os = "android")]
use bamboo_diagnostics::diagnostics;
use bamboo_game::{InstalledVersion, install};
use bamboo_install::{Control, Stage, files, version_catalog};
use bamboo_instance::{
    Loader, LoaderSelection,
    manifest::{self, Version},
    settings,
};
use bamboo_modpack::pack;
use bamboo_modrinth::modrinth;
use bamboo_world::world;

pub mod migration;
