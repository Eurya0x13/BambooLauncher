use bamboo_account::account;
#[cfg(target_os = "android")]
use bamboo_diagnostics::diagnostics;
use bamboo_install::{Control, Progress, Stage, asset_files, download, files, version_catalog};
use bamboo_instance::{Loader, LoaderSelection, game_directory, manifest, settings};
use bamboo_java::java;
use bamboo_loaders as loaders;
use bamboo_multiplayer::multiplayer;
#[cfg(target_os = "android")]
use bamboo_platform::private_data_dir;
use bamboo_storage::snapshots;
use manifest::Profile;

pub mod launch;

pub fn java_requirement(profile: &Profile) -> Option<u8> {
    profile
        .java_version
        .as_ref()
        .map(|java| java.major_version)
        .or_else(|| (!cfg!(target_os = "android")).then_some(8))
}
