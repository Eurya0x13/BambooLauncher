use std::path::PathBuf;

use anyhow::{Result, ensure};
use reqwest::header::HeaderValue;
use url::Url;

use super::{Control, METADATA_LIMIT, mirror, transfer};

const PACK_HOSTS: &[&str] = &[
    "cdn.modrinth.com",
    "github.com",
    "raw.githubusercontent.com",
    "gitlab.com",
];
const PACK_REDIRECT_HOSTS: &[&str] = &[
    "release-assets.githubusercontent.com",
    "objects.githubusercontent.com",
    "media.githubusercontent.com",
];

pub fn valid_path_component(name: &str) -> bool {
    let device = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    let reserved = matches!(device.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || device
            .strip_prefix("COM")
            .or_else(|| device.strip_prefix("LPT"))
            .is_some_and(|unit| {
                matches!(
                    unit,
                    "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
            });

    !name.is_empty()
        && !name.ends_with(['.', ' '])
        && !name
            .chars()
            .any(|c| c.is_control() || "<>:\"/\\|?*".contains(c))
        && !reserved
}

pub fn archive_path(raw: &str) -> Result<PathBuf> {
    let mut path = PathBuf::new();
    for part in raw.split('/') {
        ensure!(valid_path_component(part), "归档包含无效的路径 {raw:?}");
        path.push(part);
    }

    Ok(path)
}

pub fn official_url(url: &str) -> bool {
    Url::parse(url).is_ok_and(|parsed| {
        secure_url(&parsed)
            && matches!(
                parsed.host_str(),
                Some(
                    "piston-meta.mojang.com"
                        | "piston-data.mojang.com"
                        | "launchermeta.mojang.com"
                        | "launcher.mojang.com"
                        | "libraries.minecraft.net"
                        | "resources.download.minecraft.net"
                        | "meta.fabricmc.net"
                        | "maven.fabricmc.net"
                        | "meta.quiltmc.org"
                        | "maven.quiltmc.org"
                        | "files.minecraftforge.net"
                        | "maven.minecraftforge.net"
                        | "maven.neoforged.net"
                        | "repo1.maven.org"
                        | "repo.maven.apache.org"
                        | "optifine.net"
                        | "dl.liteloader.com"
                        | "repo.mumfrey.com"
                        | "api.modrinth.com"
                        | "cdn.modrinth.com"
                )
            )
    })
}

pub fn secure_url(url: &Url) -> bool {
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
        && url.fragment().is_none()
}

#[derive(Clone)]
pub enum CurseForgeAccess {
    Official(HeaderValue),
    Preview(Url),
}

impl CurseForgeAccess {
    pub fn allows_download(&self, url: &Url) -> bool {
        match self {
            Self::Official(_) => {
                secure_url(url)
                    && matches!(
                        url.host_str(),
                        Some(
                            "edge.forgecdn.net" | "mediafilez.forgecdn.net" | "media.forgecdn.net"
                        )
                    )
            }
            Self::Preview(origin) => {
                url.origin() == origin.origin()
                    && url.username().is_empty()
                    && url.password().is_none()
                    && url.fragment().is_none()
            }
        }
    }

    pub fn key(&self) -> Option<&HeaderValue> {
        match self {
            Self::Official(key) => Some(key),
            Self::Preview(_) => None,
        }
    }
}

pub fn modrinth_cdn(url: &str) -> bool {
    Url::parse(url).is_ok_and(|url| secure_url(&url) && url.host_str() == Some("cdn.modrinth.com"))
}

pub fn pack_host(url: &Url, redirect: bool) -> bool {
    secure_url(url)
        && url.host_str().is_some_and(|host| {
            PACK_HOSTS.contains(&host) || (redirect && PACK_REDIRECT_HOSTS.contains(&host))
        })
}

#[cfg(not(target_os = "android"))]
pub fn fetch_metadata(control: &Control, url: &str) -> Result<Vec<u8>> {
    transfer::run(official_metadata(url, control, None))
}

pub async fn official_metadata(
    url: &str,
    control: &Control,
    activity: Option<&transfer::MetadataActivity>,
) -> Result<Vec<u8>> {
    transfer::tracked_metadata(
        url,
        transfer::Policy::Source(&Repository::Official),
        METADATA_LIMIT,
        false,
        control,
        activity,
    )
    .await
}

pub fn game_metadata<T>(
    url: &str,
    control: &Control,
    decode: impl Fn(Vec<u8>) -> Result<T>,
) -> Result<T> {
    transfer::run(mirror::download(
        url,
        control,
        METADATA_LIMIT,
        &decode,
        async |activity| decode(official_metadata(url, control, activity).await?),
    ))
}

pub fn fetch_bytes(url: &str, limit: u64) -> Result<Vec<u8>> {
    transfer::run(transfer::metadata(
        url,
        transfer::Policy::Source(&Repository::Official),
        limit,
        false,
        &Control::default(),
    ))
}

pub enum Repository {
    Official,
    Mirror,
    Pack,
    #[cfg(not(target_os = "android"))]
    Java,
}

impl transfer::SourcePolicy for Repository {
    fn allows(&self, url: &Url, redirected: bool) -> bool {
        match self {
            Self::Official => !redirected && official_url(url.as_str()),
            Self::Pack => pack_host(url, redirected),
            Self::Mirror => mirror::secure_node(url),
            #[cfg(not(target_os = "android"))]
            Self::Java => {
                secure_url(url)
                    && (!redirected
                        || matches!(
                            url.host_str(),
                            Some(
                                "release-assets.githubusercontent.com"
                                    | "objects.githubusercontent.com"
                            )
                        ))
            }
        }
    }

    fn probe_ranges(&self, _url: &str) -> bool {
        true
    }
}

impl transfer::SourcePolicy for CurseForgeAccess {
    fn allows(&self, url: &Url, _: bool) -> bool {
        self.allows_download(url)
    }

    fn local(&self) -> bool {
        matches!(self, Self::Preview(_))
    }
}
