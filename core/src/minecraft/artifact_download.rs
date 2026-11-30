use std::{fs, path::PathBuf};

use anyhow::{Context as _, Result, ensure};
use serde::Deserialize;
use url::Url;

use super::{DownloadOptions, Job, Stage, files};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Request {
    url: String,
    filename: String,
    sha1: String,
    size: u64,
}

#[derive(Clone)]
pub(crate) struct Downloader {
    root: PathBuf,
    agent: ureq::Agent,
    #[cfg(test)]
    loopback_fixture: bool,
}

impl Downloader {
    pub(crate) fn new(root: PathBuf) -> Self {
        Self {
            root,
            agent: files::agent(),
            #[cfg(test)]
            loopback_fixture: false,
        }
    }

    #[cfg(test)]
    pub(crate) fn fixture(root: PathBuf) -> Self {
        Self {
            root,
            agent: files::preview_agent(),
            loopback_fixture: true,
        }
    }

    pub(crate) fn download(&self, request: Request) -> Result<Job<PathBuf>> {
        let url = Url::parse(&request.url).context("Invalid download URL")?;
        let allowed = url.scheme() == "https" && url.has_host();
        #[cfg(test)]
        let allowed = allowed
            || (self.loopback_fixture
                && url.scheme() == "http"
                && url.host_str() == Some("127.0.0.1"));
        ensure!(
            allowed && url.username().is_empty() && url.password().is_none(),
            "Download URL must use HTTPS without credentials"
        );
        ensure!(
            files::valid_path_component(&request.filename),
            "Invalid download filename"
        );
        ensure!(
            files::valid_hash(&request.sha1) && (1..=files::ARTIFACT_LIMIT).contains(&request.size),
            "Download requires a valid SHA-1 and file size"
        );

        let root = self.root.clone();
        let agent = self.agent.clone();
        let label = request.filename.clone();
        let file = files::FileSpec::verified_url(request.filename, url, request.sha1, request.size);
        Job::spawn(DownloadOptions::default(), "lua-download", move |control| {
            control.stage(Stage::ContentFile, Some(label));
            control.totals(1, request.size);
            fs::create_dir_all(&root).with_context(|| format!("Create {}", root.display()))?;
            let directory = tempfile::Builder::new()
                .prefix("download-")
                .tempdir_in(root)?;
            file.fetch(&agent, directory.path(), control, Some(0))?;
            Ok(directory.keep().join(file.path))
        })
    }
}
