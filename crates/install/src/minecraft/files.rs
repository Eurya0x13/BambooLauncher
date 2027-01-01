mod policy;
mod verify;

use std::{
    fs::{self, File},
    io::{self, Read, Seek as _, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, OnceLock, Weak,
        atomic::{AtomicU64, Ordering},
    },
};

use anyhow::{Context as _, Result, ensure};
#[cfg(test)]
use reqwest::header::HeaderValue;
#[cfg(test)]
use sha1::{Digest as _, Sha1};
#[cfg(test)]
use sha2::Sha512;
use tempfile::NamedTempFile;
use url::Url;

use super::{Control, Stage, local_mods::LocalModFiles, manifest::Artifact, mirror, transfer};

pub use policy::*;
pub use verify::*;
use verify::{copy_and_hash, publish_download};

pub const BUFFER_SIZE: usize = 64 * 1024;
pub const METADATA_LIMIT: u64 = 16 * 1024 * 1024;
pub const ARTIFACT_LIMIT: u64 = 512 * 1024 * 1024;

// A queued miss can outlive the Flight that published the same runtime file.
// Overlapping tickets share one bit per 16-bit digest prefix. Collisions only
// cause another verification. The last ticket drops all hints and retains no files.
type Publications = OnceLock<Box<[AtomicU64; 1024]>>;

pub(super) struct RuntimeCache {
    root: PathBuf,
    publications: Arc<Publications>,
}

impl RuntimeCache {
    pub(super) fn new(root: PathBuf) -> Self {
        static ACTIVE: Mutex<Weak<Publications>> = Mutex::new(Weak::new());
        let mut active = ACTIVE.lock().unwrap();
        let publications = if let Some(shared) = active.upgrade() {
            shared.get_or_init(|| Box::new([const { AtomicU64::new(0) }; 1024]));
            shared
        } else {
            let shared = Arc::new(OnceLock::new());
            *active = Arc::downgrade(&shared);
            shared
        };

        Self { root, publications }
    }

    fn slot(&self, sha1: &str) -> Option<(&AtomicU64, u64)> {
        let bits = self.publications.get()?;
        let prefix = usize::from_str_radix(&sha1[..4], 16).expect("validated SHA-1");
        Some((&bits[prefix / 64], 1 << (prefix % 64)))
    }

    fn published(&self, sha1: &str) {
        if let Some((word, bit)) = self.slot(sha1) {
            word.fetch_or(bit, Ordering::Relaxed);
        }
    }

    fn may_have_changed(&self, sha1: &str) -> bool {
        self.slot(sha1)
            .is_some_and(|(word, bit)| word.load(Ordering::Relaxed) & bit != 0)
    }
}

pub enum TransferEvent {
    Bytes(u64),
    Verifying,
}

#[derive(Clone, Copy)]
enum Transfer<'a> {
    Silent,
    Worker(usize),
    Observed(&'a dyn Fn(TransferEvent)),
}

impl Transfer<'_> {
    fn received(self, bytes: u64, control: &Control) {
        match self {
            Self::Silent => {}
            Self::Worker(worker) => control.received(worker, bytes),
            Self::Observed(report) => report(TransferEvent::Bytes(bytes)),
        }
    }
}

#[derive(Clone)]
enum DownloadSource {
    Official(String),
    VerifiedUrl(String),
    Pack {
        urls: Vec<String>,
        sha512: String,
    },
    CurseForge {
        url: String,
        access: CurseForgeAccess,
    },
}

#[derive(Clone)]
pub struct FileSpec {
    pub path: PathBuf,
    pub label: String,
    source: DownloadSource,
    pub sha1: String,
    pub size: Option<u64>,
    pub local_mod_files: Option<Arc<LocalModFiles>>,
}

type DownloadEndpoint<'a> = (String, transfer::Policy<'a>, usize, Option<mirror::Choice>);

// Only use alternatives already declared for this object. Never synthesize a
// URL from another provider or override the user's manual source preference.
fn range_peer<'a>(
    endpoints: &'a [DownloadEndpoint<'a>],
    control: &Control,
) -> Option<(&'a str, transfer::Policy<'a>)> {
    if !control
        .mirror
        .as_ref()
        .is_some_and(|mirror| mirror.automatic())
        || endpoints.len() < 2
    {
        return None;
    }

    let primary = Url::parse(&endpoints[0].0).ok()?.origin();

    endpoints[1..].iter().find_map(|(url, policy, _, _)| {
        let origin = Url::parse(url).ok()?.origin();

        (primary != origin
            && !matches!(policy, transfer::Policy::Source(access) if !access.probe_ranges(url)))
        .then_some((url.as_str(), *policy))
    })
}

impl FileSpec {
    // Do not call mirror::choices until a file is actually dispatched. Merely
    // inspecting the queue must not advance adaptive source sampling.
    pub fn origin(&self) -> Option<url::Origin> {
        let raw = match &self.source {
            DownloadSource::Official(url)
            | DownloadSource::VerifiedUrl(url)
            | DownloadSource::CurseForge { url, .. } => url,
            DownloadSource::Pack { urls, .. } => urls.first()?,
        };
        Url::parse(raw).ok().map(|url| url.origin())
    }

    pub fn official_url(&self) -> Option<&str> {
        match &self.source {
            DownloadSource::Official(url) => Some(url),
            _ => None,
        }
    }

    pub fn new(path: PathBuf, label: String, url: String, sha1: String, size: Option<u64>) -> Self {
        Self {
            path,
            label,
            source: DownloadSource::Official(url),
            sha1,
            size,
            local_mod_files: None,
        }
    }

    pub fn verified_url(filename: String, url: Url, sha1: String, size: u64) -> Self {
        Self {
            path: PathBuf::from(&filename),
            label: filename,
            source: DownloadSource::VerifiedUrl(url.into()),
            sha1,
            size: Some(size),
            local_mod_files: None,
        }
    }

    pub fn pack(
        path: PathBuf,
        label: String,
        urls: Vec<String>,
        sha1: String,
        sha512: String,
        size: u64,
    ) -> Result<Self> {
        ensure!(
            valid_hash(&sha1) && valid_sha512(&sha512),
            "{label} 的文件哈希无效"
        );
        ensure!(size <= ARTIFACT_LIMIT, "{label} 超过单文件下载限制");
        ensure!(
            !urls.is_empty()
                && urls
                    .iter()
                    .all(|url| Url::parse(url).is_ok_and(|url| pack_host(&url, false))),
            "{label} 缺少有效的整合包下载地址"
        );

        Ok(Self {
            path,
            label,
            source: DownloadSource::Pack { urls, sha512 },
            sha1,
            size: Some(size),
            local_mod_files: None,
        })
    }

    pub fn curseforge(
        path: PathBuf,
        label: String,
        url: String,
        sha1: String,
        size: u64,
        access: CurseForgeAccess,
    ) -> Result<Self> {
        ensure!(
            Url::parse(&url).is_ok_and(|url| access.allows_download(&url)),
            "{label} 的 CurseForge 下载地址无效"
        );
        ensure!(
            valid_hash(&sha1) && (1..=ARTIFACT_LIMIT).contains(&size),
            "{label} 的文件校验信息无效"
        );

        Ok(Self {
            path,
            label,
            source: DownloadSource::CurseForge { url, access },
            sha1,
            size: Some(size),
            local_mod_files: None,
        })
    }

    pub fn for_maven(path: PathBuf, url: String, control: &Control) -> Result<Self> {
        transfer::run(Self::maven(path, url, control))
    }

    pub async fn maven(path: PathBuf, url: String, control: &Control) -> Result<Self> {
        let file = path.file_name().context("依赖文件名为空")?;
        let label = file.to_string_lossy().into_owned();
        let checksum = |bytes: Vec<u8>| {
            let sha1 = std::str::from_utf8(&bytes)?
                .split_whitespace()
                .next()
                .unwrap_or_default();
            ensure!(valid_hash(sha1), "{label} 的 SHA-1 无效");
            Ok(sha1.to_owned())
        };
        let checksum_url = format!("{url}.sha1");
        let sha1 = mirror::download(&checksum_url, control, 4096, checksum, async |_| {
            checksum(
                transfer::metadata(
                    &checksum_url,
                    transfer::Policy::Source(&Repository::Official),
                    4096,
                    false,
                    control,
                )
                .await?,
            )
        })
        .await
        .with_context(|| format!("获取 {label} 的 SHA-1"))?;

        Ok(Self::new(path, label, url, sha1, None))
    }

    pub fn artifact(path: PathBuf, label: String, artifact: Artifact) -> Self {
        Self::new(
            path,
            label,
            artifact.url,
            artifact.sha1,
            Some(artifact.size),
        )
    }

    pub fn fetch(&self, root: &Path, control: &Control, worker: Option<usize>) -> Result<()> {
        transfer::run(self.fetch_with(
            root,
            control,
            worker.map_or(Transfer::Silent, Transfer::Worker),
            true,
            None,
            None,
        ))
    }

    pub async fn fetch_ready(
        &self,
        root: &Path,
        control: &Control,
        worker: usize,
        stage: Option<Stage>,
        candidate: Option<&transfer::Candidate>,
    ) -> Result<()> {
        self.fetch_with(
            root,
            control,
            Transfer::Worker(worker),
            false,
            stage,
            candidate,
        )
        .await
    }

    pub async fn fetch_metadata(&self, root: &Path, control: &Control) -> Result<()> {
        self.fetch_with(
            root,
            control,
            Transfer::Silent,
            true,
            Some(Stage::Metadata),
            None,
        )
        .await
    }

    pub fn repair(
        &self,
        root: &Path,
        control: &Control,
        report: &dyn Fn(TransferEvent),
    ) -> Result<()> {
        transfer::run(self.fetch_with(root, control, Transfer::Observed(report), true, None, None))
    }

    async fn fetch_with(
        &self,
        root: &Path,
        control: &Control,
        transfer: Transfer<'_>,
        check_target: bool,
        stage: Option<Stage>,
        candidate: Option<&transfer::Candidate>,
    ) -> Result<()> {
        ensure!(
            valid_hash(&self.sha1),
            "官方目录中 {} 的 SHA-1 无效",
            self.label
        );
        let path = root.join(&self.path);
        let priority = stage.unwrap_or_else(|| control.progress.lock().unwrap().completed.stage);
        let file_trace = transfer::trace::begin(priority, self.size);

        if let Transfer::Worker(worker) = transfer {
            control.begin_in(worker, &self.label, stage);
        }

        let mut temporary = None;
        let mut check_target = check_target;
        let result = loop {
            if let Err(error) = control.ready().await {
                break Err(error);
            }

            if let Some(candidate) = candidate
                && let Err(error) = candidate.enter(control).await
            {
                break Err(error);
            }

            if check_target {
                check_target = false;
                let spec = self.clone();
                let target = path.clone();
                let local = Control {
                    transport: control.disk_control(),
                    ..Control::default()
                };

                match transfer::check_cache(move || spec.cached(&target, &local)).await {
                    Ok(Some(size)) => break Ok(size),
                    Ok(None) => {}
                    Err(e) => break Err(e),
                }
            }

            match self
                .fetch_or_reuse(
                    &path,
                    control,
                    transfer,
                    &mut temporary,
                    priority,
                    candidate,
                    file_trace,
                )
                .await
            {
                Err(e) if e.is::<transfer::Paused>() => {
                    if let Some(candidate) = candidate {
                        candidate.park();
                    }

                    continue;
                }
                other => break other,
            }
        };

        if let Transfer::Worker(worker) = transfer {
            control.end(worker, result.as_ref().ok().copied());
        }

        transfer::trace::end(file_trace, result.as_ref().ok().copied());

        if let Some(temporary) = &temporary
            && transfer::archive(&self.path, self.size, true)
        {
            transfer::discard_temporary_ranges(temporary).await;
        }

        result
            .map(|_| ())
            .with_context(|| format!("处理 {}", self.label))
    }

    async fn fetch_or_reuse(
        &self,
        path: &Path,
        control: &Control,
        transfer: Transfer<'_>,
        temporary: &mut Option<tempfile::TempPath>,
        stage: Stage,
        candidate: Option<&transfer::Candidate>,
        file_trace: Option<u64>,
    ) -> Result<u64> {
        let parent = path.parent().context("下载目录无效")?;
        let key = format!(
            "{}-{}-{}",
            self.sha1.to_ascii_lowercase(),
            self.sha512().unwrap_or_default().to_ascii_lowercase(),
            self.size.map(|n| n.to_string()).unwrap_or_default()
        );
        let flight = transfer::Flight::new(key.clone());
        let lock_wait = transfer::trace::now();

        let (mut published, waited) = if let Ok(verified) = flight.published.try_lock() {
            (verified, false)
        } else {
            if let Some(candidate) = candidate {
                candidate.park();
            }

            let verified = control.until_interrupted(flight.published.lock()).await?;
            if let Some(candidate) = candidate {
                candidate.enter(control).await?;
            }

            (verified, true)
        };

        transfer::trace::phase("file.object_lock", file_trace, lock_wait, None);

        let digest = transfer::Expected::Sha1(&self.sha1, self.sha512());

        // Shared runtime files are already verified in their final location.
        let runtime = control
            .runtime_cache
            .as_ref()
            .filter(|cache| path.starts_with(&cache.root));
        let consume = control.download_cache.is_none() || runtime.is_some();
        let in_memory = consume
            && self
                .size
                .is_some_and(|n| n > 0 && n <= transfer::SMALL_FILE_THRESHOLD);

        if !in_memory {
            // A cooling download can keep the content lock. Another copy waits for
            // that lock before taking a slot, so it cannot block the owner's retry.
            tokio::fs::create_dir_all(parent).await?;
        }

        let object_path = control
            .objects
            .as_ref()
            .filter(|_| !consume)
            .and_then(|cache| cache.path(digest));
        let prior = published.as_ref().map(File::try_clone).transpose()?;
        let sources = self.local_mod_files.as_ref();
        let recheck = waited
            || prior.is_some()
            || runtime.is_some_and(|cache| cache.may_have_changed(&self.sha1));

        // Publish the hint before releasing the content lock. A waiter can join
        // during the rename, after the writer decided whether to keep a handle.
        let mut publish = async |handle: Option<File>| {
            if let Some(cache) = runtime {
                cache.published(&self.sha1);
            }

            if let Some(file) = handle {
                *published = Some(file);
            } else if Arc::strong_count(&flight.published) > 1
                && let Ok(file) = tokio::fs::File::open(path).await
            {
                *published = Some(file.into_std().await);
            }
        };

        if recheck
            || object_path.is_some()
            || sources.is_some_and(|s| !s.candidates(self.size).is_empty())
        {
            if in_memory {
                tokio::fs::create_dir_all(parent).await?;
            }

            let spec = self.clone();
            let target = path.to_owned();
            let local = Control {
                transport: control.disk_control(),
                ..Control::default()
            };
            let cached = object_path.clone();
            let reused = transfer::disk(move || {
                // A shared handle may refer to a different destination or to a
                // replaced inode. Only trust the bytes currently at this target.
                if recheck
                    && fs::symlink_metadata(&target).is_ok_and(|meta| meta.is_file())
                    && let Ok(Some(n)) = spec.cached(&target, &local)
                {
                    local.check_cancelled()?;
                    return Ok(Some(n));
                }

                if let Some(mut file) = prior {
                    file.rewind()?;

                    if let Ok(n) = spec.store_reader(&mut file, &target, &local, Transfer::Silent) {
                        return Ok(Some(n));
                    }
                }

                if let Some(cached) = cached
                    && fs::symlink_metadata(&cached)
                        .is_ok_and(|m| m.is_file() && spec.size.is_none_or(|n| n == m.len()))
                    && let Ok(mut file) = File::open(cached)
                    && let Ok(n) = spec.store_reader(&mut file, &target, &local, Transfer::Silent)
                {
                    return Ok(Some(n));
                }

                if let Some(sources) = &spec.local_mod_files {
                    for source in sources.candidates_for(&spec) {
                        local.check_cancelled()?;

                        if let Ok(Some(n)) =
                            spec.copy_local(source, &target, &local, Transfer::Silent)
                        {
                            return Ok(Some(n));
                        }
                    }
                }

                Ok(None)
            })
            .await?;

            if let Some(n) = reused {
                publish(None).await;
                return Ok(n);
            }
        }

        control.check_cancelled()?;

        if in_memory {
            let queued = transfer::trace::now();
            let mut admission =
                transfer::FileAdmission::acquire(control, stage.into(), self.size, candidate)
                    .await?;
            transfer::trace::phase("file.admission", file_trace, queued, self.size);
            let endpoints = self.endpoints(control);
            let mut per_source: Vec<usize> = endpoints.iter().map(|e| e.2).collect();
            let object = transfer::Object {
                size: self.size,
                limit: ARTIFACT_LIMIT,
                digest,
                split: false,
            };
            let progress = |n, _| transfer.received(n, control);
            let verifying = || {
                if let Transfer::Observed(f) = transfer {
                    f(TransferEvent::Verifying);
                }
            };

            let bytes = transfer::retry(
                control,
                endpoints.iter().map(|e| e.2),
                Some(&mut admission),
                async |index| {
                    let left = per_source[index];
                    per_source[index] = left.saturating_sub(1);
                    let slow_guard = left > 1;
                    let (url, policy, _, route) = &endpoints[index];
                    let endpoint = transfer::Endpoint {
                        url,
                        policy: *policy,
                        sample: transfer::Sample {
                            file: file_trace,
                            ..Default::default()
                        },
                    };
                    let result = object
                        .fetch_in_memory(&endpoint, control, &progress, &verifying, slow_guard)
                        .await;

                    if let Some(route) = route
                        && !result.as_ref().is_err_and(|e| e.is::<transfer::Paused>())
                        && control.check_cancelled().is_ok()
                    {
                        route.record(&endpoint.sample, result.as_ref().map(|_| ()));
                    }

                    result
                },
            )
            .await?;

            let size = bytes.len() as u64;
            let publishing = transfer::trace::now();
            let target = path.to_owned();
            let parent_dir = parent.to_owned();
            let need_handle = Arc::strong_count(&flight.published) > 1;
            let handle = transfer::disk(move || {
                let mut staged = match NamedTempFile::new_in(&parent_dir) {
                    Ok(file) => file,
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {
                        fs::create_dir_all(&parent_dir)?;
                        NamedTempFile::new_in(&parent_dir)?
                    }
                    Err(e) => return Err(e.into()),
                };
                staged.write_all(&bytes)?;
                staged.persist(&target)?;
                Ok(if need_handle {
                    Some(File::open(&target)?)
                } else {
                    None
                })
            })
            .await?;

            transfer::trace::phase("file.publish", file_trace, publishing, Some(size));

            publish(handle).await;

            return Ok(size);
        }

        // Ticket caches survive a restart. Downloads without a ticket stage beside their
        // destination.
        let partial = if let Some(cache) = &control.download_cache {
            tokio::fs::create_dir_all(cache).await?;
            cache.join(key).with_extension("part")
        } else {
            if temporary.is_none() {
                *temporary = Some(NamedTempFile::new_in(parent)?.into_temp_path());
            }

            temporary.as_ref().unwrap().to_path_buf()
        };

        let lock_wait = transfer::trace::now();

        let _lock = if control.download_cache.is_some() {
            Some(transfer::lock(&partial, control, candidate).await?)
        } else {
            None
        };

        transfer::trace::phase("file.ticket_lock", file_trace, lock_wait, None);
        let queued = transfer::trace::now();
        let mut admission =
            transfer::FileAdmission::acquire(control, stage.into(), self.size, candidate).await?;
        transfer::trace::phase("file.admission", file_trace, queued, self.size);
        let endpoints = self.endpoints(control);
        let mut per_source: Vec<usize> = endpoints.iter().map(|e| e.2).collect();
        let peer = if transfer::archive(&self.path, self.size, true) {
            range_peer(&endpoints, control)
        } else {
            None
        };

        let object = transfer::Object {
            size: self.size,
            limit: ARTIFACT_LIMIT,
            digest,
            split: transfer::archive(&self.path, self.size, peer.is_some()),
        };
        let progress = |n, _| transfer.received(n, control);
        let verifying = || {
            if let Transfer::Observed(f) = transfer {
                f(TransferEvent::Verifying);
            }
        };

        // Retries must not keep borrowing a source that already failed.
        let mut peer = peer;
        let verified = transfer::retry(
            control,
            endpoints.iter().map(|e| e.2),
            Some(&mut admission),
            async |index| {
                let left = per_source[index];
                per_source[index] = left.saturating_sub(1);
                let slow_guard = left > 1;
                let (url, policy, _, route) = &endpoints[index];
                let endpoint = transfer::Endpoint {
                    url,
                    policy: *policy,
                    sample: transfer::Sample {
                        file: file_trace,
                        ..Default::default()
                    },
                };
                let alternate = peer.take().map(|(url, policy)| transfer::Endpoint {
                    url,
                    policy,
                    sample: transfer::Sample {
                        file: file_trace,
                        ..Default::default()
                    },
                });
                let result = object
                    .fetch_verified_with_guard(
                        &endpoint,
                        alternate.as_ref(),
                        &partial,
                        control,
                        &progress,
                        &verifying,
                        slow_guard,
                    )
                    .await;

                if let Some(route) = route
                    && !result.as_ref().is_err_and(|e| e.is::<transfer::Paused>())
                    && control.check_cancelled().is_ok()
                {
                    route.record(&endpoint.sample, result.as_ref().map(|_| ()));
                }

                result
            },
        )
        .await?;

        // A durable file keeps its work permit through publication. Its HTTP
        // permits are already free, while the work permit bounds dirty writes.
        let _publication = control.download_cache.is_some().then_some(admission);
        let size = verified.bytes;

        // Syncing thousands of tiny assets individually stalls flash storage.
        // Persist large downloads with fsync; small files rely on atomic rename + SHA-1.
        const SYNC_THRESHOLD: u64 = 4 * 1024 * 1024;
        if control.download_cache.is_some() && size >= SYNC_THRESHOLD {
            verified.sync(&partial, control, file_trace).await?;
        } else {
            drop(verified);
        }

        control.check_cancelled()?;
        let file = if Arc::strong_count(&flight.published) > 1 {
            Some(tokio::fs::File::open(&partial).await?.into_std().await)
        } else {
            None
        };
        let publishing = transfer::trace::now();
        publish_download(&partial, path, size, consume, control).await?;

        if let (Some(cache), Some(entry)) = (&control.objects, object_path) {
            cache.retain(&partial, &entry, size).await;
        }

        transfer::trace::phase("file.publish", file_trace, publishing, Some(size));

        publish(file).await;

        Ok(size)
    }

    fn endpoints(&self, control: &Control) -> Vec<DownloadEndpoint<'_>> {
        use transfer::Policy;

        match &self.source {
            DownloadSource::Official(url) => mirror::choices(url, self.size, control),
            #[cfg(any(test, feature = "test-support"))]
            DownloadSource::VerifiedUrl(url) if url.starts_with("http://") => {
                vec![(url.clone(), Policy::Loopback, 3, None)]
            }
            DownloadSource::VerifiedUrl(url) => vec![(url.clone(), Policy::Verified, 3, None)],
            DownloadSource::CurseForge { url, access } => {
                vec![(url.clone(), Policy::Source(access), 3, None)]
            }
            DownloadSource::Pack { urls, .. } => urls
                .iter()
                .map(|url| (url.clone(), Policy::Source(&Repository::Pack), 3, None))
                .collect(),
        }
    }

    pub fn cached(&self, path: &Path, control: &Control) -> Result<Option<u64>> {
        self.cached_with_buffer(path, control, None)
    }

    pub fn cached_with_buffer(
        &self,
        path: &Path,
        control: &Control,
        buffer: Option<&mut [u8; BUFFER_SIZE]>,
    ) -> Result<Option<u64>> {
        let mut file = match File::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let size = file.metadata()?.len();

        if !self
            .size
            .map_or(size <= ARTIFACT_LIMIT, |wanted| size == wanted)
        {
            return Ok(None);
        }

        let mut verify = |buffer: &mut [u8; BUFFER_SIZE]| {
            copy_and_hash(
                &mut file,
                &mut io::sink(),
                self.size.unwrap_or(ARTIFACT_LIMIT),
                control,
                Transfer::Silent,
                self.sha512().is_some(),
                buffer,
            )
        };
        let copied = match buffer {
            Some(buffer) => verify(buffer)?,
            None => verify(&mut [0; BUFFER_SIZE])?,
        };

        Ok(self.matches(&copied).then_some(copied.size))
    }

    fn copy_local(
        &self,
        source: &Path,
        path: &Path,
        control: &Control,
        transfer: Transfer<'_>,
    ) -> Result<Option<u64>> {
        let mut source = File::open(source)?;
        let metadata = source.metadata()?;

        if !metadata.is_file() || self.size != Some(metadata.len()) {
            return Ok(None);
        }

        // Only the verified temporary copy is published, even if the source changes mid-copy.
        self.store_reader(&mut source, path, control, transfer)
            .map(Some)
    }

    fn store_reader(
        &self,
        input: &mut impl Read,
        path: &Path,
        control: &Control,
        transfer: Transfer<'_>,
    ) -> Result<u64> {
        let parent = path.parent().context("下载目录无效")?;
        let mut staged = NamedTempFile::new_in(parent)?;
        let copied = copy_and_hash(
            input,
            &mut staged,
            self.size.unwrap_or(ARTIFACT_LIMIT),
            control,
            transfer,
            self.sha512().is_some(),
            &mut [0; BUFFER_SIZE],
        )?;

        if let Transfer::Observed(report) = transfer {
            report(TransferEvent::Verifying);
        }

        ensure!(self.matches(&copied), "文件长度或哈希校验失败");
        control.check_cancelled()?;
        staged.flush()?;
        staged
            .persist(path)
            .with_context(|| format!("写入 {}", path.display()))?;

        Ok(copied.size)
    }

    fn sha512(&self) -> Option<&str> {
        match &self.source {
            DownloadSource::Official(_)
            | DownloadSource::VerifiedUrl(_)
            | DownloadSource::CurseForge { .. } => None,
            DownloadSource::Pack { sha512, .. } => Some(sha512),
        }
    }

    fn matches(&self, file: &CopiedFile) -> bool {
        self.size.is_none_or(|expected| file.size == expected)
            && file.sha1.eq_ignore_ascii_case(&self.sha1)
            && self.sha512().is_none_or(|expected| {
                file.sha512
                    .as_deref()
                    .is_some_and(|hash| hash.eq_ignore_ascii_case(expected))
            })
    }
}

#[cfg(test)]
#[path = "../../../../test/core/minecraft/files.rs"]
mod tests;

#[cfg(test)]
#[path = "../../../../test/core/minecraft/object_cache.rs"]
mod object_cache;
