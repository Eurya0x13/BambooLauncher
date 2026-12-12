//! Shared file-transfer runtime. Installation jobs retain their own publication and recovery state.
mod admission;
mod backoff;
mod cache;
#[cfg(test)]
pub(crate) use backoff::tests::{OK, note, serve};
pub(crate) use cache::ObjectCache;
mod http;
mod network;
mod range_state;
mod scheduler;
mod segments;
#[cfg(test)]
pub(crate) use scheduler::WINDOW;
pub(crate) use scheduler::dispatch;
pub(crate) mod trace;

pub(super) use admission::{Admission, Candidate, FileAdmission};
pub(super) use backoff::{retry, retry_after};
pub(super) use http::{
    Endpoint, JobHosts, MetadataActivity, Policy, Sample, SourcePolicy, metadata, query,
    tracked_metadata,
};

use anyhow::{Result, ensure};
use reqwest::{StatusCode, header};
use sha1::{Digest as _, Sha1};
#[cfg(not(target_os = "android"))]
use sha2::Sha256;
use sha2::Sha512;
use std::{
    collections::HashMap,
    fs,
    io::{self, Read, Seek as _},
    path::Path,
    sync::{Arc, LazyLock, Mutex, Weak},
    time::Duration,
};
use tokio::{fs::File, io::AsyncWriteExt as _, sync::Semaphore};

mod control;
pub(crate) use admission::Priority;
pub(crate) use control::Control;
pub(crate) const WORKERS: usize = 12;

const BUFFER: usize = 128 * 1024;
pub(super) const BASE_CACHE_LIMIT: usize = 8;
// Small hosts keep the existing I/O overlap. Larger hosts can verify more files
// in parallel while leaving CPU capacity for running games and network transfers.
pub(super) static CACHE_CHECK_LIMIT: LazyLock<usize> = LazyLock::new(|| {
    std::thread::available_parallelism()
        .map(|cores| cores.get().saturating_sub(2).clamp(BASE_CACHE_LIMIT, 12))
        .unwrap_or(BASE_CACHE_LIMIT)
});
// Cached-file hashing and transfer writes can make progress together. Both
// budgets are shared across installations.
static CACHE_CHECKS: LazyLock<Semaphore> = LazyLock::new(|| Semaphore::new(*CACHE_CHECK_LIMIT));
static DISK: Semaphore = Semaphore::const_new(8);
static SYNC: Semaphore = Semaphore::const_new(WORKERS);
static RUNTIME: LazyLock<io::Result<tokio::runtime::Runtime>> = LazyLock::new(|| {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("bamboo-transfer")
        .enable_all()
        .build()
});

fn runtime() -> Result<&'static tokio::runtime::Runtime> {
    RUNTIME
        .as_ref()
        .map_err(|e| anyhow::anyhow!("启动异步下载运行时: {e}"))
}

// Only enter from synchronous callers or Tokio's blocking pool. Network futures
// may borrow the installation plan, so they don't have to be 'static.
pub(crate) fn run<T>(f: impl Future<Output = Result<T>>) -> Result<T> {
    runtime()?.block_on(f)
}

pub(crate) fn spawn(task: impl Future<Output = ()> + Send + 'static) -> Result<()> {
    runtime()?.spawn(task);
    Ok(())
}

/// Allow an executor such as GPUI to await a synchronous catalog API without
/// running filesystem access, parsing or a nested block_on on its worker pool.
pub async fn catalog_request<T: Send + 'static>(
    work: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    static SLOTS: Semaphore = Semaphore::const_new(8);
    let permit = SLOTS.acquire().await?;
    runtime()?
        .spawn_blocking(move || {
            let _permit = permit;
            work()
        })
        .await?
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
    #[cfg(not(target_os = "android"))]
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
                sha1.eq_ignore_ascii_case(&hex::encode(first.finalize()))
                    && sha512.zip(second).is_none_or(|(expected, hash)| {
                        expected.eq_ignore_ascii_case(&hex::encode(hash.finalize()))
                    })
            }
            #[cfg(not(target_os = "android"))]
            (Self::Sha256(expected), Hash::Sha256(hash)) => {
                expected.eq_ignore_ascii_case(&hex::encode(hash.finalize()))
            }
            #[cfg(not(target_os = "android"))]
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
            #[cfg(not(target_os = "android"))]
            Self::Sha256(state) => state.update(bytes),
        }
    }
}

pub(super) async fn disk<T: Send + 'static>(
    f: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    blocking(&DISK, f).await
}

pub(super) async fn check_cache<T: Send + 'static>(
    f: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    blocking(&CACHE_CHECKS, f).await
}

async fn blocking<T: Send + 'static>(
    budget: &'static Semaphore,
    f: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    let permit = budget.acquire().await?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        f()
    })
    .await?
}

async fn open_output(path: &Path, offset: u64) -> Result<File> {
    let path = path.to_owned();
    disk(move || {
        let mut file = fs::File::options()
            .create(true)
            .write(true)
            .truncate(false)
            .open(path)?;
        if offset > 0 {
            file.seek(io::SeekFrom::Start(offset))?;
        } else if file.metadata()?.len() > 0 {
            // Truncating even an empty tempfile can trigger writeback on close on ext4.
            file.set_len(0)?;
        }
        Ok(File::from_std(file))
    })
    .await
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
    pub split: bool,
}

pub(super) struct Verified {
    pub bytes: u64,
    handle: Option<File>,
    durable: bool,
}

impl Verified {
    pub async fn sync(self, path: &Path, control: &Control, file: Option<u64>) -> Result<()> {
        if !self.durable {
            let waited = trace::now();
            let _slot = control.until_interrupted(SYNC.acquire()).await??;
            trace::phase("file.sync_wait", file, waited, None);
            let start = trace::now();
            let handle = match self.handle {
                Some(handle) => handle,
                None => File::options().write(true).open(path).await?,
            };
            handle.sync_all().await?;
            trace::phase("file.sync", file, start, Some(self.bytes));
        }
        control.check_cancelled()
    }
}

pub(super) fn archive(path: &Path, size: Option<u64>, multi: bool) -> bool {
    size.is_some_and(|size| size >= segments::THRESHOLD)
        && path.extension().is_some_and(|ext| {
            (multi && ext.eq_ignore_ascii_case("jar"))
                || ["zip", "mrpack", "gz", "xz", "tar", "7z"]
                    .iter()
                    .any(|format| ext.eq_ignore_ascii_case(format))
        })
}

pub(super) async fn discard_temporary_ranges(path: &Path) {
    let _ = range_state::clear(path).await;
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
            let length = file.metadata()?.len();
            if length == 0 || length > limit {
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

    #[cfg(test)]
    pub async fn fetch(
        &self,
        endpoint: &Endpoint<'_>,
        path: &Path,
        control: &Control,
        progress: &dyn Fn(u64, Option<u64>),
        verifying: &dyn Fn(),
    ) -> Result<u64> {
        Ok(self
            .fetch_verified(endpoint, None, path, control, progress, verifying)
            .await?
            .bytes)
    }

    pub async fn fetch_verified(
        &self,
        endpoint: &Endpoint<'_>,
        peer: Option<&Endpoint<'_>>,
        path: &Path,
        control: &Control,
        progress: &dyn Fn(u64, Option<u64>),
        verifying: &dyn Fn(),
    ) -> Result<Verified> {
        let mut io = trace::Io::default();
        let result = self
            .transfer(
                segments::Sources {
                    primary: endpoint,
                    peer,
                },
                path,
                control,
                progress,
                verifying,
                &mut io,
            )
            .await;
        io.finish(endpoint.sample.file);
        result
    }

    async fn transfer(
        &self,
        sources: segments::Sources<'_>,
        path: &Path,
        control: &Control,
        progress: &dyn Fn(u64, Option<u64>),
        verifying: &dyn Fn(),
        io: &mut trace::Io,
    ) -> Result<Verified> {
        ensure!(
            self.size.is_none_or(|n| n <= self.limit),
            "下载文件超过大小限制"
        );
        let endpoint = sources.primary;
        let large = self.size.is_some_and(|size| size >= segments::THRESHOLD);
        let split = large && self.split && endpoint.probe_ranges();
        let sparse = large && tokio::fs::try_exists(range_state::sidecar(path)).await?;
        if sparse && !split {
            range_state::reset(path).await?;
        }
        let prefix_start = trace::now();
        let (mut offset, mut hash) = if sparse {
            (0, self.digest.start())
        } else {
            self.prefix(path, control).await?
        };
        trace::phase(
            "file.prefix",
            endpoint.sample.file,
            prefix_start,
            Some(offset),
        );
        if offset > 0 && self.size.is_none_or(|n| n == offset) {
            if self.digest.matches(hash.clone()) {
                progress(offset, Some(offset));
                return Ok(Verified {
                    bytes: offset,
                    handle: None,
                    durable: false,
                });
            }
            if self.size == Some(offset) || offset >= self.limit {
                offset = 0;
                hash = self.digest.start();
            }
        }
        let mut full_response = None;
        if split && offset < self.size.unwrap_or(self.limit) {
            match self
                .segmented(sources, path, (offset, hash), control, progress, verifying)
                .await?
            {
                segments::Outcome::Complete(size) => {
                    return Ok(Verified {
                        bytes: size,
                        handle: None,
                        durable: true,
                    });
                }
                segments::Outcome::Single(body) => {
                    full_response = body;
                    offset = 0;
                    hash = self.digest.start();
                }
                segments::Outcome::Tail(start, state) => {
                    offset = start;
                    hash = state;
                }
            }
        }
        let tracing = trace::enabled();
        let clock = || tracing.then(std::time::Instant::now);
        loop {
            progress(offset, self.size);
            let mut body = match full_response.take() {
                Some(body) => body,
                None => {
                    endpoint
                        .get((offset > 0).then_some((offset, None)), None, control)
                        .await?
                }
            };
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
            let mut file = open_output(path, offset).await?;
            let mut output = tokio::io::BufWriter::with_capacity(BUFFER, &mut file);
            let mut bytes = offset;
            progress(bytes, total);
            loop {
                let chunk = match body.chunk(&endpoint.sample, control).await {
                    Ok(Some(chunk)) => chunk,
                    tail => {
                        let started = clock();
                        output.flush().await?;
                        io.writing += trace::elapsed(started);
                        tail?;
                        break;
                    }
                };
                bytes += chunk.len() as u64;
                ensure!(bytes <= total.unwrap_or(self.limit), "响应超出下载文件大小");
                let waited = clock();
                let _slot = DISK.acquire().await?;
                io.disk_wait += trace::elapsed(waited);
                let writing = clock();
                output.write_all(&chunk).await?;
                io.writing += trace::elapsed(writing);
                let verifying = clock();
                hash.update(&chunk);
                io.verification += trace::elapsed(verifying);
                progress(bytes, total);
            }
            drop(output);
            drop(body);
            if total.is_some_and(|n| bytes != n) {
                return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "下载文件不完整").into());
            }
            verifying();
            let verified = clock();
            let matches = self.digest.matches(hash);
            io.verification += trace::elapsed(verified);
            if matches {
                control.check_cancelled()?;
                return Ok(Verified {
                    bytes,
                    handle: Some(file),
                    durable: false,
                });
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

pub(super) async fn lock(
    path: &Path,
    control: &Control,
    candidate: Option<&Candidate>,
) -> Result<fs::File> {
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path.with_extension("lock"))?;
    loop {
        match lock.try_lock() {
            Ok(()) => {
                if let Some(candidate) = candidate {
                    candidate.enter(control).await?;
                }
                return Ok(lock);
            }
            Err(fs::TryLockError::WouldBlock) => {
                if let Some(candidate) = candidate {
                    candidate.park();
                }
                control
                    .until_interrupted(tokio::time::sleep(Duration::from_millis(80)))
                    .await?
            }
            Err(fs::TryLockError::Error(e)) => return Err(e.into()),
        }
    }
}

#[cfg(test)]
#[path = "../../../test/core/download/download_resume.rs"]
mod tests;
