//! Parallel archive ranges. The journal records only writes synchronized to disk.
use std::{
    collections::VecDeque,
    io,
    ops::Range,
    path::Path,
    time::{Duration, Instant},
};

use anyhow::{Result, ensure};
use futures_util::{StreamExt as _, stream::FuturesUnordered};
use reqwest::{StatusCode, header};
use tokio::{
    fs::File,
    io::{AsyncSeekExt as _, AsyncWriteExt as _},
    sync::Semaphore,
    task::JoinHandle,
};

use super::{
    Control, DISK, Endpoint, Hash, Object, http::Body, interval, open_output, range_state, trace,
};

const MIB: u64 = 1024 * 1024;
pub(super) const THRESHOLD: u64 = 64 * MIB;
const PROBE: u64 = 512 * 1024;
const INITIAL_BLOCK: u64 = 4 * MIB;
const MIN_BLOCK: u64 = 2 * MIB;
const MAX_BLOCK: u64 = 8 * MIB;
const LANES: usize = 3;
const CHECKPOINT_BYTES: u64 = 16 * MIB;
const CHECKPOINT_INTERVAL: Duration = Duration::from_secs(1);
static WINDOWS: Semaphore = Semaphore::const_new(3);

pub(super) struct Sources<'a> {
    pub primary: &'a Endpoint<'a>,
    pub peer: Option<&'a Endpoint<'a>>,
}

pub(super) enum Outcome {
    Complete(u64),
    Single(Option<Body>),
    Tail(u64, Hash),
}

enum RangeBody {
    Full(Body),
    Changed,
    Probe(Vec<u8>, Option<header::HeaderValue>, String),
    Data(Vec<u8>),
}

fn validator(headers: &header::HeaderMap) -> Option<&header::HeaderValue> {
    if let Some(tag) = headers.get(header::ETAG) {
        if headers.get_all(header::ETAG).iter().count() != 1 {
            return None;
        }

        return tag
            .to_str()
            .ok()
            .filter(|tag| strong_etag(tag))
            .map(|_| tag);
    }

    let modified = headers.get(header::LAST_MODIFIED)?;
    let date = httpdate::parse_http_date(headers.get(header::DATE)?.to_str().ok()?).ok()?;
    let modified_at = httpdate::parse_http_date(modified.to_str().ok()?).ok()?;

    // A conservative margin for client caches that cannot establish a common clock.
    (date.duration_since(modified_at).ok()? >= Duration::from_secs(60)).then_some(modified)
}

pub(super) fn strong_etag(tag: &str) -> bool {
    tag.len() >= 2
        && tag.starts_with('"')
        && tag.ends_with('"')
        && tag[1..tag.len() - 1]
            .bytes()
            .all(|b| b == b'!' || (b'#'..=b'~').contains(&b))
}

fn validator_changed(expected: &header::HeaderValue, headers: &header::HeaderMap) -> bool {
    let name = if expected.as_bytes().starts_with(b"\"") {
        header::ETAG
    } else {
        header::LAST_MODIFIED
    };

    headers.get(name).is_some_and(|actual| actual != expected)
}

enum Condition<'a> {
    Probe,
    Primary(&'a header::HeaderValue),
    // Do not send an opaque validator to another origin until that origin
    // has independently supplied it. Require an explicit match on every 206.
    Peer {
        expected: &'a header::HeaderValue,
        confirmed: bool,
    },
}

async fn range(
    endpoint: &Endpoint<'_>,
    range: Range<u64>,
    total: Option<u64>,
    condition: Condition<'_>,
    control: &Control,
) -> Result<(RangeBody, Duration, Duration, u64)> {
    let tag = match condition {
        Condition::Probe
        | Condition::Peer {
            confirmed: false, ..
        } => None,
        Condition::Primary(tag) | Condition::Peer { expected: tag, .. } => Some(tag),
    };
    let start = Instant::now();
    let mut body = endpoint
        .get(Some((range.start, Some(range.end - 1))), tag, control)
        .await?;
    let headers = start.elapsed();

    if body.response.status() == StatusCode::OK {
        return Ok((RangeBody::Full(body), headers, Duration::ZERO, 0));
    }

    let Some((first, last, length)) = interval(&body) else {
        return Ok((RangeBody::Changed, headers, Duration::ZERO, 0));
    };

    if body.response.status() != StatusCode::PARTIAL_CONTENT
        || first != range.start
        || last != (range.end.min(length) - 1)
        || total.is_some_and(|total| total != length)
        || match condition {
            Condition::Probe => false,
            Condition::Primary(expected) => validator_changed(expected, body.response.headers()),
            Condition::Peer { expected, .. } => {
                validator(body.response.headers()) != Some(expected)
            }
        }
    {
        return Ok((RangeBody::Changed, headers, Duration::ZERO, 0));
    }

    let probe = matches!(condition, Condition::Probe);
    let received_tag = probe
        .then(|| validator(body.response.headers()).cloned())
        .flatten();
    let resolved_url = probe.then(|| body.response.url().as_str().to_owned());
    let size = (last - first + 1) as usize;
    let start = Instant::now();
    let mut data = Vec::with_capacity(size);

    while let Some(chunk) = body.chunk(&endpoint.sample, control).await? {
        if chunk.len() > size - data.len() {
            return Ok((RangeBody::Changed, headers, Duration::ZERO, 0));
        }

        data.extend_from_slice(&chunk);
    }

    if data.len() != size {
        return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "分块下载不完整").into());
    }

    // A probe needs the origin's validator. A resumed range already carries it.
    if probe {
        return Ok((
            RangeBody::Probe(data, received_tag, resolved_url.unwrap_or_default()),
            headers,
            start.elapsed(),
            length,
        ));
    }

    Ok((RangeBody::Data(data), headers, start.elapsed(), length))
}

fn next_range(holes: &mut VecDeque<Range<u64>>, size: u64) -> Option<Range<u64>> {
    let first = holes.front_mut()?;
    let start = first.start;
    first.start = (start + size).min(first.end);
    let end = first.start;
    if end == first.end {
        holes.pop_front();
    }

    Some(start..end)
}

fn next_block(bytes: u64, elapsed: Duration) -> u64 {
    // Shorter blocks leave less buffered data and work for the last lane.
    let bytes = (0.5 * bytes as f64 / elapsed.as_secs_f64().max(0.001)) as u64;
    bytes.clamp(MIN_BLOCK, MAX_BLOCK)
}

struct Checkpoint {
    bytes: u64,
    started: Instant,
    pending: Option<JoinHandle<Result<()>>>,
}

impl Checkpoint {
    fn start(
        &mut self,
        state: &range_state::State,
        path: &Path,
        bytes: u64,
        trace_id: Option<u64>,
    ) {
        let snapshot = state.checkpoint(path);
        self.pending = Some(tokio::spawn(async move {
            let start = trace::now();
            snapshot.await?;
            trace::phase("range.checkpoint", trace_id, start, Some(bytes));
            Ok(())
        }));
        self.bytes = bytes;
        self.started = Instant::now();
    }

    async fn after_range(
        &mut self,
        state: &range_state::State,
        path: &Path,
        writing: &mut File,
        completed: u64,
        trace_id: Option<u64>,
    ) -> Result<()> {
        let unsaved = completed - self.bytes;
        if self.pending.as_ref().is_some_and(JoinHandle::is_finished) || unsaved >= CHECKPOINT_BYTES
        {
            self.finish().await?;
        }

        if self.pending.is_none()
            && completed < state.total
            && (unsaved >= CHECKPOINT_BYTES || self.started.elapsed() >= CHECKPOINT_INTERVAL)
        {
            writing.flush().await?;
            self.start(state, path, completed, trace_id);
        }

        Ok(())
    }

    async fn finish(&mut self) -> Result<()> {
        if let Some(task) = self.pending.take() {
            task.await??;
        }

        Ok(())
    }
}

impl Object<'_> {
    pub(super) async fn segmented(
        &self,
        sources: Sources<'_>,
        path: &Path,
        (offset, mut hash): (u64, Hash),
        control: &Control,
        progress: &dyn Fn(u64, Option<u64>),
        verifying: &dyn Fn(),
    ) -> Result<Outcome> {
        let endpoint = sources.primary;
        let _window = control.until_interrupted(WINDOWS.acquire()).await??;

        if let Some(state) =
            range_state::State::load(path, self.digest, endpoint.url, self.size, self.limit).await?
        {
            return self
                .download_holes(sources, path, state, true, control, progress, verifying)
                .await;
        }

        // Loading an invalid journal may truncate the previous sparse file. The
        // caller supplies a prefix only when there was no journal.
        let length = self.size.unwrap_or(self.limit);
        let (probe, headers, body_time, total) = range(
            endpoint,
            offset..(offset + PROBE).min(length),
            self.size,
            Condition::Probe,
            control,
        )
        .await?;
        let (data, tag, resolved_url) = match probe {
            RangeBody::Full(body) => return Ok(Outcome::Single(Some(body))),
            RangeBody::Changed => return Ok(Outcome::Single(None)),
            RangeBody::Probe(data, tag, url) => (data, tag, url),
            RangeBody::Data(_) => unreachable!("range probe has no validator"),
        };

        if total > self.limit {
            return Ok(Outcome::Single(None));
        }

        let next = offset + data.len() as u64;
        let mut file = open_output(path, offset).await?;
        {
            let _disk = DISK.acquire().await?;
            file.write_all(&data).await?;
            file.flush().await?;
        }
        hash.update(&data);
        progress(next, Some(total));
        let remaining = total - next;
        let estimated = body_time.as_secs_f64() * remaining as f64 / data.len() as f64;
        let rounds = remaining.div_ceil(INITIAL_BLOCK * LANES as u64);
        let gain = estimated * (1.0 - 1.0 / LANES as f64);

        if let Some(tag) = tag
            && remaining >= INITIAL_BLOCK
            && headers < Duration::from_millis(250)
            && gain >= 0.18 + rounds.saturating_sub(1) as f64 * headers.as_secs_f64()
        {
            let state = range_state::State::new(self.digest, endpoint.url, total, &tag, next)?;
            drop(file);

            // Pin subsequent range lanes to the resolved redirect node when the
            // policy permits it directly (e.g. OpenBMCLAPI edge nodes), avoiding
            // cross-node ETag mismatches and repeated redirect hops per chunk.
            let can_pin = !resolved_url.is_empty()
                && resolved_url != endpoint.url
                && url::Url::parse(&resolved_url)
                    .is_ok_and(|url| endpoint.policy.allows(&url, false));
            if can_pin {
                let pinned = Endpoint {
                    url: &resolved_url,
                    policy: endpoint.policy,
                    sample: super::Sample {
                        file: endpoint.sample.file,
                        ..Default::default()
                    },
                };
                let pinned_sources = Sources {
                    primary: &pinned,
                    peer: sources.peer,
                };
                let outcome = self
                    .download_holes(
                        pinned_sources,
                        path,
                        state,
                        false,
                        control,
                        progress,
                        verifying,
                    )
                    .await;
                endpoint
                    .sample
                    .bytes
                    .set(endpoint.sample.bytes.get() + pinned.sample.bytes.get());
                endpoint
                    .sample
                    .elapsed
                    .set(endpoint.sample.elapsed.get() + pinned.sample.elapsed.get());
                outcome
            } else {
                self.download_holes(sources, path, state, false, control, progress, verifying)
                    .await
            }
        } else {
            Ok(Outcome::Tail(next, hash))
        }
    }

    async fn download_holes(
        &self,
        sources: Sources<'_>,
        path: &Path,
        mut state: range_state::State,
        mut confirm_validator: bool,
        control: &Control,
        progress: &dyn Fn(u64, Option<u64>),
        verifying: &dyn Fn(),
    ) -> Result<Outcome> {
        let endpoint = sources.primary;
        let total = state.total;
        let tag = state.validator();

        // The journal remains pinned to the primary. Dates and weak tags
        // cannot authorize mixing. Only the manifest digest permits publication.
        let mut peer = sources
            .peer
            .filter(|_| tag.to_str().is_ok_and(|s| s.len() > 2 && strong_etag(s)));
        let mut peer_span = None;
        let mut peer_block = PROBE;
        let mut peer_confirmed = false;
        let mut holes = VecDeque::from(state.holes());
        let mut writing = File::options().write(true).open(path).await?;
        let mut in_flight = FuturesUnordered::new();
        let mut block_size = INITIAL_BLOCK;
        let mut completed = state.received();
        let mut checkpoint = Checkpoint {
            bytes: completed,
            started: Instant::now(),
            pending: None,
        };
        let mut needs_initial_checkpoint = !confirm_validator;

        if needs_initial_checkpoint {
            checkpoint.start(&state, path, completed, endpoint.sample.file);
        }

        trace::phase(
            "range.reuse",
            endpoint.sample.file,
            trace::now(),
            Some(completed),
        );
        progress(completed, Some(total));
        let fetch = async |span: Range<u64>, alternate: Option<&Endpoint<'_>>, confirmed: bool| {
            let tag = &tag;
            let (source, condition) = match alternate {
                Some(other) => (
                    other,
                    Condition::Peer {
                        expected: tag,
                        confirmed,
                    },
                ),
                None => (endpoint, Condition::Primary(tag)),
            };
            let read = range(source, span.clone(), Some(total), condition, control).await;

            (span, alternate.is_some(), read)
        };
        let transfer: Result<Option<Outcome>> = async {
            loop {
                let lanes = if confirm_validator { 1 } else { LANES };
                while in_flight.len() < lanes {
                    // Borrow one existing lane, never another window. Its
                    // first small request covers real, previously missing data.
                    let alternate = peer.filter(|_| {
                        !confirm_validator
                            && peer_span.is_none()
                            && in_flight.len() == LANES - 1
                            && holes
                                .front()
                                .is_some_and(|span| span.end - span.start >= MIN_BLOCK)
                    });

                    let size = if alternate.is_some() {
                        peer_block
                    } else {
                        block_size
                    };

                    let Some(span) = next_range(&mut holes, size) else {
                        break;
                    };

                    if alternate.is_some() {
                        peer_span = Some(span.clone());
                    }

                    in_flight.push(fetch(span, alternate, peer_confirmed));
                }

                // A stalled peer must not hold the entire file until its HTTP
                // timeout. Once only that lane remains, reclaim its range.
                let next = if let (Some(span), 1) = (&peer_span, in_flight.len()) {
                    match tokio::time::timeout(Duration::from_millis(500), in_flight.next()).await {
                        Ok(next) => next,
                        Err(_) => {
                            in_flight.clear();
                            holes.push_front(span.clone());
                            peer_span = None;
                            peer = None;
                            continue;
                        }
                    }
                } else {
                    in_flight.next().await
                };

                let Some((span, from_peer, result)) = next else {
                    break Ok(None);
                };

                if from_peer {
                    peer_span = None;

                    if !matches!(result, Ok((RangeBody::Data(_), ..))) {
                        if let Err(error) = result
                            && error.is::<super::Paused>()
                        {
                            return Err(error);
                        }

                        control.check_cancelled()?;
                        peer = None;
                        holes.push_front(span);
                        continue;
                    }

                    peer_confirmed = true;
                }

                let (body, _, elapsed, _) = result?;
                let data = match body {
                    RangeBody::Data(data) => data,
                    RangeBody::Full(body) => break Ok(Some(Outcome::Single(Some(body)))),
                    RangeBody::Changed => break Ok(Some(Outcome::Single(None))),
                    RangeBody::Probe(..) => unreachable!("parallel range carries a validator"),
                };

                // Overlap creation of the journal with the first requests. It
                // must exist durably before we can write any sparse regions.
                if needs_initial_checkpoint {
                    checkpoint.finish().await?;
                    needs_initial_checkpoint = false;
                }

                {
                    let waited = trace::now();
                    let _disk = DISK.acquire().await?;
                    trace::phase("range.disk_wait", endpoint.sample.file, waited, None);
                    let started = trace::now();
                    writing.seek(io::SeekFrom::Start(span.start)).await?;
                    writing.write_all(&data).await?;
                    trace::phase(
                        "range.write",
                        endpoint.sample.file,
                        started,
                        Some(data.len() as u64),
                    );
                }
                completed += data.len() as u64;
                state.add(span);
                progress(completed, Some(total));
                confirm_validator = false;
                let target = next_block(data.len() as u64, elapsed);
                if from_peer {
                    peer_block = (peer_block + target) / 2;
                } else {
                    block_size = (block_size + target) / 2;
                }

                checkpoint
                    .after_range(&state, path, &mut writing, completed, endpoint.sample.file)
                    .await?;
            }
        }
        .await;
        drop(in_flight);

        // Join the writer before a retry or fallback can manipulate this journal.
        checkpoint.finish().await?;
        writing.flush().await?;

        match transfer {
            Err(error) => {
                if completed != checkpoint.bytes {
                    let sync = trace::now();
                    state.checkpoint(path).await?;
                    trace::phase(
                        "range.checkpoint",
                        endpoint.sample.file,
                        sync,
                        Some(completed),
                    );
                }

                return Err(error);
            }
            Ok(Some(fallback)) => {
                drop(writing);
                range_state::reset(path).await?;
                return Ok(fallback);
            }
            Ok(None) => {}
        }

        ensure!(completed == total, "缺少已下载区间");
        verifying();
        let verified = trace::now();
        let (length, hash) = self.prefix(path, control).await?;
        let matches = length == total && self.digest.matches(hash);

        trace::phase("range.verify", endpoint.sample.file, verified, Some(length));

        if !matches {
            drop(writing);
            range_state::reset(path).await?;
            return Ok(Outcome::Single(None));
        }

        control.check_cancelled()?;
        let sync = trace::now();
        writing.sync_all().await?;
        trace::phase("range.sync", endpoint.sample.file, sync, Some(length));
        range_state::clear(path).await?;

        Ok(Outcome::Complete(total))
    }
}

#[cfg(test)]
#[path = "../../../../test/core/download/download_segments.rs"]
mod tests;
