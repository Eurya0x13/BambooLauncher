#[macro_use]
extern crate bamboo_i18n;

mod minecraft {
    pub use bamboo_game::InstalledVersion;
    pub use bamboo_instance::{Loader, LoaderSelection, game_directory, settings};
    pub use bamboo_launch::launch;
    pub use bamboo_migration::migration;
    #[cfg(any(target_os = "linux", target_os = "android"))]
    pub use bamboo_modrinth::dedup;
    pub use bamboo_modrinth::modrinth;
    pub use bamboo_platform::{data_dir, private_data_dir};
    pub use bamboo_storage::{snapshots, storage};
    pub use bamboo_world::world;
}

use bamboo_ui_model::{catalog, model};

pub mod store;
