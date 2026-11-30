//! Shared file-transfer runtime. Installation jobs retain their own publication and recovery state.
mod http;

pub(super) use http::{Endpoint, Policy, Sample, retryable};

use anyhow::{Result, ensure};
use reqwest::{StatusCode, header};
use sha1::{Digest as _, Sha1};
use sha2::{Sha256, Sha512};
use std::{
    collections::HashMap,
    fs,
    io::{self, Read},
    path::Path,
    sync::{Arc, LazyLock, Mutex, Weak},
    time::Duration,
};
use tokio::{
    fs::File,
    io::{AsyncSeekExt as _, AsyncWriteExt as _},
    sync::Semaphore,
};

use super::Control;

const BUFFER: usize = 128 * 1024;
static DISK: Semaphore = Semaphore::const_new(4);
static RUNTIME: LazyLock<io::Result<tokio::runtime::Runtime>> = LazyLock::new(|| {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("bamboo-transfer")
        .enable_all()
        .build()
});

pub(super) fn run<T>(f: impl Future<Output = Result<T>>) -> Result<T> {
    RUNTIME
        .as_ref()
        .map_err(|e| anyhow::anyhow!("启动异步下载运行时: {e}"))?
        .block_on(f)
}

#[derive(Debug)]
pub(super) struct Paused;
impl std::fmt::Display for Paused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("下载已暂停")
    }
}
impl std::error::Error for Paused {}

#[derive(Clone, Copy)]
pub(super) enum Expected<'a> {
    Sha1(&'a str, Option<&'a str>),
    #[cfg(not(target_os = "android"))]
    Sha256(&'a str),
}

#[derive(Clone)]
enum Hash {
    Sha1(Sha1, Option<Box<Sha512>>),
    Sha256(Sha256),
}
impl Expected<'_> {
    fn start(self) -> Hash {
        match self {
            Self::Sha1(_, sha512) => {
                Hash::Sha1(Sha1::new(), sha512.map(|_| Box::new(Sha512::new())))
            }
            #[cfg(not(target_os = "android"))]
            Self::Sha256(_) => Hash::Sha256(Sha256::new()),
        }
    }
    fn matches(self, hash: Hash) -> bool {
        match (self, hash) {
            (Self::Sha1(sha1, sha512), Hash::Sha1(first, second)) => {
                sha1.eq_ignore_ascii_case(&format!("{:x}", first.finalize()))
                    && sha512.zip(second).is_none_or(|(expected, hash)| {
                        expected.eq_ignore_ascii_case(&format!("{:x}", hash.finalize()))
                    })
            }
            #[cfg(not(target_os = "android"))]
            (Self::Sha256(expected), Hash::Sha256(hash)) => {
                expected.eq_ignore_ascii_case(&format!("{:x}", hash.finalize()))
            }
            _ => false,
        }
    }
}
impl Hash {
    fn update(&mut self, bytes: &[u8]) {
        match self {
            Self::Sha1(first, second) => {
                first.update(bytes);
                if let Some(second) = second {
                    second.update(bytes);
                }
            }
            Self::Sha256(state) => state.update(bytes),
        }
    }
}

pub(super) async fn disk<T: Send + 'static>(
    f: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    let permit = DISK.acquire().await?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        f()
    })
    .await?
}

// Entries live only while at least one installer is acquiring this verified content.
type Published = tokio::sync::Mutex<Option<fs::File>>;
static FLIGHTS: LazyLock<Mutex<HashMap<String, Weak<Published>>>> = LazyLock::new(Mutex::default);
pub(super) struct Flight {
    key: String,
    pub published: Arc<Published>,
}
impl Flight {
    pub fn new(key: String) -> Self {
        let mut flights = FLIGHTS.lock().unwrap();
        let entry = flights.entry(key.clone()).or_default();
        let published = entry.upgrade().unwrap_or_else(|| {
            let published = Arc::new(Published::default());
            *entry = Arc::downgrade(&published);
            published
        });
        Self { key, published }
    }
}
impl Drop for Flight {
    fn drop(&mut self) {
        let mut flights = FLIGHTS.lock().unwrap();
        if Arc::strong_count(&self.published) == 1 {
            flights.remove(&self.key);
        }
    }
}

pub(super) struct Object<'a> {
    pub size: Option<u64>,
    pub limit: u64,
    pub digest: Expected<'a>,
}

impl Object<'_> {
    // A resume prefix must be read once to reconstruct the hash. A complete cached file can
    // immediately use that same digest. No network read is counted for either operation.
    async fn prefix(&self, path: &Path, control: &Control) -> Result<(u64, Hash)> {
        let mut hash = self.digest.start();
        let path = path.to_owned();
        let limit = self.size.unwrap_or(self.limit);
        let cancel = control.cancelled.clone();
        disk(move || {
            let mut file = match fs::File::open(&path) {
                Ok(file) => file,
                Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok((0, hash)),
                Err(e) => return Err(e.into()),
            };
            if file.metadata()?.len() > limit {
                return Ok((0, hash));
            }
            let mut size = 0;
            let mut buffer = vec![0; BUFFER];
            loop {
                ensure!(
                    !cancel.load(std::sync::atomic::Ordering::Relaxed),
                    "已取消下载"
                );
                let n = file.read(&mut buffer)?;
                if n == 0 {
                    return Ok((size, hash));
                }
                size += n as u64;
                ensure!(size <= limit, "缓存文件大小发生变化");
                hash.update(&buffer[..n]);
            }
        })
        .await
    }

    pub async fn fetch(
        &self,
        endpoint: &Endpoint<'_>,
        path: &Path,
        control: &Control,
        progress: &dyn Fn(u64, Option<u64>),
        verifying: &dyn Fn(),
    ) -> Result<u64> {
        ensure!(
            self.size.is_none_or(|n| n <= self.limit),
            "下载文件超过大小限制"
        );
        let (mut offset, mut hash) = self.prefix(path, control).await?;
        if offset > 0 && self.size.is_none_or(|n| n == offset) {
            if self.digest.matches(hash.clone()) {
                progress(offset, Some(offset));
                return Ok(offset);
            }
            if self.size == Some(offset) || offset >= self.limit {
                offset = 0;
                hash = self.digest.start();
            }
        }
        loop {
            progress(offset, self.size);
            let mut body = endpoint
                .get((offset > 0).then_some((offset, None)), control)
                .await?;
            let status = body.response.status();
            let resumed = offset > 0 && status == StatusCode::PARTIAL_CONTENT;
            let total = if resumed {
                let interval = interval(&body);
                if let Some((start, end, total)) = interval
                    && start == offset
                    && end + 1 == total
                    && total <= self.limit
                    && self.size.is_none_or(|n| n == total)
                {
                    Some(total)
                } else {
                    offset = 0;
                    hash = self.digest.start();
                    continue;
                }
            } else if offset > 0 && status == StatusCode::RANGE_NOT_SATISFIABLE {
                offset = 0;
                hash = self.digest.start();
                continue;
            } else {
                ensure!(
                    status == StatusCode::OK && identity(&body),
                    "无效的完整下载响应 {status}"
                );
                let length = body.response.content_length();
                ensure!(
                    length
                        .is_none_or(|n| n <= self.limit && self.size.is_none_or(|size| n == size)),
                    "下载长度与清单不一致"
                );
                offset = 0;
                hash = self.digest.start();
                self.size.or(length)
            };
            let mut file = File::options()
                .create(true)
                .write(true)
                .truncate(!resumed)
                .open(path)
                .await?;
            file.seek(io::SeekFrom::Start(offset)).await?;
            let mut bytes = offset;
            progress(bytes, total);
            while let Some(chunk) = body.chunk(&endpoint.sample, control).await? {
                bytes += chunk.len() as u64;
                ensure!(bytes <= total.unwrap_or(self.limit), "响应超出下载文件大小");
                let _slot = DISK.acquire().await?;
                file.write_all(&chunk).await?;
                file.flush().await?;
                hash.update(&chunk);
                progress(bytes, total);
            }
            drop(body);
            if total.is_some_and(|n| bytes != n) {
                return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "下载文件不完整").into());
            }
            verifying();
            if self.digest.matches(hash) {
                control.check_cancelled()?;
                file.sync_all().await?;
                return Ok(bytes);
            }
            file.set_len(0).await?;
            ensure!(resumed, "文件长度或哈希校验失败");
            offset = 0;
            hash = self.digest.start();
        }
    }
}

fn identity(body: &http::Body) -> bool {
    body.response
        .headers()
        .get(header::CONTENT_ENCODING)
        .is_none_or(|v| v.as_bytes().eq_ignore_ascii_case(b"identity"))
}
fn interval(body: &http::Body) -> Option<(u64, u64, u64)> {
    if !identity(body) {
        return None;
    }
    let (range, total) = body
        .response
        .headers()
        .get(header::CONTENT_RANGE)?
        .to_str()
        .ok()?
        .strip_prefix("bytes ")?
        .split_once('/')?;
    let (start, end) = range.split_once('-')?;
    let (start, end, total) = (
        start.parse::<u64>().ok()?,
        end.parse::<u64>().ok()?,
        total.parse::<u64>().ok()?,
    );
    (start <= end
        && end < total
        && body
            .response
            .content_length()
            .is_none_or(|n| n == end - start + 1))
    .then_some((start, end, total))
}

pub(super) async fn retry_delay(control: &Control, attempt: usize) -> Result<()> {
    control
        .until_interrupted(tokio::time::sleep(Duration::from_millis(
            250 * (attempt as u64 + 1),
        )))
        .await
}

pub(super) async fn lock(path: &Path, control: &Control) -> Result<fs::File> {
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path.with_extension("lock"))?;
    loop {
        match lock.try_lock() {
            Ok(()) => return Ok(lock),
            Err(fs::TryLockError::WouldBlock) => {
                control
                    .until_interrupted(tokio::time::sleep(Duration::from_millis(80)))
                    .await?
            }
            Err(fs::TryLockError::Error(e)) => return Err(e.into()),
        }
    }
}

#[cfg(test)]
#[path = "../../../../test/core/minecraft/download_resume.rs"]
mod tests;
