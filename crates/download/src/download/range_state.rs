use std::{
    fs::{self, File},
    io::{self, Read as _, Write as _},
    ops::Range,
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result, ensure};
use reqwest::header::HeaderValue;
use serde::{Deserialize, Serialize};
use sha1::{Digest as _, Sha1};

use super::{Expected, disk};

const VERSION: u8 = 1;
const MAX_JOURNAL: u64 = 1024 * 1024;

#[derive(Deserialize, Serialize)]
pub(super) struct State {
    version: u8,
    object: String,
    source: String,
    pub total: u64,
    tag: String,
    completed: Vec<Range<u64>>,
}

fn source_key(url: &str) -> String {
    hex::encode(Sha1::digest(url.as_bytes()))
}

fn object_key(expected: Expected<'_>) -> String {
    match expected {
        Expected::Sha1(first, second) => {
            format!("sha1-{}-{}", first, second.unwrap_or_default()).to_ascii_lowercase()
        }
        Expected::Sha256(hash) => format!("sha256-{hash}").to_ascii_lowercase(),
    }
}

pub(super) fn sidecar(path: &Path) -> PathBuf {
    path.with_extension("ranges")
}

fn strong(value: &str) -> bool {
    super::segments::strong_etag(value) || httpdate::parse_http_date(value).is_ok()
}

impl State {
    pub fn new(
        expected: Expected<'_>,
        url: &str,
        total: u64,
        tag: &HeaderValue,
        prefix: u64,
    ) -> Result<Self> {
        let tag = tag.to_str()?;
        ensure!(strong(tag), "分段下载需要强校验器");
        let mut state = Self {
            version: VERSION,
            object: object_key(expected),
            source: source_key(url),
            total,
            tag: tag.into(),
            completed: Vec::new(),
        };

        if prefix != 0 {
            state.add(0..prefix);
        }

        Ok(state)
    }

    pub fn validator(&self) -> HeaderValue {
        HeaderValue::from_str(&self.tag).expect("validated ETag")
    }

    pub fn received(&self) -> u64 {
        self.completed.iter().map(|r| r.end - r.start).sum()
    }

    pub fn contains(&self, range: &Range<u64>) -> bool {
        let index = self.completed.partition_point(|done| done.end < range.end);
        self.completed
            .get(index)
            .is_some_and(|done| done.start <= range.start && done.end >= range.end)
    }

    pub fn holes(&self) -> Vec<Range<u64>> {
        let mut holes = Vec::with_capacity(self.completed.len() + 1);
        let mut next = 0;

        for range in &self.completed {
            if next < range.start {
                holes.push(next..range.start);
            }

            next = range.end;
        }

        if next < self.total {
            holes.push(next..self.total);
        }

        holes
    }

    pub fn add(&mut self, mut range: Range<u64>) {
        let first = self
            .completed
            .partition_point(|done| done.end < range.start);
        let mut end = first;

        while let Some(done) = self
            .completed
            .get(end)
            .filter(|done| done.start <= range.end)
        {
            range.start = range.start.min(done.start);
            range.end = range.end.max(done.end);
            end += 1;
        }

        self.completed.splice(first..end, [range]);
    }

    pub async fn load(
        path: &Path,
        expected: Expected<'_>,
        url: &str,
        size: Option<u64>,
        limit: u64,
    ) -> Result<Option<Self>> {
        let metadata = sidecar(path);
        if !tokio::fs::try_exists(&metadata).await? {
            return Ok(None);
        }

        let path = path.to_owned();
        let object = object_key(expected);
        let source = source_key(url);

        disk(move || {
            let state = File::open(&metadata)
                .map_err(anyhow::Error::from)
                .and_then(|file| Ok(serde_json::from_reader::<_, State>(file.take(MAX_JOURNAL))?));
            let length = path.metadata().map(|stat| stat.len()).unwrap_or_default();

            if let Ok(state) = state
                && state.version == VERSION
                && state.object == object
                && state.source == source
                && state.total <= limit
                && size.is_none_or(|size| state.total == size)
                && length <= state.total
                && strong(&state.tag)
                && state
                    .completed
                    .iter()
                    .scan(None, |previous, range| {
                        let valid = previous.is_none_or(|end| end < range.start)
                            && range.start < range.end
                            && range.end <= length;
                        *previous = Some(range.end);
                        Some(valid)
                    })
                    .all(|valid| valid)
            {
                return Ok(Some(state));
            }

            reset_sync(&path, &metadata)?;

            Ok(None)
        })
        .await
    }

    // The caller flushes the writer before taking the snapshot. Subsequent
    // writes can continue while this snapshot is synchronized and published.
    pub fn checkpoint(&self, part: &Path) -> impl Future<Output = Result<()>> + Send + 'static {
        let path = sidecar(part);
        let part = part.to_owned();
        let encoded = serde_json::to_vec(self);

        disk(move || {
            let encoded = encoded?;
            File::options().write(true).open(part)?.sync_data()?;
            let parent = path.parent().context("分段文件没有父目录")?;
            let mut staged = tempfile::NamedTempFile::new_in(parent)?;
            staged.write_all(&encoded)?;
            staged.as_file().sync_data()?;
            staged.persist(&path)?;

            // Persist the name before any sparse writes can begin. On other
            // platforms the atomic replacement provides process-restart recovery.
            #[cfg(unix)]
            if let Err(error) = File::open(parent)?.sync_all()
                && !matches!(
                    error.kind(),
                    io::ErrorKind::InvalidInput | io::ErrorKind::Unsupported
                )
            {
                return Err(error.into());
            }

            Ok(())
        })
    }
}

pub(super) async fn reset(path: &Path) -> Result<()> {
    let path = path.to_owned();
    disk(move || reset_sync(&path, &sidecar(&path))).await
}

fn reset_sync(path: &Path, metadata: &Path) -> Result<()> {
    match fs::OpenOptions::new().write(true).open(path) {
        Ok(file) => {
            file.set_len(0)?;
            file.sync_data()?;
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }

    match fs::remove_file(metadata) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}

pub(super) async fn clear(path: &Path) -> Result<()> {
    match tokio::fs::remove_file(sidecar(path)).await {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}
