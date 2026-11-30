use std::{
    fs::{self, File},
    io::{self, Read, Seek, Write},
    path::{Path, PathBuf},
    sync::Arc,
    thread,
    time::Duration,
};

use anyhow::{Context as _, Result, ensure};
use sha1::{Digest as _, Sha1};
use sha2::Sha512;
use tempfile::NamedTempFile;
use ureq::http::HeaderValue;
use url::Url;

use super::{Control, local_mods::LocalModFiles, manifest::Artifact, mirror, resume};

const BUFFER_SIZE: usize = 64 * 1024;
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

pub(super) fn agent() -> ureq::Agent {
    configured_agent(false, 12, 20)
}

pub(super) fn preview_agent() -> ureq::Agent {
    configured_agent(true, 12, 20)
}

pub(super) fn mirror_agent() -> ureq::Agent {
    configured_agent(false, 5, 8)
}

fn configured_agent(preview: bool, connect_seconds: u64, response_seconds: u64) -> ureq::Agent {
    let config = ureq::Agent::config_builder();
    let config = if preview { config.proxy(None) } else { config };
    config
        .https_only(!preview)
        .user_agent(concat!("BambooLauncher/", env!("CARGO_PKG_VERSION")))
        .max_redirects(0)
        .timeout_connect(Some(Duration::from_secs(connect_seconds)))
        .timeout_global(Some(Duration::from_secs(120)))
        .timeout_recv_response(Some(Duration::from_secs(response_seconds)))
        .timeout_per_read(Some(Duration::from_secs(20)))
        .max_idle_connections_per_host(8)
        .build()
        .into()
}

fn response(agent: &ureq::Agent, url: &str) -> Result<ureq::http::Response<ureq::Body>> {
    artifact_response(agent, url, 0)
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

fn artifact_response(
    agent: &ureq::Agent,
    url: &str,
    offset: u64,
) -> Result<ureq::http::Response<ureq::Body>> {
    ensure!(official_url(url), "下载目录包含未识别的地址 {url}");
    file_response(agent, url, offset)
}

fn file_response(
    agent: &ureq::Agent,
    url: &str,
    offset: u64,
) -> Result<ureq::http::Response<ureq::Body>> {
    let response = resume::range(agent.get(url), offset)
        .call()
        .with_context(|| format!("请求 {url}"))?;
    ensure!(response.status().is_success(), "HTTP {}", response.status());
    Ok(response)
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
    fn allows_download(&self, url: &Url) -> bool {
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

fn pack_host(url: &Url, redirect: bool) -> bool {
    secure_url(url)
        && url.host_str().is_some_and(|host| {
            PACK_HOSTS.contains(&host) || (redirect && PACK_REDIRECT_HOSTS.contains(&host))
        })
}

fn pack_response(
    agent: &ureq::Agent,
    url: &str,
    control: &Control,
    offset: u64,
) -> Result<ureq::http::Response<ureq::Body>> {
    redirected_response(agent, url, control, pack_host, None, offset)
}

fn redirected_response(
    agent: &ureq::Agent,
    url: &str,
    control: &Control,
    trusted_host: impl Fn(&Url, bool) -> bool,
    key: Option<&HeaderValue>,
    offset: u64,
) -> Result<ureq::http::Response<ureq::Body>> {
    let mut url = Url::parse(url)?;
    for redirects in 0..=3 {
        control.checkpoint()?;
        ensure!(
            trusted_host(&url, redirects != 0),
            "整合包使用了不受支持的下载地址"
        );
        let mut request = resume::range(agent.get(url.as_str()), offset);
        if let Some(key) = key {
            request = request.header("x-api-key", key.clone());
        }
        let response = request
            .call()
            .with_context(|| format!("请求整合包文件（{}）", url.host_str().unwrap_or_default()))?;
        if response.status().is_success() {
            return Ok(response);
        }
        ensure!(
            response.status().is_redirection(),
            "HTTP {}",
            response.status()
        );
        let location = response
            .headers()
            .get("location")
            .context("缺少下载重定向地址")?;
        url = url.join(location.to_str()?)?;
    }
    anyhow::bail!("整合包文件的下载重定向次数过多")
}

pub(super) fn fetch_metadata(agent: &ureq::Agent, url: &str) -> Result<Vec<u8>> {
    limited_bytes(response(agent, url)?, METADATA_LIMIT)
}

pub(super) fn game_metadata<T>(
    agent: &ureq::Agent,
    url: &str,
    control: &Control,
    decode: impl Fn(Vec<u8>) -> Result<T>,
) -> Result<T> {
    mirror::download(
        url,
        None,
        control,
        |response| decode(limited_bytes(response, METADATA_LIMIT)?),
        |_| decode(fetch_metadata(agent, url)?),
    )
}

pub(super) fn fetch_bytes(agent: &ureq::Agent, url: &str, limit: u64) -> Result<Vec<u8>> {
    limited_bytes(response(agent, url)?, limit)
}

pub(super) fn limited_bytes(
    mut response: ureq::http::Response<ureq::Body>,
    limit: u64,
) -> Result<Vec<u8>> {
    ensure!(response.status().is_success(), "HTTP {}", response.status());
    let mut bytes = Vec::new();
    response
        .body_mut()
        .with_config()
        .limit(limit)
        .reader()
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}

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

pub(super) struct FileSpec {
    pub path: PathBuf,
    pub label: String,
    source: DownloadSource,
    pub sha1: String,
    pub size: Option<u64>,
    pub(super) local_mod_files: Option<Arc<LocalModFiles>>,
}

impl FileSpec {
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

    pub fn for_maven(
        agent: &ureq::Agent,
        path: PathBuf,
        url: String,
        control: &Control,
    ) -> Result<Self> {
        let file = path.file_name().context("依赖文件名为空")?;
        let label = file.to_string_lossy().into_owned();
        let checksum = |response| {
            let bytes = limited_bytes(response, 4096)?;
            let sha1 = std::str::from_utf8(&bytes)?
                .split_whitespace()
                .next()
                .unwrap_or_default();
            ensure!(valid_hash(sha1), "{label} 的 SHA-1 无效");
            Ok(sha1.to_owned())
        };
        let checksum_url = format!("{url}.sha1");
        let sha1 = mirror::download(&checksum_url, None, control, checksum, |_| {
            checksum(response(agent, &checksum_url)?)
        })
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

    pub fn fetch(
        &self,
        agent: &ureq::Agent,
        root: &Path,
        control: &Control,
        worker: Option<usize>,
    ) -> Result<()> {
        self.fetch_with(
            agent,
            root,
            control,
            worker.map_or(Transfer::Silent, Transfer::Worker),
        )
    }

    pub(super) fn repair(
        &self,
        agent: &ureq::Agent,
        root: &Path,
        control: &Control,
        report: &dyn Fn(TransferEvent),
    ) -> Result<()> {
        self.fetch_with(agent, root, control, Transfer::Observed(report))
    }

    fn fetch_with(
        &self,
        agent: &ureq::Agent,
        root: &Path,
        control: &Control,
        transfer: Transfer<'_>,
    ) -> Result<()> {
        ensure!(
            valid_hash(&self.sha1),
            "官方目录中 {} 的 SHA-1 无效",
            self.label
        );
        let path = root.join(&self.path);
        control.checkpoint()?;
        if let Transfer::Worker(worker) = transfer {
            control.begin(worker, &self.label);
        }
        let result = self.fetch_or_reuse(agent, &path, control, transfer);
        if let Transfer::Worker(worker) = transfer {
            control.end(worker, result.as_ref().ok().copied());
        }
        result
            .map(|_| ())
            .with_context(|| format!("处理 {}", self.label))
    }

    fn fetch_or_reuse(
        &self,
        agent: &ureq::Agent,
        path: &Path,
        control: &Control,
        transfer: Transfer<'_>,
    ) -> Result<u64> {
        if let Some(size) = self.cached(path, control)? {
            return Ok(size);
        }
        let parent = path.parent().context("下载目录无效")?;
        fs::create_dir_all(parent).with_context(|| format!("创建 {}", parent.display()))?;

        if let Some(sources) = &self.local_mod_files {
            for source in sources.candidates(self.size) {
                control.checkpoint()?;
                transfer.received(0, control);
                if let Ok(Some(size)) = self.copy_local(source, path, control, transfer) {
                    return Ok(size);
                }
            }
            control.checkpoint()?;
        }

        match &self.source {
            DownloadSource::Official(url) => mirror::download_via(
                url,
                self.size,
                control,
                |request| {
                    transfer.received(0, control);
                    self.store_download(request, path, control, transfer)
                },
                |attempts| {
                    self.fetch_retries(
                        agent,
                        path,
                        control,
                        transfer,
                        std::slice::from_ref(url),
                        attempts,
                    )
                },
            ),
            DownloadSource::VerifiedUrl(url) | DownloadSource::CurseForge { url, .. } => {
                self.fetch_retries(agent, path, control, transfer, std::slice::from_ref(url), 3)
            }
            DownloadSource::Pack { urls, .. } => {
                self.fetch_retries(agent, path, control, transfer, urls, 3)
            }
        }
    }

    fn fetch_retries(
        &self,
        agent: &ureq::Agent,
        path: &Path,
        control: &Control,
        transfer: Transfer<'_>,
        urls: &[String],
        attempts: u64,
    ) -> Result<u64> {
        let mut last_error = None;
        for url in urls {
            for attempt in 0..attempts {
                control.checkpoint()?;
                transfer.received(0, control);
                match self.fetch_once(agent, url, path, control, transfer) {
                    Ok(bytes) => return Ok(bytes),
                    Err(error) if attempt + 1 < attempts && retryable(&error) => {
                        thread::sleep(Duration::from_millis(250 * (attempt + 1)));
                    }
                    Err(error) => {
                        last_error = Some(error);
                        break;
                    }
                }
            }
        }
        Err(last_error.context("没有可用的文件下载地址")?)
    }

    pub(super) fn cached(&self, path: &Path, control: &Control) -> Result<Option<u64>> {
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
        let copied = copy_and_hash(
            &mut file,
            &mut io::sink(),
            self.size.unwrap_or(ARTIFACT_LIMIT),
            control,
            Transfer::Silent,
            self.sha512().is_some(),
        )?;
        Ok(self.matches(&copied).then_some(copied.size))
    }

    fn fetch_once(
        &self,
        agent: &ureq::Agent,
        url: &str,
        path: &Path,
        control: &Control,
        transfer: Transfer<'_>,
    ) -> Result<u64> {
        let request = |offset| match &self.source {
            DownloadSource::Official(_) => artifact_response(agent, url, offset),
            DownloadSource::VerifiedUrl(_) => file_response(agent, url, offset),
            DownloadSource::Pack { .. } => pack_response(agent, url, control, offset),
            DownloadSource::CurseForge { access, .. } => redirected_response(
                agent,
                url,
                control,
                |url, _| access.allows_download(url),
                access.key(),
                offset,
            ),
        };
        self.store_download(&request, path, control, transfer)
    }

    fn store_download(
        &self,
        request: &dyn Fn(u64) -> Result<ureq::http::Response<ureq::Body>>,
        path: &Path,
        control: &Control,
        transfer: Transfer<'_>,
    ) -> Result<u64> {
        let Some(cache) = &control.download_cache else {
            return self.store_response(request(0)?, path, control, transfer);
        };
        let key = format!(
            "{}-{}-{}",
            self.sha1.to_ascii_lowercase(),
            self.sha512().unwrap_or_default().to_ascii_lowercase(),
            self.size.map(|size| size.to_string()).unwrap_or_default(),
        );
        let partial = cache.join(key).with_extension("part");
        let mut downloaded = resume::fetch(
            &partial,
            self.size,
            ARTIFACT_LIMIT,
            request,
            |file, _| {
                if let Transfer::Observed(report) = transfer {
                    report(TransferEvent::Verifying);
                }
                let copied = copy_and_hash(
                    file,
                    &mut io::sink(),
                    self.size.unwrap_or(ARTIFACT_LIMIT),
                    control,
                    Transfer::Silent,
                    self.sha512().is_some(),
                )?;
                Ok(self.matches(&copied))
            },
            |bytes, _| transfer.received(bytes, control),
            control,
        )?;
        let directory = path.parent().context("下载目录无效")?;
        let mut staged = NamedTempFile::new_in(directory)?;
        let size = downloaded.size;
        ensure!(
            io::copy(&mut downloaded.file, &mut staged)? == size,
            "下载缓存长度已变化"
        );
        control.check_cancelled()?;
        staged
            .persist(path)
            .with_context(|| format!("写入 {}", path.display()))?;
        drop(downloaded.file);
        if control
            .runtime_cache
            .as_ref()
            .is_some_and(|root| path.starts_with(root))
        {
            let _ = fs::remove_file(partial);
        }
        Ok(size)
    }

    fn store_response(
        &self,
        mut response: ureq::http::Response<ureq::Body>,
        path: &Path,
        control: &Control,
        transfer: Transfer<'_>,
    ) -> Result<u64> {
        self.store_reader(
            &mut response.body_mut().as_reader(),
            path,
            control,
            transfer,
        )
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
        let copied = copy_and_hash(
            &mut source,
            &mut io::sink(),
            metadata.len(),
            control,
            Transfer::Silent,
            self.sha512().is_some(),
        )?;
        if !self.matches(&copied) {
            return Ok(None);
        }
        source.rewind()?;
        // Verify the bytes again while copying in case a source file changed during the scan.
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
) -> Result<CopiedFile> {
    let mut hash = Sha1::new();
    let mut sha512 = check_sha512.then(Sha512::new);
    let mut size = 0;
    let mut buffer = [0u8; BUFFER_SIZE];
    loop {
        control.check_cancelled()?;
        let length = reader.read(&mut buffer).context("读取文件数据")?;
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
        sha1: format!("{:x}", hash.finalize()),
        sha512: sha512.map(|hash| format!("{:x}", hash.finalize())),
    })
}

fn retryable(error: &anyhow::Error) -> bool {
    match error.downcast_ref::<ureq::Error>() {
        Some(ureq::Error::StatusCode(code)) => *code == 429 || *code >= 500,
        Some(_) => true,
        None => error.downcast_ref::<io::Error>().is_some_and(|io| {
            matches!(
                io.kind(),
                io::ErrorKind::TimedOut
                    | io::ErrorKind::ConnectionReset
                    | io::ErrorKind::ConnectionAborted
                    | io::ErrorKind::UnexpectedEof
            )
        }),
    }
}

#[cfg(test)]
#[path = "../../../test/core/minecraft/files.rs"]
mod tests;
