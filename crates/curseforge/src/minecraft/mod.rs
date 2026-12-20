use bamboo_download as transfer;
use bamboo_install::{Control, Stage, files};
use bamboo_instance::{Loader, LoaderSelection, manifest, settings};
use bamboo_modpack::pack;
use bamboo_modrinth::modrinth;
use bamboo_world::world;

pub mod curseforge;

pub enum Resource {
    Mods(modrinth::StagedMods),
    Content(modrinth::StagedContent),
    World(world::StagedWorld),
}
