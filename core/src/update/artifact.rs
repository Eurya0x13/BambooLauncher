use super::Asset;
use crate::download::{self, SourcePolicy};
use anyhow::{Result, ensure};
use std::path::Path;
use url::Url;

pub(super) const LIMIT: u64 = 512 << 20;
pub(super) struct GitHub;

impl SourcePolicy for GitHub {
    fn allows(&self, url: &Url, redirected: bool) -> bool {
        url.scheme() == "https"
            && url.port().is_none()
            && url.username().is_empty()
            && url.password().is_none()
            && match url.host_str() {
                Some("github.com") => url
                    .path()
                    .starts_with("/Eurya0x13/BambooLauncher/releases/download/"),
                Some(
                    "release-assets.githubusercontent.com"
                    | "objects.githubusercontent.com"
                    | "github-releases.githubusercontent.com",
                ) => redirected,
                _ => false,
            }
    }
}

pub(super) fn metadata(assets: &[Asset], name: &str) -> Option<(u64, String)> {
    let mut matches = assets.iter().filter(|a| a.name == name);
    let asset = matches.next()?;

    if matches.next().is_some() || asset.state != "uploaded" {
        return None;
    }

    let size = asset.size.filter(|n| (1..=LIMIT).contains(n))?;
    let hash = asset.digest.as_ref()?.strip_prefix("sha256:")?;

    (hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| (size, hash.to_ascii_lowercase()))
}

pub(super) fn fetch(
    path: &Path,
    url: &str,
    size: u64,
    hash: &str,
    control: &download::Control,
    progress: impl Fn(u64),
) -> Result<()> {
    download::run(async {
        let _lock = download::lock(path, control, None).await?;
        for file in [path, &path.with_extension("ranges")] {
            match tokio::fs::symlink_metadata(file).await {
                Ok(m) => ensure!(m.is_file(), "Invalid update file"),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
                Err(e) => return Err(e.into()),
            }
        }

        let object = download::Object {
            size: Some(size),
            limit: LIMIT,
            digest: download::Expected::Sha256(hash),
            split: true,
        };
        let endpoint = download::Endpoint {
            url,
            policy: download::Policy::Source(&GitHub),
            sample: Default::default(),
        };
        let file = object
            .fetch_verified(&endpoint, None, path, control, &|n, _| progress(n), &|| {})
            .await?;

        file.sync(path, control, None).await
    })
}
