//! Server-requested cooldowns apply to each HTTP origin, across installation jobs.
use std::{
    collections::HashMap,
    fmt,
    sync::{
        LazyLock, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant, SystemTime},
};

use anyhow::Result;
use reqwest::{StatusCode, header};
use url::{Origin, Url};

use super::{Control, FileAdmission, http};

// Match the existing per-request time budget. A longer server delay is
// reported to the caller; it is never shortened to send an early request.
const MAX_AUTO_WAIT: Duration = Duration::from_secs(120);

#[derive(Clone, Copy, Debug)]
struct Cooldown {
    observed: Instant,
    delay: Duration,
    status: StatusCode,
}

impl Cooldown {
    fn remaining(self, now: Instant) -> Duration {
        self.delay
            .saturating_sub(now.saturating_duration_since(self.observed))
    }
}

#[derive(Debug)]
struct Deferred {
    origin: Origin,
    cooldown: Cooldown,
    sent: bool,
}

impl fmt::Display for Deferred {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let wait = self.cooldown.remaining(Instant::now());
        let seconds = wait
            .as_secs()
            .saturating_add(u64::from(wait.subsec_nanos() > 0));
        write!(
            f,
            "{} 返回 HTTP {}，{} 秒后可重试",
            self.origin.ascii_serialization(),
            self.cooldown.status,
            seconds
        )
    }
}
impl std::error::Error for Deferred {}

static PENDING: AtomicBool = AtomicBool::new(false);
#[derive(Default)]
struct Registry {
    origins: HashMap<Origin, Cooldown>,
    next_expiry: Option<Instant>,
}

impl Registry {
    fn prune(&mut self, now: Instant) {
        if self.next_expiry.is_some_and(|expiry| expiry <= now) {
            self.next_expiry = None;
            self.origins.retain(|_, cooldown| {
                let remaining = cooldown.remaining(now);
                if remaining.is_zero() {
                    return false;
                }

                if let Some(expiry) = now.checked_add(remaining) {
                    self.next_expiry = Some(self.next_expiry.map_or(expiry, |old| old.min(expiry)));
                }

                true
            });
            PENDING.store(!self.origins.is_empty(), Ordering::Release);
        }
    }

    fn record(&mut self, origin: Origin, cooldown: Cooldown) -> Cooldown {
        let now = cooldown.observed;
        self.prune(now);

        if let Some(previous) = self.origins.get(&origin)
            && previous.remaining(now) >= cooldown.delay
        {
            return *previous;
        }

        if !cooldown.delay.is_zero() {
            if let Some(expiry) = now.checked_add(cooldown.delay) {
                self.next_expiry = Some(self.next_expiry.map_or(expiry, |old| old.min(expiry)));
            }

            self.origins.insert(origin, cooldown);
            PENDING.store(true, Ordering::Release);
        }

        cooldown
    }
}

static COOLDOWNS: LazyLock<Mutex<Registry>> = LazyLock::new(Mutex::default);

pub fn retry_after(value: &str, now: SystemTime) -> Option<Duration> {
    let value = value.trim();
    if !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()) {
        // An overflowing decimal still means "later", never "retry now".
        return Some(Duration::from_secs(value.parse().unwrap_or(u64::MAX)));
    }

    let when = httpdate::parse_http_date(value).ok()?;
    Some(when.duration_since(now).unwrap_or_default())
}

pub(super) fn check(url: &Url) -> Result<()> {
    if !PENDING.load(Ordering::Acquire) {
        return Ok(());
    }

    let mut pending = COOLDOWNS.lock().unwrap();
    pending.prune(Instant::now());
    let origin = url.origin();
    if let Some(&cooldown) = pending.origins.get(&origin) {
        return Err(Deferred {
            origin,
            cooldown,
            sent: false,
        }
        .into());
    }

    Ok(())
}

pub(super) fn observe(url: &Url, status: StatusCode, headers: &header::HeaderMap) -> Result<()> {
    if !matches!(
        status,
        StatusCode::TOO_MANY_REQUESTS | StatusCode::SERVICE_UNAVAILABLE
    ) {
        return Ok(());
    }

    let Some(delay) = headers
        .get(header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| retry_after(s, SystemTime::now()))
    else {
        return Ok(());
    };

    let origin = url.origin();
    let cooldown = COOLDOWNS.lock().unwrap().record(
        origin.clone(),
        Cooldown {
            observed: Instant::now(),
            delay,
            status,
        },
    );

    Err(Deferred {
        origin,
        cooldown,
        sent: true,
    }
    .into())
}

struct Source {
    attempts: usize,
    remaining: usize,
    ready_at: Instant,
}

pub async fn retry<'a, T>(
    control: &'a Control,
    mut limits: impl ExactSizeIterator<Item = usize>,
    mut admission: Option<&mut FileAdmission<'a>>,
    mut fetch: impl AsyncFnMut(usize) -> Result<T>,
) -> Result<T> {
    anyhow::ensure!(limits.len() > 0, "没有可用的文件下载地址");
    let mut index = 0;
    let mut sources = Vec::new();
    let mut wait_budget = MAX_AUTO_WAIT;

    loop {
        control.until_interrupted(std::future::ready(())).await?;
        let error = match fetch(index).await {
            Ok(value) => return Ok(value),
            Err(error) if error.is::<super::Paused>() => return Err(error),
            Err(error) => error,
        };
        control.check_cancelled()?;
        let now = Instant::now();
        if sources.is_empty() {
            // Successful downloads need no per-source retry state.
            sources.extend(limits.by_ref().map(|attempts| Source {
                attempts,
                remaining: attempts,
                ready_at: now,
            }));
        }

        let source = &mut sources[index];
        let deferred = error.downcast_ref::<Deferred>();

        if deferred.is_none_or(|d| d.sent) {
            source.remaining = source.remaining.saturating_sub(1);
        }

        if deferred.is_none() && !http::retryable(&error) {
            source.remaining = 0;
        }

        let mut delay = deferred.map_or(Duration::ZERO, |d| d.cooldown.remaining(now));
        if delay.is_zero() {
            let failures = source.attempts - source.remaining;
            // First transient retry runs immediately so mirror dispatchers can
            // hand out a fresh healthy edge node without artificial sleep.
            delay = if failures <= 1 {
                Duration::ZERO
            } else {
                Duration::from_millis(150 * (failures - 1) as u64)
            };
        }

        if delay <= wait_budget {
            source.ready_at = now + delay;
        } else {
            source.remaining = 0;
        }

        // Only switch away immediately when the server requested a cooldown or
        // this source has no attempts left. Transient edge-node drops should
        // retry the preferred source before falling back to a slower origin.
        let keep_current = deferred.is_none() && sources[index].remaining > 0;
        let Some((next, source)) = (if keep_current {
            Some((index, &sources[index]))
        } else {
            sources
                .iter()
                .enumerate()
                .filter(|(_, source)| source.remaining > 0)
                .min_by_key(|(_, source)| source.ready_at)
        }) else {
            return Err(error);
        };

        index = next;
        let delay = source.ready_at.saturating_duration_since(Instant::now());
        if delay > wait_budget {
            return Err(error);
        }

        if !delay.is_zero() {
            super::trace::retry(delay, index);

            // The fetch future (including range windows and HTTP permits) is gone.
            if let Some(admission) = admission.as_deref_mut() {
                admission.wait(delay, control).await?;
            } else {
                control.until_interrupted(tokio::time::sleep(delay)).await?;
            }

            wait_budget -= delay;
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
#[path = "../../../../test/core/download/support.rs"]
pub(super) mod support;

#[cfg(test)]
#[path = "../../../../test/core/download/download_backoff.rs"]
pub(super) mod tests;
