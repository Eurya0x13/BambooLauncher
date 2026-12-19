//! A signed Debian index is reduced to a reviewed SONAME lock by debian-index.py.
//! Never let an ELF supply a URL, an archive member name, or a filesystem target.
use super::{MAX_IMAGE, cache_image, elf, sha};
use crate::download;
use anyhow::{Context, Result, bail, ensure};
use object::read::archive::ArchiveFile;
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};

const LOCK: &str = include_str!("debian.tsv");
pub(super) struct Provider {
    root: PathBuf,
}

impl Provider {
    pub(super) fn new(private: &Path) -> Result<Self> {
        let root = private.join("glibc-guest");
        ensure!(!root.is_symlink());
        Ok(Self { root })
    }

    pub(super) fn get(&self, name: &str) -> Result<(String, elf::Image)> {
        let row = LOCK
            .lines()
            .find(|row| row.split_once('\t').is_some_and(|(key, _)| key == name))
            .context("not in Debian ARM64 lock")?;
        let fields: Vec<_> = row.split('\t').collect();

        let [_, hash, member, _package, _version, path, digest, size] = fields.as_slice() else {
            bail!("invalid guest lock")
        };

        let image = cache_image(&self.root.join("dependencies"), name, hash, || {
            let bytes = self.package(path, digest, size.parse()?)?;
            extract(&bytes, member)
        })?;

        Ok((hash.to_string(), image))
    }

    fn package(&self, path: &str, digest: &str, size: u64) -> Result<Vec<u8>> {
        ensure!(size <= 16 << 20 && path.starts_with("pool/main/") && path.ends_with("_arm64.deb"));
        let dir = self.root.join("packages");
        fs::create_dir_all(&dir)?;
        ensure!(dir.symlink_metadata()?.is_dir());
        let file = dir.join(format!("{digest}.deb"));
        let url = format!("https://deb.debian.org/debian/{path}");
        let control = download::Control::default();

        download::run(async {
            let _guard = download::lock(&file, &control, None).await?;
            ensure!(!file.is_symlink());
            let object = download::Object {
                size: Some(size),
                limit: size,
                digest: download::Expected::Sha256(digest),
                split: false,
            };
            let endpoint = download::Endpoint {
                url: &url,
                policy: download::Policy::Verified,
                sample: Default::default(),
            };
            object
                .fetch_verified(&endpoint, None, &file, &control, &|_, _| {}, &|| {})
                .await?
                .sync(&file, &control, None)
                .await?;
            let data = fs::read(&file)?;
            ensure!(sha(&data) == digest, "Debian package digest mismatch");

            Ok(data)
        })
    }
}

pub(super) fn extract(data: &[u8], member: &str) -> Result<Vec<u8>> {
    for entry in ArchiveFile::parse(data)?.members() {
        let entry = entry?;
        if entry.name() != b"data.tar.xz" {
            continue;
        }

        let payload = xz2::read::XzDecoder::new(entry.data(data)?).take(64 << 20);
        for file in tar::Archive::new(payload).entries()? {
            let mut file = file?;
            if file.path_bytes().as_ref() != member.as_bytes() {
                continue;
            }

            ensure!(file.header().entry_type().is_file() && file.size() <= MAX_IMAGE);
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes)?;
            return Ok(bytes);
        }
    }

    bail!("missing Debian library {member}")
}
