use std::collections::HashSet;

use anyhow::{Context as _, Result, ensure};
use serde::Deserialize;
use url::Url;

use crate::minecraft::{Control, files};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub enum Distribution {
    Zulu,
    Temurin,
    Liberica,
}

impl Distribution {
    pub const ALL: [Self; 3] = [Self::Zulu, Self::Temurin, Self::Liberica];

    pub fn label(self) -> &'static str {
        match self {
            Self::Zulu => "Azul Zulu",
            Self::Temurin => "Eclipse Temurin",
            Self::Liberica => "BellSoft Liberica",
        }
    }

    pub(super) fn key(self) -> &'static str {
        match self {
            Self::Zulu => "zulu",
            Self::Temurin => "temurin",
            Self::Liberica => "liberica",
        }
    }

    pub fn majors(self) -> &'static [u8] {
        match self {
            Self::Zulu => &[8, 11, 16, 17, 21, 25],
            Self::Temurin | Self::Liberica => &[8, 11, 17, 21, 25],
        }
    }
}

#[derive(Clone, Copy, serde::Deserialize, serde::Serialize)]
pub(super) enum ArchiveType {
    TarGz,
    Zip,
}

impl ArchiveType {
    fn extension(self) -> &'static str {
        match self {
            Self::TarGz => "tar.gz",
            Self::Zip => "zip",
        }
    }
}

#[derive(Clone, serde::Deserialize, serde::Serialize)]
pub(super) enum Checksum {
    Sha256(String),
    Sha1(String),
}

impl Checksum {
    fn valid(&self) -> bool {
        let (value, length) = match self {
            Self::Sha256(value) => (value, 64),
            Self::Sha1(value) => (value, 40),
        };
        value.len() == length && value.bytes().all(|byte| byte.is_ascii_hexdigit())
    }
}

#[derive(Clone, serde::Deserialize, serde::Serialize)]
pub struct Release {
    pub distribution: Distribution,
    pub major: u8,
    pub version: String,
    pub(super) filename: String,
    url: String,
    pub(super) checksum: Checksum,
    pub(super) size: Option<u64>,
    pub(super) archive: ArchiveType,
}

impl Release {
    pub fn installation(&self) -> String {
        format!(
            "java-{}-{}-{}",
            self.major,
            self.distribution.key(),
            self.version
        )
    }

    pub fn label(&self) -> String {
        format!("{} {}", self.distribution.label(), self.version)
    }

    pub(super) fn valid(&self) -> bool {
        let Ok(url) = Url::parse(&self.url) else {
            return false;
        };
        let segments: Vec<_> = url.path_segments().into_iter().flatten().collect();
        let name = self.filename.as_str();
        let matches_file = segments.last().is_some_and(|segment| {
            *segment == name || segment.replace("%2B", "+").replace("%2b", "+") == name
        });
        files::secure_url(&url)
            && url.query().is_none()
            && version_key(&self.version)
            && files::valid_path_component(&self.version)
            && files::valid_path_component(name)
            && name.ends_with(self.archive.extension())
            && matches_file
            && self.checksum.valid()
            && match (self.distribution, url.host_str(), segments.as_slice()) {
                (Distribution::Zulu, Some("cdn.azul.com"), ["zulu", "bin", _]) => true,
                (
                    Distribution::Temurin,
                    Some("github.com"),
                    ["adoptium", repository, "releases", "download", _, _],
                ) => *repository == format!("temurin{}-binaries", self.major),
                (
                    Distribution::Liberica,
                    Some("github.com"),
                    ["bell-sw", "Liberica", "releases", "download", _, _],
                )
                | (Distribution::Liberica, Some("download.bell-sw.com"), ["java", _, _]) => true,
                _ => false,
            }
    }

    pub(super) fn response(
        &self,
        control: &Control,
        offset: u64,
    ) -> Result<ureq::http::Response<ureq::Body>> {
        ensure!(self.valid(), "JRE 包地址或校验值无效");
        let agent = files::agent();
        let mut url = Url::parse(&self.url)?;
        for _ in 0..=3 {
            control.checkpoint()?;
            let response = crate::minecraft::resume::range(agent.get(url.as_str()), offset)
                .call()
                .context("请求 JRE 文件")?;
            if response.status().is_success() {
                return Ok(response);
            }
            ensure!(
                response.status().is_redirection(),
                "JRE 下载失败（HTTP {}）",
                response.status()
            );
            let location = response
                .headers()
                .get("location")
                .context("JRE 下载跳转缺少地址")?;
            let next = url.join(location.to_str()?)?;
            ensure!(
                files::secure_url(&next)
                    && matches!(
                        next.host_str(),
                        Some(
                            "release-assets.githubusercontent.com"
                                | "objects.githubusercontent.com"
                        )
                    ),
                "JRE 下载跳转地址无效"
            );
            url = next;
        }
        anyhow::bail!("JRE 下载跳转过多")
    }
}

pub(super) fn version_key(version: &str) -> bool {
    (1..=64).contains(&version.len())
        && version.as_bytes()[0].is_ascii_digit()
        && version
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b".+_-".contains(&byte))
}

fn platform() -> Result<(&'static str, &'static str, bool)> {
    let os = match std::env::consts::OS {
        "linux" if cfg!(target_env = "musl") => "alpine-linux",
        "linux" => "linux",
        "macos" => "mac",
        "windows" => "windows",
        os => anyhow::bail!("当前系统暂不支持自动安装 Java（{os}）"),
    };
    let (arch, is_32_bit) = match std::env::consts::ARCH {
        "x86_64" => ("x64", false),
        "aarch64" => ("aarch64", false),
        "x86" => ("x86", true),
        arch => anyhow::bail!("当前架构暂不支持自动安装 Java（{arch}）"),
    };
    Ok((os, arch, is_32_bit))
}

pub fn releases(distribution: Distribution, major: u8) -> Result<Vec<Release>> {
    let (os, arch, is_32_bit) = platform()?;
    let major_text = major.to_string();
    let archive = match (os, distribution) {
        ("windows", _) | ("mac", Distribution::Zulu) => ArchiveType::Zip,
        _ => ArchiveType::TarGz,
    };
    let mut packages = match distribution {
        Distribution::Zulu => {
            let os = match os {
                "linux" => "linux-glibc",
                "alpine-linux" => "linux-musl",
                "mac" => "macos",
                os => os,
            };
            let arch = if is_32_bit { "i686" } else { arch };
            get::<ZuluPackage>(
                "https://api.azul.com/metadata/v1/zulu/packages/",
                &[
                    ("java_version", &major_text),
                    ("os", os),
                    ("arch", arch),
                    ("java_package_type", "jre"),
                    ("archive_type", archive.extension()),
                    ("javafx_bundled", "false"),
                    ("release_status", "ga"),
                    ("availability_types", "CA"),
                    ("page_size", "50"),
                    ("include_fields", "sha256_hash,java_package_features"),
                ],
            )?
            .into_iter()
            .filter(|package| {
                package.java_version.first() == Some(&u16::from(major))
                    && !package
                        .java_package_features
                        .iter()
                        .any(|feature| matches!(feature.as_str(), "crac" | "headless"))
            })
            .map(|package| Release {
                distribution,
                major,
                archive,
                size: None,
                version: package
                    .java_version
                    .iter()
                    .map(u16::to_string)
                    .collect::<Vec<_>>()
                    .join("."),
                filename: package.name,
                url: package.download_url,
                checksum: Checksum::Sha256(package.sha256_hash),
            })
            .collect::<Vec<_>>()
        }
        Distribution::Temurin => get::<TemurinRelease>(
            &format!("https://api.adoptium.net/v3/assets/feature_releases/{major}/ga"),
            &[
                ("architecture", arch),
                ("os", os),
                ("image_type", "jre"),
                ("heap_size", "normal"),
                ("jvm_impl", "hotspot"),
                ("vendor", "eclipse"),
                ("page_size", "24"),
            ],
        )?
        .into_iter()
        .filter(|release| release.version_data.major == major)
        .flat_map(|release| {
            let version = release.version_data.openjdk_version;
            release
                .binaries
                .into_iter()
                .filter(move |binary| {
                    binary.image_type == "jre" && binary.os == os && binary.architecture == arch
                })
                .map(move |binary| Release {
                    distribution,
                    major,
                    archive,
                    version: version.clone(),
                    size: Some(binary.package.size),
                    filename: binary.package.name,
                    url: binary.package.link,
                    checksum: Checksum::Sha256(binary.package.checksum),
                })
        })
        .collect(),
        Distribution::Liberica => {
            let os = match os {
                "mac" => "macos",
                "alpine-linux" => "linux-musl",
                os => os,
            };
            let arch = if arch == "aarch64" { "arm" } else { "x86" };
            get::<LibericaPackage>(
                "https://api.bell-sw.com/v1/liberica/releases",
                &[
                    ("version-feature", &major_text),
                    ("arch", arch),
                    ("os", os),
                    ("bitness", if is_32_bit { "32" } else { "64" }),
                    ("package-type", archive.extension()),
                    ("bundle-type", "jre"),
                ],
            )?
            .into_iter()
            .filter(|package| {
                package.feature_version == major && package.ga && package.bundle_type == "jre"
            })
            .map(|package| Release {
                distribution,
                major,
                archive,
                version: package.version,
                size: Some(package.size),
                filename: package.filename,
                url: package.download_url,
                checksum: Checksum::Sha1(package.sha1),
            })
            .collect()
        }
    };
    packages.retain(Release::valid);
    packages.sort_by_cached_key(|package| std::cmp::Reverse(release_order(&package.version)));
    let mut seen = HashSet::new();
    packages.retain(|package| seen.insert(package.version.clone()));
    Ok(packages)
}

fn release_order(version: &str) -> [u32; 6] {
    let (release, build) = version
        .split_once('+')
        .or_else(|| version.split_once("-b"))
        .unwrap_or((version, ""));
    let release = release.split('-').next().unwrap_or_default();
    let mut order = [0; 6];
    if let Some(update) = release.strip_prefix("8u") {
        order[0] = 8;
        order[2] = update.parse().unwrap_or_default();
    } else {
        let release = release
            .strip_prefix("1.")
            .filter(|legacy| legacy.starts_with("8."))
            .unwrap_or(release);
        for (part, slot) in release.split(['.', '_']).zip(&mut order[..5]) {
            *slot = part.parse().unwrap_or_default();
        }
    }
    order[5] = build
        .split('-')
        .next()
        .and_then(|value| value.parse().ok())
        .unwrap_or_default();
    order
}

fn get<T: serde::de::DeserializeOwned>(
    endpoint: &str,
    parameters: &[(&str, &str)],
) -> Result<Vec<T>> {
    let mut url = Url::parse(endpoint)?;
    url.query_pairs_mut().extend_pairs(parameters);
    let agent = files::agent();
    let response = match agent.get(url.as_str()).call() {
        Ok(response) => response,
        Err(ureq::Error::StatusCode(404)) => return Ok(Vec::new()),
        Err(error) => return Err(error).context("请求发行版 JRE 目录"),
    };
    let bytes =
        files::limited_bytes(response, files::METADATA_LIMIT).context("读取 JRE 版本目录")?;
    serde_json::from_slice(&bytes).context("解析 JRE 版本目录")
}

#[derive(Deserialize)]
struct ZuluPackage {
    name: String,
    download_url: String,
    sha256_hash: String,
    java_version: Vec<u16>,
    java_package_features: Vec<String>,
}

#[derive(Deserialize)]
struct TemurinRelease {
    version_data: TemurinVersion,
    binaries: Vec<TemurinBinary>,
}

#[derive(Deserialize)]
struct TemurinVersion {
    major: u8,
    openjdk_version: String,
}

#[derive(Deserialize)]
struct TemurinBinary {
    image_type: String,
    os: String,
    architecture: String,
    package: TemurinPackage,
}

#[derive(Deserialize)]
struct TemurinPackage {
    name: String,
    link: String,
    checksum: String,
    size: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LibericaPackage {
    filename: String,
    version: String,
    download_url: String,
    size: u64,
    sha1: String,
    feature_version: u8,
    bundle_type: String,
    #[serde(rename = "GA")]
    ga: bool,
}

#[cfg(test)]
#[path = "../../../../test/core/minecraft/java/catalog.rs"]
mod tests;
