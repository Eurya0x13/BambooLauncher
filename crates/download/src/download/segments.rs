//! Parallel archive ranges. The journal records only writes synchronized to disk.
use std::{
    cell::Cell,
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
pub(super) const THRESHOLD: u64 = 2 * MIB;
const PROBE: u64 = 256 * 1024;
const INITIAL_BLOCK: u64 = 2 * MIB;
const MIN_BLOCK: u64 = 512 * 1024;
const MIN_PARALLEL_TAIL: u64 = MIN_BLOCK * 2;
const MAX_BLOCK: u64 = 4 * MIB;
const LANES: usize = 8;
const CHECKPOINT_BYTES: u64 = 8 * MIB;
const CHECKPOINT_INTERVAL: Duration = Duration::from_secs(3);
const MAX_PROBE_HEADERS: Duration = Duration::from_secs(5);
const SLOW_NODE_BYTES_PER_SEC: f64 = 128.0 * 1024.0;
const SLOW_NODE_MIN_ELAPSED: Duration = Duration::from_millis(2500);
const TAIL_RANGE_HEDGE_DELAY: Duration = Duration::from_millis(2500);
const MAX_NODE_ROTATIONS: usize = 2;
const MAX_LOCAL_RANGE_RETRIES: usize = 3;
static WINDOWS: Semaphore = Semaphore::const_new(6);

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
    Probe(Vec<u8>, Option<header::HeaderValue>, Option<String>),
    Data(Vec<u8>),
}

fn validator(headers: &header::HeaderMap) -> Option<&header::HeaderValue> {
    if let Some(tag) = headers.get(header::ETAG)
        && headers.get_all(header::ETAG).iter().count() == 1
        && tag.to_str().is_ok_and(strong_etag)
    {
        return Some(tag);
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

enum Start {
    Resume,
    Probe(Option<String>),
}

enum Condition<'a> {
    Probe,
    Primary {
        tag: &'a header::HeaderValue,
        node: &'a Cell<Option<&'a str>>,
    },
    // Do not send an opaque validator to another origin until that origin
    // has independently supplied it. Require an explicit match on every 206.
    Peer {
        expected: &'a header::HeaderValue,
        confirmed: bool,
    },
}

fn expired_redirect(error: &anyhow::Error) -> bool {
    matches!(
        error
            .downcast_ref::<reqwest::Error>()
            .and_then(reqwest::Error::status),
        Some(StatusCode::FORBIDDEN | StatusCode::NOT_FOUND | StatusCode::GONE)
    )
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
        Condition::Primary { tag, .. } | Condition::Peer { expected: tag, .. } => Some(tag),
    };
    let start = Instant::now();
    let bounds = Some((range.start, Some(range.end - 1)));
    let mut body = if let Condition::Primary { node, .. } = condition
        && let Some(url) = node.get()
    {
        match endpoint.get_from(url, bounds, tag, control).await {
            Err(error) if expired_redirect(&error) => {
                // All lanes share this short-lived redirect. Reissue only the
                // missing range via the original URL, retaining If-Range.
                node.set(None);
                control.check_cancelled()?;
                endpoint.get(bounds, tag, control).await?
            }
            result => result?,
        }
    } else {
        endpoint.get(bounds, tag, control).await?
    };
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
            Condition::Primary { tag, .. } => validator_changed(tag, body.response.headers()),
            Condition::Peer { expected, .. } => {
                validator(body.response.headers()) != Some(expected)
            }
        }
    {
        return Ok((RangeBody::Changed, headers, Duration::ZERO, 0));
    }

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
    if matches!(condition, Condition::Probe) {
        let tag = validator(body.response.headers()).cloned();
        let url = body.response.url();
        let node = (url.as_str() != endpoint.url && endpoint.policy.allows(url, false))
            .then(|| url.as_str().to_owned());

        return Ok((
            RangeBody::Probe(data, tag, node),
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
        let threshold = CHECKPOINT_BYTES;
        if self.pending.as_ref().is_some_and(JoinHandle::is_finished) || unsaved >= threshold {
            self.finish().await?;
        }

        if self.pending.is_none()
            && completed < state.total
            && (unsaved >= threshold || self.started.elapsed() >= CHECKPOINT_INTERVAL)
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
        let length = self.size.unwrap_or(self.limit);
        // A contiguous prefix leaves no holes. If the probe cannot leave enough
        // work for two lanes, resume directly and verify the prefix and tail together.
        if offset > 0 && length - offset < PROBE + MIN_PARALLEL_TAIL {
            return Ok(Outcome::Tail(offset, hash));
        }

        let _window = control.until_interrupted(WINDOWS.acquire()).await??;

        if let Some(state) =
            range_state::State::load(path, self.digest, endpoint.url, self.size, self.limit).await?
        {
            return self
                .download_holes(
                    sources,
                    path,
                    state,
                    Start::Resume,
                    control,
                    progress,
                    verifying,
                )
                .await;
        }

        // Loading an invalid journal may truncate the previous sparse file. The
        // caller supplies a prefix only when there was no journal.
        let (probe, headers, body_time, total) = range(
            endpoint,
            offset..(offset + PROBE).min(length),
            self.size,
            Condition::Probe,
            control,
        )
        .await?;
        let (data, tag, node) = match probe {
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
        let overhead = headers.as_secs_f64() + 0.18 + rounds.saturating_sub(1) as f64 * 0.05;

        if let Some(tag) = tag
            && remaining >= MIN_PARALLEL_TAIL
            && headers < MAX_PROBE_HEADERS
            && gain >= overhead
        {
            // Do not pin a redirect node that already crawled during the probe.
            let pinned = node.filter(|_| {
                !(body_time >= SLOW_NODE_MIN_ELAPSED
                    && (data.len() as f64 / body_time.as_secs_f64()) < SLOW_NODE_BYTES_PER_SEC)
            });
            let state = range_state::State::new(self.digest, endpoint.url, total, &tag, next)?;
            drop(file);

            self.download_holes(
                sources,
                path,
                state,
                Start::Probe(pinned),
                control,
                progress,
                verifying,
            )
            .await
        } else {
            Ok(Outcome::Tail(next, hash))
        }
    }

    async fn download_holes(
        &self,
        sources: Sources<'_>,
        path: &Path,
        mut state: range_state::State,
        start: Start,
        control: &Control,
        progress: &dyn Fn(u64, Option<u64>),
        verifying: &dyn Fn(),
    ) -> Result<Outcome> {
        let endpoint = sources.primary;
        let total = state.total;
        let tag = state.validator();
        let mut confirm_validator = matches!(start, Start::Resume);
        // Only the canonical URL belongs in the persistent range journal.
        let node = Cell::new(match &start {
            Start::Resume => None,
            Start::Probe(url) => url.as_deref(),
        });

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
        let mut active_spans: Vec<Range<u64>> = Vec::new();
        let mut completed = state.received();
        let mut block_size = ((total - completed) / LANES as u64).clamp(MIN_BLOCK, INITIAL_BLOCK);
        let mut node_rotations = 0usize;
        let mut local_range_retries = 0usize;
        let mut tail_hedged = false;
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
                None => (endpoint, Condition::Primary { tag, node: &node }),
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
                            && !in_flight.is_empty()
                            && holes
                                .front()
                                .is_some_and(|span| span.end - span.start >= PROBE)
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

                    active_spans.push(span.clone());
                    in_flight.push(fetch(span, alternate, peer_confirmed));
                }

                // A stalled peer must not hold the entire file until its HTTP
                // timeout. Once only that lane remains, reclaim its range.
                // Likewise, if a single final primary range stalls on a redirect
                // edge node, clear the pinned node and fire a hedged duplicate.
                let next = if let (Some(span), 1) = (&peer_span, in_flight.len()) {
                    match tokio::time::timeout(Duration::from_millis(500), in_flight.next()).await {
                        Ok(next) => next,
                        Err(_) => {
                            in_flight.clear();
                            active_spans.clear();
                            holes.push_front(span.clone());
                            peer_span = None;
                            peer = None;
                            continue;
                        }
                    }
                } else if holes.is_empty()
                    && in_flight.len() == 1
                    && peer_span.is_none()
                    && !tail_hedged
                    && node.get().is_some()
                    && let Some(tail_span) = active_spans.first().cloned()
                {
                    match tokio::time::timeout(TAIL_RANGE_HEDGE_DELAY, in_flight.next()).await {
                        Ok(next) => next,
                        Err(_) => {
                            tail_hedged = true;
                            node.set(None);
                            active_spans.push(tail_span.clone());
                            in_flight.push(fetch(tail_span, None, false));
                            continue;
                        }
                    }
                } else {
                    in_flight.next().await
                };

                let Some((span, from_peer, result)) = next else {
                    break Ok(None);
                };

                if let Some(pos) = active_spans.iter().position(|s| *s == span) {
                    active_spans.swap_remove(pos);
                }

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

                // If a hedged duplicate finishes after the winner already filled this
                // span, discard it without double-counting or failing the file.
                if state.contains(&span) {
                    continue;
                }

                let (body, _, elapsed, _) = match result {
                    Ok(ok) => ok,
                    Err(error)
                        if !error.is::<super::Paused>()
                            && !from_peer
                            && local_range_retries < MAX_LOCAL_RANGE_RETRIES
                            && super::http::retryable(&error)
                            && (node.get().is_some() || tail_hedged) =>
                    {
                        control.check_cancelled()?;
                        local_range_retries += 1;
                        node.set(None);
                        if !active_spans.contains(&span) {
                            holes.push_front(span);
                        }
                        continue;
                    }
                    Err(error) => return Err(error),
                };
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

                if completed == total {
                    break Ok(None);
                }
                let target = next_block(data.len() as u64, elapsed);
                if from_peer {
                    peer_block = (peer_block + target) / 2;
                } else {
                    block_size = (block_size + target) / 2;
                    if node.get().is_some()
                        && node_rotations < MAX_NODE_ROTATIONS
                        && elapsed >= SLOW_NODE_MIN_ELAPSED
                        && (data.len() as f64 / elapsed.as_secs_f64()) < SLOW_NODE_BYTES_PER_SEC
                    {
                        // Shed an overloaded mirror edge node without spamming the dispatcher.
                        node.set(None);
                        node_rotations += 1;
                    }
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
