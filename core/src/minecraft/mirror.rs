use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex},
    time::{Duration, Instant},
};

use crate::download as transfer;
use anyhow::{Context as _, Result};
use url::{Host, Url};

use super::{Control, files, settings::GameDownloadSource};

const BMCLAPI: &str = "https://bmclapi2.bangbang93.com";
const METADATA_STALL: Duration = Duration::from_millis(350);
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
    VersionCatalog,
    Metadata,
    ForgeCatalog,
    ForgePromos,
    NeoForgeCatalog,
    MavenChecksum,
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
    // The unfinished primary has no duration sample. Without this hint an
    // unmeasured source would be selected again on every catalog lookup.
    outpaced: Option<Source>,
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

        if let Some(slow) = self.outpaced
            && self.sources[slow.other() as usize]
                .recent_average(now)
                .is_some()
        {
            return if self.requests % RESAMPLE_EVERY == 0 {
                slow
            } else {
                slow.other()
            };
        }

        match (official.recent_average(now), mirror.recent_average(now)) {
            (None, None) if self.requests % 2 == 1 => Source::Bmclapi,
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
            if self.outpaced == Some(source) {
                self.outpaced = None;
            }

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
    auto: bool,
}

impl Mirror {
    pub(super) fn automatic(&self) -> bool {
        self.auto
    }

    pub(super) fn new(source: GameDownloadSource) -> Self {
        Self {
            auto: source == GameDownloadSource::Auto,
        }
    }
}

pub(super) enum Catalog<'a> {
    Forge(&'a str),
    ForgePromos,
    NeoForge(&'a str),
}

impl Catalog<'_> {
    fn target(self) -> (Url, Route) {
        let mut url = Url::parse(BMCLAPI).expect("valid mirror origin");
        let (path, route) = match self {
            Self::Forge(game) => (format!("/forge/minecraft/{game}"), Route::ForgeCatalog),
            Self::ForgePromos => ("/forge/promos".to_owned(), Route::ForgePromos),
            Self::NeoForge(game) => (format!("/neoforge/list/{game}"), Route::NeoForgeCatalog),
        };
        url.set_path(&path);
        (url, route)
    }

    // BMCLAPI's per-game indexes use a different schema than upstream Maven.
    pub(super) fn fetch<T>(
        self,
        control: &Control,
        decode: impl Fn(&[u8]) -> Result<T>,
        official: impl AsyncFn(Option<&transfer::MetadataActivity>) -> Result<T>,
    ) -> Result<T> {
        transfer::run(request(
            control,
            Some(self.target()),
            files::METADATA_LIMIT,
            |bytes| decode(&bytes),
            official,
        ))
    }
}

pub(super) async fn download<T>(
    raw_url: &str,
    control: &Control,
    limit: u64,
    consume: impl Fn(Vec<u8>) -> Result<T>,
    official: impl AsyncFn(Option<&transfer::MetadataActivity>) -> Result<T>,
) -> Result<T> {
    request(control, mirror_url(raw_url), limit, consume, official).await
}

async fn request<T>(
    control: &Control,
    target: Option<(Url, Route)>,
    limit: u64,
    consume: impl Fn(Vec<u8>) -> Result<T>,
    official: impl AsyncFn(Option<&transfer::MetadataActivity>) -> Result<T>,
) -> Result<T> {
    control.ready().await?;

    let (Some(mirror), Some((url, route))) = (&control.mirror, target) else {
        return official(None).await;
    };

    let choice = Choice::preferred(mirror, (route, false));
    let fetch = async |source: Source, activity: Option<&transfer::MetadataActivity>| {
        control.ready().await?;
        let start = Instant::now();
        let outcome = match source {
            Source::Bmclapi => transfer::tracked_metadata(
                url.as_str(),
                transfer::Policy::Source(&files::Repository::Mirror),
                limit,
                true,
                control,
                activity,
            )
            .await
            .and_then(&consume),
            Source::Official => official(activity).await,
        };

        if choice.auto && control.check_cancelled().is_ok() {
            TIMINGS
                .lock()
                .unwrap()
                .entry(choice.key)
                .or_default()
                .record(
                    source,
                    Instant::now(),
                    outcome.as_ref().ok().map(|_| start.elapsed().as_secs_f64()),
                );
        }

        outcome
    };

    choice.resolve(fetch).await
}

#[derive(Clone, Copy)]
pub(super) struct Choice {
    source: Source,
    key: (Route, bool),
    auto: bool,
}
impl Choice {
    fn preferred(mirror: &Mirror, key: (Route, bool)) -> Self {
        let source = if mirror.auto {
            TIMINGS
                .lock()
                .unwrap()
                .entry(key)
                .or_default()
                .preferred(Instant::now())
        } else {
            Source::Bmclapi
        };

        Self {
            source,
            key,
            auto: mirror.auto,
        }
    }

    fn hedge(self) -> bool {
        self.auto
            && matches!(
                self.key.0,
                Route::VersionCatalog
                    | Route::ForgeCatalog
                    | Route::NeoForgeCatalog
                    | Route::FabricMetadata
            )
    }

    // The futures include decoding. Dropping the unfinished branch releases
    // its HTTP permits, including when it is still queued for a connection.
    async fn resolve<T>(
        self,
        fetch: impl AsyncFn(Source, Option<&transfer::MetadataActivity>) -> Result<T>,
    ) -> Result<T> {
        let first = self.source;
        let next = first.other();

        if !self.hedge() {
            return fallback(fetch(first, None).await, first, async || {
                fetch(next, None).await
            })
            .await;
        }

        let activity = transfer::MetadataActivity::default();
        let primary = fetch(first, Some(&activity));
        tokio::pin!(primary);
        tokio::select! {
            biased;
            result = &mut primary => {
                return fallback(result, first, async || fetch(next, None).await).await;
            }
            _ = activity.stalled(METADATA_STALL) => (),
        }

        let backup = fetch(next, None);
        tokio::pin!(backup);
        tokio::select! {
            biased;
            result = &mut primary => fallback(result, first, async || backup.await).await,
            result = &mut backup => match result {
                Ok(value) => {
                    TIMINGS.lock().unwrap().entry(self.key).or_default().outpaced = Some(first);
                    Ok(value)
                }
                // Preserve source order in the error chain (notably HTTP 404).
                Err(error) => fallback(primary.await, first, async || Err(error)).await,
            },
        }
    }

    pub fn record(self, sample: &super::transfer::Sample, ok: bool) {
        if !self.auto || sample.elapsed.get().is_zero() {
            return;
        }

        let score = ok.then(|| {
            sample.elapsed.get().as_secs_f64()
                / if self.key.1 {
                    sample.bytes.get().max(1) as f64
                } else {
                    1.0
                }
        });
        TIMINGS.lock().unwrap().entry(self.key).or_default().record(
            self.source,
            Instant::now(),
            score,
        );
    }
}

pub(super) fn choices(
    raw_url: &str,
    size: Option<u64>,
    control: &Control,
) -> Vec<(
    String,
    super::transfer::Policy<'static>,
    usize,
    Option<Choice>,
)> {
    use super::transfer::Policy;

    let Some(mirror) = &control.mirror else {
        return vec![(
            raw_url.to_owned(),
            Policy::Source(&files::Repository::Official),
            3,
            None,
        )];
    };

    let Some((url, route)) = mirror_url(raw_url) else {
        return vec![(
            raw_url.to_owned(),
            Policy::Source(&files::Repository::Official),
            3,
            None,
        )];
    };

    let large = size.filter(|&bytes| bytes >= LARGE_FILE_BYTES);
    let key = (route, large.is_some());
    let preferred = Choice::preferred(mirror, key).source;

    [preferred, preferred.other()]
        .into_iter()
        .enumerate()
        .map(|(i, source)| {
            let (url, policy, attempts) = match source {
                Source::Official => (
                    raw_url.to_owned(),
                    Policy::Source(&files::Repository::Official),
                    if i == 0 { 1 } else { 3 },
                ),
                Source::Bmclapi => (
                    url.to_string(),
                    Policy::Source(&files::Repository::Mirror),
                    1,
                ),
            };

            (
                url,
                policy,
                attempts,
                Some(Choice {
                    source,
                    key,
                    auto: mirror.auto,
                }),
            )
        })
        .collect()
}

async fn fallback<T>(
    first: Result<T>,
    source: Source,
    second: impl AsyncFnOnce() -> Result<T>,
) -> Result<T> {
    match first {
        Ok(value) => Ok(value),
        Err(error) => second()
            .await
            .with_context(|| format!("{} - {error:#}", source.failure())),
    }
}

pub(super) fn secure_node(url: &Url) -> bool {
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.fragment().is_none()
        && matches!(url.host(), Some(Host::Domain(host))
                if !host.ends_with('.') && host.contains('.')
                    && !host.ends_with(".localhost") && !host.ends_with(".local"))
}

fn mirror_url(raw: &str) -> Option<(Url, Route)> {
    let url = Url::parse(raw).ok().filter(files::secure_url)?;
    let path = url.path();
    let (prefix, suffix, route) = match url.host_str()? {
        "piston-meta.mojang.com" | "launchermeta.mojang.com"
            if path == "/mc/game/version_manifest_v2.json" =>
        {
            ("", path, Route::VersionCatalog)
        }
        "piston-meta.mojang.com" | "launchermeta.mojang.com" => ("", path, Route::Metadata),
        "piston-data.mojang.com" | "launcher.mojang.com" => ("", path, Route::Client),
        "resources.download.minecraft.net" => ("/assets", path, Route::Assets),
        "libraries.minecraft.net" => ("/maven", path, Route::MojangMaven),
        "maven.minecraftforge.net" => ("/maven", path, Route::ForgeMaven),
        "maven.fabricmc.net" => ("/maven", path, Route::FabricMaven),
        "maven.neoforged.net" => {
            let relative = path.strip_prefix("/releases/")?;
            if !relative.starts_with("net/neoforged/") {
                return None;
            }

            ("/maven/", relative, Route::NeoForgeMaven)
        }
        "meta.fabricmc.net" => ("/fabric-meta", path, Route::FabricMetadata),
        _ => return None,
    };
    let mut mapped = Url::parse(&format!("{BMCLAPI}{prefix}{suffix}")).ok()?;

    mapped.set_query(url.query());

    // A missing sidecar must not make the installer or all its dependencies
    // lose their mirror preference.
    let route = if prefix.starts_with("/maven") && path.ends_with(".sha1") {
        Route::MavenChecksum
    } else {
        route
    };

    Some((mapped, route))
}

#[cfg(test)]
#[path = "../../../test/core/minecraft/mirror.rs"]
mod tests;

#[cfg(test)]
#[path = "../../../test/core/minecraft/metadata_hedge.rs"]
mod hedge_tests;
