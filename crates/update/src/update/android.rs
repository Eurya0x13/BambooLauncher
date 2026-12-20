use std::path::Path;

use anyhow::{Result, ensure};

use super::{Asset, RELEASES, Version, artifact};
use crate::download;

pub(super) const ARM64: &str = "android-arm64.apk";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AndroidPackage {
    version: String,
    size: u64,
    sha256: String,
}

#[derive(Clone, Default)]
pub struct AndroidTransfer(std::sync::Arc<download::Control>);

impl AndroidTransfer {
    pub fn cancel(&self) {
        self.0.cancel();
    }

    pub fn cancelled(&self) -> bool {
        self.0.check_cancelled().is_err()
    }
}

impl AndroidPackage {
    pub(super) fn select(assets: &[Asset], version: &Version) -> Option<Self> {
        let name = format!("BambooLauncher-v{version}-{ARM64}");
        let (size, sha256) = artifact::metadata(assets, &name)?;

        Some(Self {
            version: version.to_string(),
            size,
            sha256,
        })
    }

    pub fn version(&self) -> &str {
        &self.version
    }

    pub fn sha256(&self) -> &str {
        &self.sha256
    }

    pub fn size(&self) -> u64 {
        self.size
    }

    #[cfg(target_os = "android")]
    pub fn download(&self, transfer: &AndroidTransfer, progress: impl Fn(u64)) -> Result<()> {
        self.fetch(&bamboo_platform::private_data_dir()?, transfer, progress)
    }

    fn fetch(&self, root: &Path, transfer: &AndroidTransfer, progress: impl Fn(u64)) -> Result<()> {
        let dir = root.join("launcher-updates");
        let path = dir.join("pending.apk");
        let version = self.version();
        let url = format!("{RELEASES}/download/v{version}/BambooLauncher-v{version}-{ARM64}");

        std::fs::create_dir_all(&dir)?;
        ensure!(
            std::fs::symlink_metadata(&dir)?.is_dir(),
            "Invalid update directory"
        );

        artifact::fetch(
            &path,
            &url,
            self.size(),
            self.sha256(),
            &transfer.0,
            progress,
        )
    }
}

#[cfg(test)]
#[path = "../../../../test/core/android_update.rs"]
mod tests;
