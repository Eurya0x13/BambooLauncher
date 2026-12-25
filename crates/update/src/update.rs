use std::{sync::LazyLock, time::Duration};

use anyhow::{Context as _, Result, ensure};
use semver::Version;
use serde::Deserialize;

#[cfg(any(test, target_os = "android"))]
mod android;
#[cfg(target_os = "android")]
pub use android::{AndroidPackage, AndroidTransfer};

#[cfg(any(test, windows, target_os = "linux", target_os = "android"))]
mod artifact;
#[cfg(any(windows, target_os = "linux"))]
pub mod desktop;

const API: &str = "https://api.github.com/repos/Eurya0x13/BambooLauncher/releases/latest";
pub const RELEASES: &str = "https://github.com/Eurya0x13/BambooLauncher/releases";

#[derive(Debug, PartialEq, Eq)]
pub struct Update {
    pub version: Version,
    pub page: String,
    pub download: Option<String>,
    #[cfg(any(windows, target_os = "linux"))]
    pub desktop: Option<desktop::Package>,
    #[cfg(any(test, target_os = "android"))]
    pub android: Option<android::AndroidPackage>,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    state: String,
    #[cfg(any(test, windows, target_os = "linux", target_os = "android"))]
    size: Option<u64>,
    #[cfg(any(test, windows, target_os = "linux", target_os = "android"))]
    digest: Option<String>,
}

static CLIENT: LazyLock<Result<reqwest::Client>> =
    LazyLock::new(|| bamboo_download::http_client(true, false, 0, Duration::from_secs(12)));

pub fn check() -> Result<Option<Update>> {
    let client = CLIENT
        .as_ref()
        .map_err(|error| anyhow::anyhow!("{error}"))?;
    let bytes = bamboo_download::run(async {
        let response = client
            .get(API)
            .header("accept", "application/vnd.github+json")
            .send()
            .await?;
        let status = response.status();
        if status.as_u16() == 404 {
            return Ok(None);
        }

        ensure!(status.is_success(), "HTTP {}", status.as_u16());
        let bytes = bamboo_download::read_limited(response, 1_048_576)
            .await
            .map_err(|_| anyhow::anyhow!("版本信息太大"))?;

        Ok(Some(bytes))
    })?;
    let Some(bytes) = bytes else {
        return Ok(None);
    };

    select(&bytes, current_version(), platform_package())
}

pub fn current_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

fn platform_package() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        #[cfg(target_os = "android")]
        ("android", "aarch64") => Some(android::ARM64),
        ("linux", "x86_64") => Some("linux-x86_64.tar.gz"),
        ("windows", "x86_64") => Some("windows-x86_64.zip"),
        _ => None,
    }
}

fn select(bytes: &[u8], current: &str, platform: Option<&str>) -> Result<Option<Update>> {
    let Release {
        tag_name,
        draft,
        prerelease,
        assets,
    } = serde_json::from_slice(bytes)?;

    if draft || prerelease {
        return Ok(None);
    }

    let version = Version::parse(tag_name.strip_prefix('v').context("发布标签格式无效")?)?;
    if !version.pre.is_empty() || version <= Version::parse(current)? {
        return Ok(None);
    }

    #[cfg(any(test, target_os = "android"))]
    let android = (platform == Some(android::ARM64) && version.build.is_empty())
        .then(|| android::AndroidPackage::select(&assets, &version))
        .flatten();
    let download = platform
        .filter(|p| !p.ends_with(".apk"))
        .and_then(|platform| {
            let file = format!("BambooLauncher-{tag_name}-{platform}");

            assets
                .iter()
                .any(|asset| asset.name == file && asset.state == "uploaded")
                .then(|| format!("{RELEASES}/download/{tag_name}/{file}"))
        });

    Ok(Some(Update {
        #[cfg(any(windows, target_os = "linux"))]
        desktop: platform.and_then(|p| desktop::Package::select(&assets, &version, p)),
        version,
        page: format!("{RELEASES}/tag/{tag_name}"),
        download,
        #[cfg(any(test, target_os = "android"))]
        android,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_stable_versions_and_selects_the_exact_platform() -> Result<()> {
        let bytes = br#"{
            "tag_name":"v0.10.0","draft":false,"prerelease":false,"assets":[
                {"name":"BambooLauncher-v0.10.0-linux-x86_64.tar.gz","state":"uploaded"},
                {"name":"BambooLauncher-v0.10.0-windows-x86_64.zip","state":"open"},
                {"name":"BambooLauncher-android-arm64-validation.apk","state":"uploaded"}
            ]
        }"#;
        let update = select(bytes, "0.9.0", Some("linux-x86_64.tar.gz"))?.unwrap();
        assert!(update.download.unwrap().starts_with(RELEASES));
        assert!(select(bytes, "0.10.0", Some("linux-x86_64.tar.gz"))?.is_none());
        assert!(
            select(bytes, "0.9.0", Some("windows-x86_64.zip"))?
                .unwrap()
                .download
                .is_none()
        );
        assert!(select(bytes, "0.9.0", None)?.unwrap().download.is_none());

        Ok(())
    }
}
