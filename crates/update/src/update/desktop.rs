//! Stable, single-executable desktop releases. The release metadata determines
//! the exact file, size and digest. Never install a browser URL or a local file.
mod install;
use super::{Asset, RELEASES, Version};
use crate::download;
use anyhow::{Context as _, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Read, Seek, Write},
    path::{Path, PathBuf},
    sync::Arc,
};

const BINARY_LIMIT: u64 = 768 << 20;
const LINUX: &str = "linux-x86_64.tar.gz";
const WINDOWS: &str = "windows-x86_64.zip";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Package {
    version: String,
    platform: &'static str,
    size: u64,
    sha256: String,
}

#[derive(Clone, Default)]
pub struct Transfer(Arc<download::Control>);
impl Transfer {
    pub fn cancel(&self) {
        self.0.cancel();
    }

    pub fn cancelled(&self) -> bool {
        self.0.check_cancelled().is_err()
    }
}

impl Package {
    pub(super) fn select(assets: &[Asset], version: &Version, platform: &str) -> Option<Self> {
        let platform = match platform {
            LINUX => LINUX,
            WINDOWS => WINDOWS,
            _ => return None,
        };

        if !version.build.is_empty() || !version.pre.is_empty() {
            return None;
        }

        let name = format!("BambooLauncher-v{version}-{platform}");
        let (size, sha256) = super::artifact::metadata(assets, &name)?;

        Some(Self {
            version: version.to_string(),
            platform,
            size,
            sha256,
        })
    }

    pub fn version(&self) -> &str {
        &self.version
    }

    pub fn size(&self) -> u64 {
        self.size
    }

    fn cache(&self) -> Result<PathBuf> {
        let dir = bamboo_platform::data_dir()?.join("launcher-updates");
        fs::create_dir_all(&dir)?;
        ensure!(
            fs::symlink_metadata(&dir)?.is_dir(),
            "Invalid update directory"
        );
        Ok(dir.join(format!("{}.part", self.sha256)))
    }

    pub fn fetch(&self, transfer: &Transfer, progress: impl Fn(u64)) -> Result<()> {
        let path = self.cache()?;
        let url = format!(
            "{RELEASES}/download/v{0}/BambooLauncher-v{0}-{1}",
            self.version, self.platform
        );
        let control = &*transfer.0;

        super::artifact::fetch(&path, &url, self.size, &self.sha256, control, progress)
    }

    // The UI may have remained open for hours after verification. Recheck
    // the same file descriptor that will be read by the archive decoder.
    fn extract(&self, archive: &Path, output: &Path) -> Result<()> {
        ensure!(
            fs::symlink_metadata(archive)?.is_file(),
            tr!("更新包不是普通文件。")
        );
        let mut file = File::open(archive)?;
        ensure!(file.metadata()?.len() == self.size, tr!("更新包大小不符。"));
        let mut hash = Sha256::new();
        let mut block = [0u8; 65536];

        loop {
            let n = file.read(&mut block)?;
            if n == 0 {
                break;
            }

            hash.update(&block[..n]);
        }

        ensure!(
            hex::encode(hash.finalize()) == self.sha256,
            tr!("更新包校验失败，请重新下载。")
        );
        file.rewind()?;
        let mut found = false;
        let mut copy_binary = |entry: &mut dyn Read, size: u64| -> Result<()> {
            ensure!(
                !found && (1..=BINARY_LIMIT).contains(&size),
                tr!("更新包中的启动器文件无效。")
            );
            let mut out = File::create_new(output)?;
            let bytes = io::copy(&mut entry.take(size + 1), &mut out)?;
            ensure!(bytes == size, tr!("更新包中的启动器文件无效。"));
            out.flush()?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                out.set_permissions(fs::Permissions::from_mode(0o755))?;
            }
            out.sync_all()?;
            found = true;

            Ok(())
        };

        if self.platform == LINUX {
            let gz = flate2::read::GzDecoder::new(file);
            let mut archive = tar::Archive::new(gz.take(BINARY_LIMIT + (4 << 20)));

            for entry in archive.entries()? {
                let mut entry = entry?;
                let name = entry.path()?;

                if name == Path::new("LICENSE") {
                    continue;
                }

                ensure!(
                    entry.header().entry_type().is_file() && name == Path::new("bamboo-launcher"),
                    tr!("更新包包含非预期文件。")
                );
                let len = entry.size();
                copy_binary(&mut entry, len)?;
            }
        } else {
            let mut archive = zip::ZipArchive::new(file)?;
            for i in 0..archive.len() {
                let mut entry = archive.by_index(i)?;
                let name = entry.name()?;

                if name == "LICENSE" {
                    continue;
                }

                ensure!(
                    entry.is_file() && !entry.is_symlink() && name == "BambooLauncher.exe",
                    tr!("更新包包含非预期文件。")
                );
                let len = entry.size();
                copy_binary(&mut entry, len)?;
            }
        }

        ensure!(found, tr!("更新包中缺少启动器。"));

        Ok(())
    }

    /// Success means the replacement has opened its first window. The current
    /// process can now quit. Failures leave the old application running.
    pub fn install(&self) -> Result<()> {
        ensure!(
            Some(self.platform) == super::platform_package()
                && Version::parse(&self.version)? > Version::parse(super::current_version())?,
            tr!("更新版本或平台不匹配。")
        );
        let path = self.cache()?;
        let control = download::Control::default();
        let _lock = download::run(async { download::lock(&path, &control, None).await })?;
        let target = std::env::current_exe().context(tr!("无法定位启动器文件"))?;

        install::apply(self, &path, &target)?;
        let _ = fs::remove_file(&path);

        Ok(())
    }
}

pub use install::{READY_ARGUMENT, announce_ready};

#[cfg(test)]
#[path = "../../../../test/core/desktop_update.rs"]
mod tests;
