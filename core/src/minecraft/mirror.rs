use std::{
    collections::HashMap,
    sync::{
        LazyLock, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use anyhow::{Context as _, Result, ensure};
use ureq::{Body, http::Response};
use url::{Host, Url};

use super::{Control, files, settings::GameDownloadSource};

const BMCLAPI: &str = "https://bmclapi2.bangbang93.com";
const LARGE_FILE_BYTES: u64 = 1024 * 1024;
const RESAMPLE_EVERY: usize = 16;
const FAILURE_COOLDOWN: Duration = Duration::from_secs(15);
const SAMPLE_LIFETIME: Duration = Duration::from_secs(5 * 60);

static TIMINGS: LazyLock<Mutex<HashMap<(Route, bool), RouteTimings>>> =
    LazyLock::new(Mutex::default);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Source {
    Official,
    Bmclapi,
}

impl Source {
    fn other(self) -> Self {
        match self {
            Self::Official => Self::Bmclapi,
            Self::Bmclapi => Self::Official,
        }
    }

    fn failure(self) -> &'static str {
        match self {
            Self::Official => "官方源失败",
            Self::Bmclapi => "BMCLAPI 镜像失败",
        }
    }
}

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
enum Route {
    Metadata,
    Client,
    Assets,
    MojangMaven,
    ForgeMaven,
    FabricMaven,
    FabricMetadata,
    NeoForgeMaven,
}

#[derive(Default)]
struct SourceTiming {
    average: Option<(f64, Instant)>,
    retry_at: Option<Instant>,
}

impl SourceTiming {
    fn recent_average(&self, now: Instant) -> Option<f64> {
        self.average
            .filter(|(_, recorded)| now.duration_since(*recorded) < SAMPLE_LIFETIME)
            .map(|(average, _)| average)
    }
}

#[derive(Default)]
struct RouteTimings {
    sources: [SourceTiming; 2],
    requests: usize,
}

impl RouteTimings {
    fn preferred(&mut self, now: Instant) -> Source {
        self.requests += 1;
        let [official, mirror] = &self.sources;
        let cooling_down = |source: &SourceTiming| source.retry_at.is_some_and(|until| until > now);
        let official_waiting = cooling_down(official);
        let mirror_waiting = cooling_down(mirror);
        if official_waiting != mirror_waiting {
            return if official_waiting {
                Source::Bmclapi
            } else {
                Source::Official
            };
        }
        match (official.recent_average(now), mirror.recent_average(now)) {
            (None, None) if self.requests % 2 == 0 => Source::Bmclapi,
            (None, _) => Source::Official,
            (_, None) => Source::Bmclapi,
            (Some(official), Some(mirror)) => {
                let faster = if official <= mirror {
                    Source::Official
                } else {
                    Source::Bmclapi
                };
                if self.requests % RESAMPLE_EVERY == 0 {
                    faster.other()
                } else {
                    faster
                }
            }
        }
    }

    fn record(&mut self, source: Source, now: Instant, seconds_per_unit: Option<f64>) {
        let timing = &mut self.sources[source as usize];
        if let Some(sample) = seconds_per_unit {
            timing.retry_at = None;
            let average = timing
                .recent_average(now)
                .map_or(sample, |previous| 0.75 * previous + 0.25 * sample);
            timing.average = Some((average, now));
        } else {
            timing.retry_at = Some(now + FAILURE_COOLDOWN);
        }
    }
}

pub(super) struct Mirror {
    agent: ureq::Agent,
    unavailable: AtomicBool,
    auto: bool,
}

impl Mirror {
    pub(super) fn new(source: GameDownloadSource) -> Self {
        Self {
            agent: files::mirror_agent(),
            unavailable: AtomicBool::new(false),
            auto: source == GameDownloadSource::Auto,
        }
    }

    fn response(&self, url: &Url, control: &Control, offset: u64) -> Result<Response<Body>> {
        let mut url = url.clone();
        for redirects in 0..=3 {
            control.checkpoint()?;
            let response = super::resume::range(self.agent.get(url.as_str()), offset)
                .call()
                .inspect_err(|error| {
                    if redirects == 0 && mirror_unavailable(error) {
                        self.unavailable.store(true, Ordering::Relaxed);
                    }
                })?;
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
                .context("缺少镜像重定向地址")?;
            url = url.join(location.to_str()?)?;
            ensure!(secure_node(&url), "镜像返回了无效的 HTTPS 节点地址");
        }
        anyhow::bail!("镜像重定向次数过多")
    }
}

pub(super) fn download<T>(
    raw_url: &str,
    size: Option<u64>,
    control: &Control,
    consume: impl Fn(Response<Body>) -> Result<T>,
    official: impl Fn(u64) -> Result<T>,
) -> Result<T> {
    download_via(
        raw_url,
        size,
        control,
        |request| consume(request(0)?),
        official,
    )
}

pub(super) fn download_via<T>(
    raw_url: &str,
    size: Option<u64>,
    control: &Control,
    consume: impl Fn(&dyn Fn(u64) -> Result<Response<Body>>) -> Result<T>,
    official: impl Fn(u64) -> Result<T>,
) -> Result<T> {
    let Some(mirror) = control
        .mirror
        .as_ref()
        .filter(|mirror| !mirror.unavailable.load(Ordering::Relaxed))
    else {
        return official(3);
    };
    let Some((url, route)) = mirror_url(raw_url) else {
        return official(3);
    };
    let large = size.filter(|&bytes| bytes >= LARGE_FILE_BYTES);
    let key = (route, large.is_some());
    let preferred = if mirror.auto {
        TIMINGS
            .lock()
            .unwrap()
            .entry(key)
            .or_default()
            .preferred(Instant::now())
    } else {
        Source::Bmclapi
    };
    let fetch = |source, attempts| {
        control.checkpoint()?;
        let start = Instant::now();
        let result = match source {
            Source::Official => official(attempts),
            Source::Bmclapi => consume(&|offset| mirror.response(&url, control, offset)),
        };
        if mirror.auto && control.check_cancelled().is_ok() {
            let now = Instant::now();
            let sample = result
                .is_ok()
                .then(|| now.duration_since(start).as_secs_f64() / large.unwrap_or(1) as f64);
            TIMINGS
                .lock()
                .unwrap()
                .entry(key)
                .or_default()
                .record(source, now, sample);
        }
        result
    };
    fallback(fetch(preferred, 1), preferred, || {
        fetch(preferred.other(), 3)
    })
}

fn fallback<T>(first: Result<T>, source: Source, second: impl FnOnce() -> Result<T>) -> Result<T> {
    match first {
        Ok(value) => Ok(value),
        Err(error) => second().with_context(|| format!("{} - {error:#}", source.failure())),
    }
}

fn mirror_unavailable(error: &ureq::Error) -> bool {
    match error {
        ureq::Error::StatusCode(status) => matches!(status, 403 | 429 | 500..=599),
        _ => true,
    }
}

fn secure_node(url: &Url) -> bool {
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.fragment().is_none()
        && matches!(url.host(), Some(Host::Domain(host)) if !host.ends_with('.') && host.contains('.') && !host.ends_with(".localhost") && !host.ends_with(".local"))
}

fn mirror_url(raw: &str) -> Option<(Url, Route)> {
    let url = Url::parse(raw).ok().filter(files::secure_url)?;
    let path = url.path();
    let (prefix, suffix, route) = match url.host_str()? {
        "piston-meta.mojang.com" | "launchermeta.mojang.com" => ("", path, Route::Metadata),
        "piston-data.mojang.com" | "launcher.mojang.com" => ("", path, Route::Client),
        "resources.download.minecraft.net" => ("/assets", path, Route::Assets),
        "libraries.minecraft.net" => ("/maven", path, Route::MojangMaven),
        "maven.minecraftforge.net" => ("/maven", path, Route::ForgeMaven),
        "maven.fabricmc.net" => ("/maven", path, Route::FabricMaven),
        "maven.neoforged.net" => {
            let relative = path.strip_prefix("/releases/")?;
            if !relative.starts_with("net/neoforged/forge/")
                && !relative.starts_with("net/neoforged/neoforge/")
            {
                return None;
            }
            ("/maven/", relative, Route::NeoForgeMaven)
        }
        "meta.fabricmc.net" => ("/fabric-meta", path, Route::FabricMetadata),
        _ => return None,
    };
    let mut mapped = Url::parse(&format!("{BMCLAPI}{prefix}{suffix}")).ok()?;
    mapped.set_query(url.query());
    Some((mapped, route))
}

#[cfg(test)]
#[path = "../../../test/core/minecraft/mirror.rs"]
mod tests;
