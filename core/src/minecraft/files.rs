use std::{
    fs::{self, File},
    io::{self, Read, Seek as _, Write},
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context as _, Result, ensure};
use reqwest::header::HeaderValue;
use sha1::{Digest as _, Sha1};
use sha2::Sha512;
use tempfile::NamedTempFile;
use url::Url;

use super::{Control, Stage, local_mods::LocalModFiles, manifest::Artifact, mirror, transfer};

pub(super) const BUFFER_SIZE: usize = 64 * 1024;
pub(super) const METADATA_LIMIT: u64 = 16 * 1024 * 1024;
pub(super) const ARTIFACT_LIMIT: u64 = 512 * 1024 * 1024;

pub(super) enum TransferEvent {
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

pub(super) fn valid_path_component(name: &str) -> bool {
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

pub(super) fn archive_path(raw: &str) -> Result<PathBuf> {
    let mut path = PathBuf::new();
    for part in raw.split('/') {
        ensure!(valid_path_component(part), "归档包含无效的路径 {raw:?}");
        path.push(part);
    }

    Ok(path)
}

pub(super) fn official_url(url: &str) -> bool {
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

pub(super) fn secure_url(url: &Url) -> bool {
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
        && url.fragment().is_none()
}

#[derive(Clone)]
pub(super) enum CurseForgeAccess {
    Official(HeaderValue),
    Preview(Url),
}

impl CurseForgeAccess {
    pub(super) fn allows_download(&self, url: &Url) -> bool {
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

    pub(super) fn key(&self) -> Option<&HeaderValue> {
        match self {
            Self::Official(key) => Some(key),
            Self::Preview(_) => None,
        }
    }
}

pub(super) fn modrinth_cdn(url: &str) -> bool {
    Url::parse(url).is_ok_and(|url| secure_url(&url) && url.host_str() == Some("cdn.modrinth.com"))
}

pub(super) fn pack_host(url: &Url, redirect: bool) -> bool {
    secure_url(url)
        && url.host_str().is_some_and(|host| {
            PACK_HOSTS.contains(&host) || (redirect && PACK_REDIRECT_HOSTS.contains(&host))
        })
}

#[cfg(not(target_os = "android"))]
pub(super) fn fetch_metadata(control: &Control, url: &str) -> Result<Vec<u8>> {
    transfer::run(official_metadata(url, control, None))
}

pub(super) async fn official_metadata(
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

pub(super) fn game_metadata<T>(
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

pub(super) fn fetch_bytes(url: &str, limit: u64) -> Result<Vec<u8>> {
    transfer::run(transfer::metadata(
        url,
        transfer::Policy::Source(&Repository::Official),
        limit,
        false,
        &Control::default(),
    ))
}

pub(super) enum Repository {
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

    fn probe_ranges(&self, url: &str) -> bool {
        // The direct Mojang binary CDN has an expensive first response.
        !(matches!(self, Self::Official) && url.starts_with("https://piston-data.mojang.com/"))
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
pub(super) struct FileSpec {
    pub path: PathBuf,
    pub label: String,
    source: DownloadSource,
    pub sha1: String,
    pub size: Option<u64>,
    pub(super) local_mod_files: Option<Arc<LocalModFiles>>,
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
    pub(super) fn origin(&self) -> Option<url::Origin> {
        let raw = match &self.source {
            DownloadSource::Official(url)
            | DownloadSource::VerifiedUrl(url)
            | DownloadSource::CurseForge { url, .. } => url,
            DownloadSource::Pack { urls, .. } => urls.first()?,
        };
        Url::parse(raw).ok().map(|url| url.origin())
    }

    pub(super) fn official_url(&self) -> Option<&str> {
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

    pub(super) fn verified_url(filename: String, url: Url, sha1: String, size: u64) -> Self {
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

    pub(super) fn curseforge(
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

    pub(super) async fn maven(path: PathBuf, url: String, control: &Control) -> Result<Self> {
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

    pub(super) async fn fetch_ready(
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

    pub(super) async fn fetch_metadata(&self, root: &Path, control: &Control) -> Result<()> {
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

    pub(super) fn repair(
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

        let mut published = if let Ok(verified) = flight.published.try_lock() {
            verified
        } else {
            if let Some(candidate) = candidate {
                candidate.park();
            }

            let verified = control.until_interrupted(flight.published.lock()).await?;
            if let Some(candidate) = candidate {
                candidate.enter(control).await?;
            }

            verified
        };

        transfer::trace::phase("file.object_lock", file_trace, lock_wait, None);

        // A cooling download can keep the content lock. Another copy waits for
        // that lock before taking a slot, so it cannot block the owner's retry.
        tokio::fs::create_dir_all(parent).await?;
        let digest = transfer::Expected::Sha1(&self.sha1, self.sha512());

        // Shared runtime files are already verified in their final location.
        let consume = control.download_cache.is_none()
            || control
                .runtime_cache
                .as_ref()
                .is_some_and(|root| path.starts_with(root));
        let object_path = control
            .objects
            .as_ref()
            .filter(|_| !consume)
            .and_then(|cache| cache.path(digest));
        let prior = published.as_ref().map(File::try_clone).transpose()?;
        let sources = self.local_mod_files.as_ref();

        if prior.is_some()
            || object_path.is_some()
            || sources.is_some_and(|s| !s.candidates(self.size).is_empty())
        {
            let spec = self.clone();
            let target = path.to_owned();
            let local = Control {
                transport: control.disk_control(),
                ..Control::default()
            };
            let cached = object_path.clone();
            let reused = transfer::disk(move || {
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
                    for source in sources.candidates(spec.size) {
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
                *published = Some(File::open(path)?);
                return Ok(n);
            }
        }

        control.check_cancelled()?;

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
                    .fetch_verified(
                        &endpoint,
                        alternate.as_ref(),
                        &partial,
                        control,
                        &progress,
                        &verifying,
                    )
                    .await;

                if let Some(route) = route
                    && !result.as_ref().is_err_and(|e| e.is::<transfer::Paused>())
                    && control.check_cancelled().is_ok()
                {
                    route.record(&endpoint.sample, result.is_ok());
                }

                result
            },
        )
        .await?;

        // A durable file keeps its work permit through publication. Its HTTP
        // permits are already free, while the work permit bounds dirty writes.
        let _publication = control.download_cache.is_some().then_some(admission);
        let size = verified.bytes;

        if control.download_cache.is_some() {
            verified.sync(&partial, control, file_trace).await?;
        } else {
            drop(verified);
        }

        control.check_cancelled()?;
        let file = File::open(&partial)?;
        let publishing = transfer::trace::now();
        publish_download(&partial, path, size, consume, control).await?;

        if let (Some(cache), Some(entry)) = (&control.objects, object_path) {
            cache.retain(&partial, &entry, size).await;
        }

        transfer::trace::phase("file.publish", file_trace, publishing, Some(size));
        *published = Some(file);

        Ok(size)
    }

    fn endpoints(&self, control: &Control) -> Vec<DownloadEndpoint<'_>> {
        use transfer::Policy;

        match &self.source {
            DownloadSource::Official(url) => mirror::choices(url, self.size, control),
            #[cfg(test)]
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

    pub(super) fn cached(&self, path: &Path, control: &Control) -> Result<Option<u64>> {
        self.cached_with_buffer(path, control, None)
    }

    pub(super) fn cached_with_buffer(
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

pub(super) fn valid_hash(hash: &str) -> bool {
    hash.len() == 40 && hash.bytes().all(|c| c.is_ascii_hexdigit())
}

pub(super) fn file_sha1(file: &mut File, size: u64, control: &Control) -> Result<String> {
    let copied = copy_and_hash(
        file,
        &mut io::sink(),
        size,
        control,
        Transfer::Silent,
        false,
        &mut [0; BUFFER_SIZE],
    )?;
    ensure!(copied.size == size, "文件大小已变化");
    Ok(copied.sha1)
}

pub(super) fn valid_sha512(hash: &str) -> bool {
    hash.len() == 128 && hash.bytes().all(|c| c.is_ascii_hexdigit())
}

pub(super) fn verify(path: &Path, sha1: &str, size: Option<u64>, control: &Control) -> Result<()> {
    let file = copy_and_hash(
        &mut File::open(path).with_context(|| format!("打开 {}", path.display()))?,
        &mut io::sink(),
        size.unwrap_or(ARTIFACT_LIMIT),
        control,
        Transfer::Silent,
        false,
        &mut [0; BUFFER_SIZE],
    )?;
    ensure!(
        file.sha1.eq_ignore_ascii_case(sha1) && size.is_none_or(|expected| expected == file.size),
        "{} 的处理器产物校验失败",
        path.display()
    );
    Ok(())
}

pub(super) fn publish(
    path: &Path,
    input: &mut impl Read,
    sha1: Option<&str>,
    size: Option<u64>,
    control: &Control,
) -> Result<()> {
    publish_file(path, input, sha1, size, control, false).map(|_| ())
}

#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct FileDigest {
    pub sha1: String,
    pub size: u64,
}

pub(super) fn publish_if_damaged(
    path: &Path,
    input: &mut impl Read,
    sha1: Option<&str>,
    size: Option<u64>,
    control: &Control,
) -> Result<FileDigest> {
    publish_file(path, input, sha1, size, control, true)
}

fn publish_file(
    path: &Path,
    input: &mut impl Read,
    sha1: Option<&str>,
    size: Option<u64>,
    control: &Control,
    reuse_target: bool,
) -> Result<FileDigest> {
    let parent = path.parent().context("目标目录无效")?;
    fs::create_dir_all(parent)?;
    let mut temporary = NamedTempFile::new_in(parent)?;
    let limit = size.unwrap_or(ARTIFACT_LIMIT);
    let file = copy_and_hash(
        input,
        &mut temporary,
        limit,
        control,
        Transfer::Silent,
        false,
        &mut [0; BUFFER_SIZE],
    )?;

    ensure!(
        sha1.is_none_or(|hash| file.sha1.eq_ignore_ascii_case(hash))
            && size.is_none_or(|size| size == file.size),
        "{} 的文件长度或校验值不匹配",
        path.display()
    );
    control.check_cancelled()?;

    if !reuse_target || verify(path, &file.sha1, Some(file.size), control).is_err() {
        control.check_cancelled()?;
        temporary.flush()?;
        temporary.persist(path)?;
    }

    Ok(FileDigest {
        sha1: file.sha1,
        size: file.size,
    })
}

struct CopiedFile {
    size: u64,
    sha1: String,
    sha512: Option<String>,
}

fn copy_and_hash(
    reader: &mut impl Read,
    writer: &mut impl Write,
    limit: u64,
    control: &Control,
    transfer: Transfer<'_>,
    check_sha512: bool,
    buffer: &mut [u8; BUFFER_SIZE],
) -> Result<CopiedFile> {
    let mut hash = Sha1::new();
    let mut sha512 = check_sha512.then(Sha512::new);
    let mut size = 0;

    loop {
        control.check_cancelled()?;
        let length = reader.read(buffer).context("读取文件数据")?;
        if length == 0 {
            break;
        }

        size += length as u64;
        ensure!(size <= limit, "文件超过官方目录中的大小限制");
        let bytes = &buffer[..length];
        writer.write_all(bytes)?;
        hash.update(bytes);

        if let Some(sha512) = &mut sha512 {
            sha512.update(bytes);
        }

        transfer.received(size, control);
    }

    Ok(CopiedFile {
        size,
        sha1: hex::encode(hash.finalize()),
        sha512: sha512.map(|hash| hex::encode(hash.finalize())),
    })
}

async fn publish_download(
    part: &Path,
    path: &Path,
    size: u64,
    consume: bool,
    control: &Control,
) -> Result<()> {
    if consume {
        match tokio::fs::rename(part, path).await {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == io::ErrorKind::CrossesDevices => {}
            Err(e) => return Err(e.into()),
        }
    }

    let source = part.to_owned();
    let target = path.to_owned();
    let staged = transfer::disk(move || {
        let mut staged = NamedTempFile::new_in(target.parent().context("下载目录无效")?)?;
        ensure!(
            io::copy(&mut File::open(source)?, &mut staged)? == size,
            "下载缓存长度已变化"
        );
        Ok(staged)
    })
    .await?;

    control.check_cancelled()?;
    staged.persist(path)?;

    if consume {
        tokio::fs::remove_file(part).await?;
    }

    Ok(())
}

#[cfg(test)]
#[path = "../../../test/core/minecraft/files.rs"]
mod tests;

#[cfg(test)]
#[path = "../../../test/core/minecraft/object_cache.rs"]
mod object_cache;
