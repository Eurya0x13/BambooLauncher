use std::{
    cell::Cell,
    collections::HashMap,
    net::SocketAddr,
    sync::{
        Arc, LazyLock, Mutex, Weak,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use anyhow::{Context as _, Result, ensure};
use reqwest::{
    Client, StatusCode,
    dns::{Addrs, Name, Resolve, Resolving},
    header,
};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use url::Url;

use super::{
    Control,
    network::{Job, NETWORK, Slot},
};

pub(super) const HOST_LIMIT: usize = 112;
const DNS_TTL: Duration = Duration::from_secs(5 * 60);

struct CachedDns {
    entries: Mutex<HashMap<String, (Vec<SocketAddr>, Instant)>>,
    next: AtomicUsize,
}

impl Default for CachedDns {
    fn default() -> Self {
        Self {
            entries: Mutex::new(HashMap::new()),
            next: AtomicUsize::new(0),
        }
    }
}

impl Resolve for CachedDns {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_ascii_lowercase();
        let now = Instant::now();

        if let Some(mut addrs) = {
            let entries = self.entries.lock().unwrap();
            entries
                .get(&host)
                .filter(|(_, at)| now.duration_since(*at) < DNS_TTL)
                .map(|(addrs, _)| addrs.clone())
        } && !addrs.is_empty()
        {
            let shift = self.next.fetch_add(1, Ordering::Relaxed) % addrs.len();
            addrs.rotate_left(shift);
            let iter: Addrs = Box::new(addrs.into_iter());
            return Box::pin(std::future::ready(Ok(iter)));
        }

        let entries = DNS_CACHE.clone();
        Box::pin(async move {
            let resolved: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), 0))
                .await
                .map_err(|e| Box::new(e) as Box<dyn std::error::Error + Send + Sync>)?
                .collect();

            if !resolved.is_empty() {
                let mut map = entries.entries.lock().unwrap();
                if map.len() > 512 {
                    let now = Instant::now();
                    map.retain(|_, (_, at)| now.duration_since(*at) < DNS_TTL);
                }

                map.insert(host, (resolved.clone(), Instant::now()));
            }

            let iter: Addrs = Box::new(resolved.into_iter());
            Ok(iter)
        })
    }
}

static DNS_CACHE: LazyLock<Arc<CachedDns>> = LazyLock::new(|| Arc::new(CachedDns::default()));

// Installations share the process budget. Each has its own per-origin HOST_LIMIT
// so a single installation cannot consume the whole budget on one origin.
#[derive(Default)]
pub struct JobHosts {
    job: Job,
    pools: Mutex<HashMap<url::Origin, Weak<Semaphore>>>,
}

fn client_builder(local: bool, http1_only: bool) -> Result<reqwest::ClientBuilder> {
    // Keep the bundled WebPKI roots on every platform, including Android,
    // where the platform verifier otherwise needs additional Java setup.
    let roots = rustls::RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    #[cfg(test)]
    let roots = proxy_tests::test_roots(roots)?;
    let mut tls = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()?
    .with_root_certificates(roots)
    .with_no_client_auth();

    // Cache TLS 1.3 session tickets across all mirror edge nodes for 1-RTT reconnects.
    tls.resumption = rustls::client::Resumption::in_memory_sessions(1024);
    tls.alpn_protocols = if http1_only {
        vec![b"http/1.1".to_vec()]
    } else {
        vec![b"h2".to_vec(), b"http/1.1".to_vec()]
    };

    let mut builder = Client::builder()
        .tls_backend_preconfigured(tls)
        .dns_resolver(DNS_CACHE.clone())
        .user_agent(concat!("BambooLauncher/", env!("CARGO_PKG_VERSION")))
        .tcp_nodelay(true)
        .tcp_keepalive(Duration::from_secs(30))
        .pool_idle_timeout(Duration::from_secs(90))
        // Retry decisions belong to the caller which knows the operation.
        .retry(reqwest::retry::never());

    if http1_only {
        // Bulk downloads use independent HTTP/1.1 keep-alive connections so packet
        // loss on high-RTT CDN links cannot head-of-line block all parallel files.
        builder = builder.http1_only();
    } else {
        builder = builder
            .http2_initial_stream_window_size(4 * 1024 * 1024)
            .http2_initial_connection_window_size(16 * 1024 * 1024)
            .http2_max_frame_size(64 * 1024);
    }

    if local {
        builder = builder.no_proxy();
    }

    Ok(builder)
}

fn client(local: bool, fast_connect: bool) -> Result<Client> {
    Ok(client_builder(local, true)?
        .redirect(reqwest::redirect::Policy::none())
        .pool_max_idle_per_host(HOST_LIMIT)
        .connect_timeout(Duration::from_secs(if fast_connect { 4 } else { 6 }))
        .read_timeout(Duration::from_secs(12))
        .build()?)
}

pub fn http_client(
    https_only: bool,
    local: bool,
    max_redirects: usize,
    timeout: Duration,
) -> Result<Client> {
    let redirect = if max_redirects == 0 {
        reqwest::redirect::Policy::none()
    } else {
        reqwest::redirect::Policy::limited(max_redirects)
    };

    Ok(client_builder(local, false)?
        .https_only(https_only)
        .redirect(redirect)
        .pool_max_idle_per_host(4)
        .timeout(timeout)
        .build()?)
}

pub async fn read_limited(mut response: reqwest::Response, limit: usize) -> Result<Vec<u8>> {
    if let Some(len) = response.content_length() {
        ensure!(len <= limit as u64, "响应体过大");
    }

    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        ensure!(
            bytes.len().saturating_add(chunk.len()) <= limit,
            "响应体过大"
        );
        bytes.extend_from_slice(&chunk);
    }

    Ok(bytes)
}

static CLIENT: LazyLock<Result<Client>> = LazyLock::new(|| client(false, false));
static FAST: LazyLock<Result<Client>> = LazyLock::new(|| client(false, true));
static LOCAL: LazyLock<Result<Client>> = LazyLock::new(|| client(true, false));

#[cfg(test)]
#[path = "../../../../test/core/download/transfer_tls.rs"]
mod tls_tests;

/// Checked on the original URL and again before every redirect hop.
pub trait SourcePolicy: Sync {
    fn allows(&self, url: &Url, redirected: bool) -> bool;

    fn probe_ranges(&self, _url: &str) -> bool {
        true
    }

    fn local(&self) -> bool {
        false
    }

    fn header(&self) -> Option<(header::HeaderName, &header::HeaderValue)> {
        None
    }
}

#[derive(Clone, Copy)]
pub enum Policy<'a> {
    #[cfg(any(test, feature = "test-support"))]
    Loopback,
    Verified,
    Source(&'a dyn SourcePolicy),
}

impl Policy<'_> {
    pub(super) fn allows(self, url: &Url, redirected: bool) -> bool {
        match self {
            #[cfg(any(test, feature = "test-support"))]
            Self::Loopback => url.scheme() == "http" && url.host_str() == Some("127.0.0.1"),
            Self::Verified => {
                !redirected
                    && (url.scheme() == "https"
                        || (cfg!(test)
                            && url.scheme() == "http"
                            && url.host_str() == Some("127.0.0.1")))
            }
            Self::Source(policy) => policy.allows(url, redirected),
        }
    }
}

#[derive(Default)]
pub struct Sample {
    pub bytes: Cell<u64>,
    pub elapsed: Cell<Duration>,
    pub file: Option<u64>,
}

pub(super) struct Body {
    pub response: reqwest::Response,
    _host: OwnedSemaphorePermit,
    _network: Slot<'static>,
    trace: Option<super::trace::Http>,
}

pub struct Endpoint<'a> {
    pub url: &'a str,
    pub policy: Policy<'a>,
    pub sample: Sample,
}

#[derive(Clone, Copy)]
enum Request<'a> {
    Get {
        fast: bool,
        activity: Option<&'a MetadataActivity>,
    },
    // JSON queries never follow redirects or enter the file retry loop.
    Query(Option<&'a [u8]>),
}

impl Endpoint<'_> {
    pub fn probe_ranges(&self) -> bool {
        !matches!(self.policy, Policy::Source(policy) if !policy.probe_ranges(self.url))
    }

    pub(super) async fn get(
        &self,
        range: Option<(u64, Option<u64>)>,
        validator: Option<&header::HeaderValue>,
        control: &Control,
    ) -> Result<Body> {
        self.get_from(self.url, range, validator, control).await
    }

    pub(super) async fn get_from(
        &self,
        url: &str,
        range: Option<(u64, Option<u64>)>,
        validator: Option<&header::HeaderValue>,
        control: &Control,
    ) -> Result<Body> {
        self.open(
            url,
            range,
            validator,
            control,
            Request::Get {
                fast: false,
                activity: None,
            },
        )
        .await
    }

    async fn open(
        &self,
        url: &str,
        range: Option<(u64, Option<u64>)>,
        validator: Option<&header::HeaderValue>,
        control: &Control,
        kind: Request<'_>,
    ) -> Result<Body> {
        let fast = matches!(kind, Request::Get { fast: true, .. });
        let mut url = Url::parse(url)?;

        for hop in 0..=6 {
            ensure!(
                self.policy.allows(&url, hop > 0),
                "不支持的下载地址或重定向"
            );
            super::backoff::check(&url)?;

            if hop > 0
                && let Request::Get {
                    activity: Some(activity),
                    ..
                } = kind
            {
                activity.suspend();
            }

            let host = url.host_str().context("下载地址缺少主机")?;
            let mut trace = super::trace::Http::new(self.sample.file, host, range);
            let origin = url.origin();

            let pool = {
                let mut hosts = control.http_hosts.pools.lock().unwrap();
                if let Some(pool) = hosts.get(&origin).and_then(Weak::upgrade) {
                    pool
                } else {
                    hosts.retain(|_, entry| entry.strong_count() != 0);
                    let pool = Arc::new(Semaphore::new(HOST_LIMIT));
                    hosts.insert(origin.clone(), Arc::downgrade(&pool));
                    pool
                }
            };

            let host_slot = control.until_interrupted(pool.acquire_owned()).await??;
            let net_slot = control
                .until_interrupted(NETWORK.acquire(control.http_hosts.job, origin))
                .await?;

            if let Some(trace) = &mut trace {
                trace.admit();
            }

            // A sibling request may have received a cooldown while we queued.
            super::backoff::check(&url)?;
            let local = matches!(self.policy, Policy::Source(policy) if policy.local())
                || (cfg!(any(test, feature = "test-support")) && url.scheme() == "http");

            let client = if local {
                &*LOCAL
            } else if fast {
                &*FAST
            } else {
                &*CLIENT
            };

            let client = client.as_ref().map_err(|e| anyhow::anyhow!("{e:#}"))?;
            let mut request = match kind {
                Request::Get { .. } => client.get(url.clone()),
                Request::Query(payload) => {
                    let mut query = match payload {
                        None => client.get(url.clone()),
                        Some(body) => client
                            .post(url.clone())
                            .header(header::CONTENT_TYPE, "application/json")
                            .body(body.to_vec()),
                    };

                    if let Policy::Source(access) = self.policy
                        && let Some((name, value)) = access.header()
                    {
                        query = query.header(name, value.clone());
                    }

                    query.header(header::ACCEPT, "application/json")
                }
            }
            .header(header::ACCEPT_ENCODING, "identity");

            if let Some((start, end)) = range {
                let value = match end {
                    Some(end) => format!("bytes={start}-{end}"),
                    None => format!("bytes={start}-"),
                };
                request = request.header(header::RANGE, value);

                if let Some(tag) = validator {
                    request = request.header(header::IF_RANGE, tag.clone());
                }
            }

            if let Request::Get {
                activity: Some(activity),
                ..
            } = kind
            {
                activity.progress();
            }

            let start = Instant::now();
            let response = if fast {
                control
                    .until_interrupted(tokio::time::timeout(Duration::from_secs(8), request.send()))
                    .await??
            } else {
                control.until_interrupted(request.send()).await?
            };

            self.sample
                .elapsed
                .set(self.sample.elapsed.get() + start.elapsed());
            let response = response?;
            if let Some(trace) = &mut trace {
                trace.headers(&response);
            }

            let cooldown = super::backoff::observe(&url, response.status(), response.headers());
            let api = matches!(kind, Request::Query(_));

            // Record API throttling too, but return the original status and
            // headers so only the provider can decide whether to retry.
            if !api {
                cooldown?;
            }

            if response.status().is_redirection() {
                ensure!(!api, "API HTTP {}", response.status());
                url = url.join(
                    response
                        .headers()
                        .get(header::LOCATION)
                        .context("缺少下载重定向地址")?
                        .to_str()?,
                )?;
                continue;
            }

            let response = if api || response.status() == StatusCode::RANGE_NOT_SATISFIABLE {
                response
            } else {
                response.error_for_status()?
            };

            return Ok(Body {
                response,
                _network: net_slot,
                _host: host_slot,
                trace,
            });
        }

        anyhow::bail!("下载重定向次数过多")
    }
}

impl Body {
    pub async fn chunk(
        &mut self,
        sample: &Sample,
        control: &Control,
    ) -> Result<Option<bytes::Bytes>> {
        self.read_chunk(sample, control, None).await
    }

    async fn read_chunk(
        &mut self,
        sample: &Sample,
        control: &Control,
        activity: Option<&MetadataActivity>,
    ) -> Result<Option<bytes::Bytes>> {
        let bytes = loop {
            let start = Instant::now();
            match control.until_interrupted(self.response.chunk()).await {
                Ok(result) => {
                    sample.elapsed.set(sample.elapsed.get() + start.elapsed());
                    break result?;
                }
                // Stop reading immediately, but allow a quick pause/resume without opening
                // a second connection. A longer pause yields the request and its permits.
                Err(e) if e.is::<super::Paused>() => {
                    if let Some(activity) = activity {
                        activity.suspend();
                    }

                    if tokio::time::timeout(Duration::from_millis(250), control.ready())
                        .await
                        .is_err()
                    {
                        return Err(e);
                    }

                    control.check_cancelled()?;

                    if let Some(activity) = activity {
                        activity.progress();
                    }
                }
                Err(e) => return Err(e),
            }
        };

        if let Some(bytes) = &bytes {
            sample.bytes.set(sample.bytes.get() + bytes.len() as u64);
        }

        if let Some(trace) = &mut self.trace {
            trace.received(bytes.as_ref().map(bytes::Bytes::len));
        }

        Ok(bytes)
    }
}

pub fn retryable(error: &anyhow::Error) -> bool {
    if let Some(e) = error.downcast_ref::<reqwest::Error>() {
        return e.status().map_or_else(
            || e.is_connect() || e.is_timeout() || e.is_body() || e.is_decode() || e.is_request(),
            |status| status.as_u16() == 429 || status.is_server_error(),
        );
    }

    error.downcast_ref::<std::io::Error>().is_some_and(|e| {
        matches!(
            e.kind(),
            std::io::ErrorKind::UnexpectedEof | std::io::ErrorKind::TimedOut
        )
    })
}

async fn limited(
    mut body: Body,
    sample: &Sample,
    limit: u64,
    control: &Control,
    activity: Option<&MetadataActivity>,
) -> Result<Vec<u8>> {
    ensure!(
        body.response
            .content_length()
            .is_none_or(|size| size <= limit),
        "元数据超过大小限制"
    );
    let mut bytes = Vec::new();
    while let Some(chunk) = body.read_chunk(sample, control, activity).await? {
        ensure!(
            chunk.len() as u64 <= limit - bytes.len() as u64,
            "元数据超过大小限制"
        );

        if let Some(activity) = activity
            && !chunk.is_empty()
        {
            activity.progress();
        }

        bytes.extend_from_slice(&chunk);
    }

    Ok(bytes)
}

pub struct Reply {
    pub status: StatusCode,
    pub headers: header::HeaderMap,
    bytes: Vec<u8>,
}

impl Reply {
    pub fn success(self) -> Result<Vec<u8>> {
        ensure!(self.status.is_success(), "HTTP {}", self.status);
        Ok(self.bytes)
    }
}

/// One non-redirecting API query. Never replay a submitted body on resume.
pub async fn query(
    url: &str,
    policy: Policy<'_>,
    payload: Option<&[u8]>,
    limit: u64,
    control: &Control,
) -> Result<Reply> {
    control.ready().await?;
    let endpoint = Endpoint {
        url,
        policy,
        sample: Sample::default(),
    };
    let body = endpoint
        .open(url, None, None, control, Request::Query(payload))
        .await?;
    let status = body.response.status();
    let headers = body.response.headers().clone();

    let bytes = if status.is_success() {
        limited(body, &endpoint.sample, limit, control, None).await?
    } else {
        Vec::new()
    };

    Ok(Reply {
        status,
        headers,
        bytes,
    })
}

/// Short metadata requests share URL validation, admission, cancellation and
/// Retry-After with file streams. Never trust Content-Length as the only bound.
pub async fn metadata(
    url: &str,
    policy: Policy<'_>,
    limit: u64,
    fast: bool,
    control: &Control,
) -> Result<Vec<u8>> {
    tracked_metadata(url, policy, limit, fast, control, None).await
}

/// Only time network inactivity. A request queued for a permit or paused by
/// the user must not trigger a second transfer.
#[derive(Default)]
pub struct MetadataActivity(tokio::sync::watch::Sender<Option<tokio::time::Instant>>);

impl MetadataActivity {
    fn suspend(&self) {
        self.0.send_replace(None);
    }

    fn progress(&self) {
        self.0.send_replace(Some(tokio::time::Instant::now()));
    }

    pub async fn stalled(&self, delay: Duration) {
        let mut updates = self.0.subscribe();
        loop {
            let last = *updates.borrow_and_update();
            if let Some(last) = last {
                tokio::select! {
                    biased;
                    _ = updates.changed() => (),
                    _ = tokio::time::sleep_until(last + delay) => return,
                }
            } else {
                let _ = updates.changed().await;
            }
        }
    }
}

pub async fn tracked_metadata(
    url: &str,
    policy: Policy<'_>,
    limit: u64,
    fast: bool,
    control: &Control,
    activity: Option<&MetadataActivity>,
) -> Result<Vec<u8>> {
    let endpoint = Endpoint {
        url,
        policy,
        sample: Sample::default(),
    };

    loop {
        control.ready().await?;
        let result: Result<_> = async {
            let body = endpoint
                .open(url, None, None, control, Request::Get { fast, activity })
                .await?;
            ensure!(
                body.response.status().is_success(),
                "HTTP {}",
                body.response.status()
            );
            limited(body, &endpoint.sample, limit, control, activity).await
        }
        .await;

        match result {
            Err(e) if e.is::<super::Paused>() => {
                if let Some(activity) = activity {
                    activity.suspend();
                }
            }
            other => return other,
        }
    }
}

#[cfg(test)]
#[path = "../../../../test/core/download/network_benchmark.rs"]
mod network_benchmark;

#[cfg(test)]
#[path = "../../../../test/core/download/proxy.rs"]
mod proxy_tests;
