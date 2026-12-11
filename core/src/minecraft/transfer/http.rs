use std::{
    cell::Cell,
    collections::HashMap,
    sync::{Arc, LazyLock, Mutex, Weak},
    time::{Duration, Instant},
};

use anyhow::{Context as _, Result, ensure};
use reqwest::{Client, StatusCode, header};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, SemaphorePermit};
use url::Url;

use crate::minecraft::{
    Control,
    files::{self, CurseForgeAccess},
    mirror,
};

const NETWORK_LIMIT: usize = 32;
const HOST_LIMIT: usize = 8;
static NETWORK: Semaphore = Semaphore::const_new(NETWORK_LIMIT);
// Independent installations share the process budget but may each use eight
// requests to an origin. A single installation cannot consume the whole budget.
#[derive(Default)]
pub(in crate::minecraft) struct JobHosts(Mutex<HashMap<String, Weak<Semaphore>>>);

fn client(local: bool) -> Result<Client> {
    // Keep the bundled WebPKI roots on every platform, including Android,
    // where the platform verifier otherwise needs additional Java setup.
    let roots = rustls::RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let mut tls = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()?
    .with_root_certificates(roots)
    .with_no_client_auth();
    tls.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    let mut builder = Client::builder()
        .tls_backend_preconfigured(tls)
        .user_agent(concat!("BambooLauncher/", env!("CARGO_PKG_VERSION")))
        .redirect(reqwest::redirect::Policy::none())
        .pool_max_idle_per_host(HOST_LIMIT)
        .connect_timeout(Duration::from_secs(12))
        .read_timeout(Duration::from_secs(20))
        .timeout(Duration::from_secs(120));
    if local {
        builder = builder.no_proxy();
    }
    Ok(builder.build()?)
}

static CLIENT: LazyLock<Result<Client>> = LazyLock::new(|| client(false));
static LOCAL: LazyLock<Result<Client>> = LazyLock::new(|| client(true));

#[cfg(test)]
#[path = "../../../../test/core/minecraft/transfer_tls.rs"]
mod tls_tests;

#[derive(Clone, Copy)]
pub(in crate::minecraft) enum Policy<'a> {
    Official,
    #[cfg(test)]
    Loopback,
    Verified,
    Pack,
    CurseForge(&'a CurseForgeAccess),
    Mirror,
    #[cfg(not(target_os = "android"))]
    Java,
}

impl Policy<'_> {
    fn allows(self, url: &Url, redirected: bool) -> bool {
        match self {
            #[cfg(test)]
            Self::Loopback => url.scheme() == "http" && url.host_str() == Some("127.0.0.1"),
            Self::Official => !redirected && files::official_url(url.as_str()),
            Self::Verified => {
                !redirected
                    && (url.scheme() == "https"
                        || (cfg!(test)
                            && url.scheme() == "http"
                            && url.host_str() == Some("127.0.0.1")))
            }
            Self::Pack => files::pack_host(url, redirected),
            Self::CurseForge(access) => access.allows_download(url),
            Self::Mirror => mirror::secure_node(url),
            #[cfg(not(target_os = "android"))]
            Self::Java => {
                files::secure_url(url)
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
}

#[derive(Default)]
pub(in crate::minecraft) struct Sample {
    pub bytes: Cell<u64>,
    pub elapsed: Cell<Duration>,
    pub file: Option<u64>,
}

pub(super) struct Body {
    pub response: reqwest::Response,
    _host: OwnedSemaphorePermit,
    _network: SemaphorePermit<'static>,
    trace: Option<super::trace::Http>,
}

pub(in crate::minecraft) struct Endpoint<'a> {
    pub url: &'a str,
    pub policy: Policy<'a>,
    pub sample: Sample,
}

impl Endpoint<'_> {
    pub(super) fn probe_ranges(&self) -> bool {
        // The direct Mojang binary CDN commonly has an expensive first response.
        // A cold file can use a single GET and an interrupted file an open-ended Range.
        !(matches!(self.policy, Policy::Official)
            && self.url.starts_with("https://piston-data.mojang.com/"))
    }

    pub(super) async fn get(
        &self,
        range: Option<(u64, Option<u64>)>,
        validator: Option<&header::HeaderValue>,
        control: &Control,
    ) -> Result<Body> {
        let mut url = Url::parse(self.url)?;
        for hop in 0..=3 {
            ensure!(
                self.policy.allows(&url, hop > 0),
                "不支持的下载地址或重定向"
            );
            super::backoff::check(&url)?;
            let host = url.host_str().context("下载地址缺少主机")?;
            let mut trace = super::trace::Http::new(self.sample.file, host, range);
            let pool = {
                let mut hosts = control.http_hosts.0.lock().unwrap();
                if let Some(pool) = hosts.get(host).and_then(Weak::upgrade) {
                    pool
                } else {
                    hosts.retain(|_, entry| entry.strong_count() != 0);
                    let pool = Arc::new(Semaphore::new(HOST_LIMIT));
                    hosts.insert(host.to_owned(), Arc::downgrade(&pool));
                    pool
                }
            };
            let host_slot = control.until_interrupted(pool.acquire_owned()).await??;
            let net_slot = control.until_interrupted(NETWORK.acquire()).await??;
            if let Some(trace) = &mut trace {
                trace.admit();
            }
            // A sibling request may have received a cooldown while we queued.
            super::backoff::check(&url)?;
            let local = matches!(
                self.policy,
                Policy::CurseForge(CurseForgeAccess::Preview(_))
            ) || (cfg!(test) && url.scheme() == "http");
            let client = if local { &*LOCAL } else { &*CLIENT };
            let mut request = client
                .as_ref()
                .map_err(|e| anyhow::anyhow!("{e:#}"))?
                .get(url.clone())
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
            if let Policy::CurseForge(access) = self.policy
                && let Some(key) = access.key()
            {
                request = request.header("x-api-key", key.clone());
            }
            let start = Instant::now();
            let response = control.until_interrupted(request.send()).await?;
            self.sample
                .elapsed
                .set(self.sample.elapsed.get() + start.elapsed());
            let mirror_failure = |error: &reqwest::Error| {
                if hop == 0
                    && matches!(self.policy, Policy::Mirror)
                    && let Some(mirror) = &control.mirror
                {
                    mirror.record_request_failure(error);
                }
            };
            let response = response.inspect_err(mirror_failure)?;
            if let Some(trace) = &mut trace {
                trace.headers(&response);
            }
            super::backoff::observe(&url, response.status(), response.headers())?;
            if response.status().is_redirection() {
                url = url.join(
                    response
                        .headers()
                        .get(header::LOCATION)
                        .context("缺少下载重定向地址")?
                        .to_str()?,
                )?;
                continue;
            }
            let response = if response.status() == StatusCode::RANGE_NOT_SATISFIABLE {
                response
            } else {
                response.error_for_status().inspect_err(mirror_failure)?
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
                    if tokio::time::timeout(Duration::from_millis(250), control.ready())
                        .await
                        .is_err()
                    {
                        return Err(e);
                    }
                    control.check_cancelled()?;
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

pub(in crate::minecraft) fn retryable(error: &anyhow::Error) -> bool {
    if let Some(e) = error.downcast_ref::<reqwest::Error>() {
        return e.status().map_or_else(
            || e.is_connect() || e.is_timeout() || e.is_body() || e.is_decode() || e.is_request(),
            |status| status.as_u16() == 429 || status.is_server_error(),
        );
    }
    error
        .downcast_ref::<std::io::Error>()
        .is_some_and(|e| e.kind() == std::io::ErrorKind::UnexpectedEof)
}
