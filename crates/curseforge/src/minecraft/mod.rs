use bamboo_download as transfer;
use bamboo_install::{Control, Stage, files};
use bamboo_instance::{Loader, LoaderSelection, manifest, settings};
use bamboo_modpack::pack;
use bamboo_modpack::resources::{StagedContent, StagedMods};
use bamboo_world::world;

pub mod curseforge;

pub enum Resource {
    Mods(StagedMods),
    Content(StagedContent),
    World(world::StagedWorld),
}
