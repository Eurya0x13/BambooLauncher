//! Ordered Range reads keep the existing contiguous restart file valid at every boundary.
use std::{cell::Cell, fmt, io, path::Path};

use anyhow::Result;
use futures_util::{StreamExt as _, TryStreamExt as _, stream};
use reqwest::{StatusCode, header};
use tokio::{io::AsyncWriteExt as _, sync::Semaphore};

use super::{Control, DISK, Endpoint, Hash, Object, http::Body, interval, open_output};

pub(super) const THRESHOLD: u64 = 16 * 1024 * 1024;
const PROBE: u64 = 512 * 1024;
const SHORT_TAIL_MS: f64 = 180.0;
// A cold CDN connection includes name resolution and TLS. Avoid opening more
// lanes if even its first response is expensive compared with a local transfer.
const SLOW_RESPONSE_MS: f64 = 250.0;
const BLOCK: u64 = 2 * 1024 * 1024;
const LANES: usize = 3;
// At most 3 files hold a reorder window. A slow early range cannot accumulate the rest of the file.
static WINDOWS: Semaphore = Semaphore::const_new(3);

pub(super) enum Outcome {
    Complete(u64),
    Single(Option<Body>),
    Tail(u64, Hash),
}

#[derive(Debug)]
struct RangeChanged;
impl fmt::Display for RangeChanged {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("服务器的分块响应与请求不一致")
    }
}
impl std::error::Error for RangeChanged {}

fn etag(body: &Body) -> Option<&header::HeaderValue> {
    body.response
        .headers()
        .get(header::ETAG)
        .filter(|tag| tag.as_bytes().starts_with(b"\""))
}

impl Object<'_> {
    pub(super) async fn segmented(
        &self,
        endpoint: &Endpoint<'_>,
        path: &Path,
        (offset, mut hash): (u64, Hash),
        control: &Control,
        progress: &dyn Fn(u64, Option<u64>),
        verifying: &dyn Fn(),
    ) -> Result<Outcome> {
        let _window = control.until_interrupted(WINDOWS.acquire()).await??;
        let request_end = (offset + PROBE).min(self.size.unwrap_or(self.limit)) - 1;
        let before_request = endpoint.sample.elapsed.get();
        let mut first = endpoint
            .get(Some((offset, Some(request_end))), None, control)
            .await?;
        let header_ms = (endpoint.sample.elapsed.get() - before_request).as_secs_f64() * 1000.0;
        let body_start = std::time::Instant::now();
        if first.response.status() == StatusCode::OK {
            // Some CDNs ignore Range. Consume this full response without issuing a second GET.
            return Ok(Outcome::Single(Some(first)));
        }
        let Some((start, end, total)) = interval(&first) else {
            return Ok(Outcome::Single(None));
        };
        if first.response.status() != StatusCode::PARTIAL_CONTENT
            || start != offset
            || total > self.limit
            || self.size.is_some_and(|size| size != total)
            || end != request_end.min(total - 1)
        {
            return Ok(Outcome::Single(None));
        }

        let validator = etag(&first).cloned();
        let bytes = Cell::new(offset);
        progress(offset, Some(total));
        let received = |n: usize| {
            bytes.set(bytes.get() + n as u64);
            progress(bytes.get(), Some(total));
        };
        let mut file = open_output(path, offset).await?;
        let mut probe = Vec::with_capacity((end - start + 1) as usize);
        while let Some(chunk) = first.chunk(&endpoint.sample, control).await? {
            if chunk.len() > (end - start + 1) as usize - probe.len() {
                return Ok(Outcome::Single(None));
            }
            probe.extend_from_slice(&chunk);
            received(chunk.len());
        }
        let elapsed = body_start.elapsed();
        drop(first);
        if probe.len() as u64 != end - start + 1 {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "首个分块不完整").into());
        }
        {
            let _disk = DISK.acquire().await?;
            file.write_all(&probe).await?;
            file.flush().await?;
            hash.update(&probe);
        }
        let next = end + 1;
        let remaining_ms =
            elapsed.as_secs_f64() * 1000.0 * (total - next) as f64 / probe.len() as f64;
        let rounds = (total - next).div_ceil(BLOCK * LANES as u64);
        let extra_requests_ms = rounds.saturating_sub(1) as f64 * header_ms;
        let possible_saving_ms = remaining_ms * (1.0 - 1.0 / LANES as f64);
        if next < total
            && (header_ms >= SLOW_RESPONSE_MS
                || possible_saving_ms < SHORT_TAIL_MS + extra_requests_ms)
        {
            return Ok(Outcome::Tail(next, hash));
        }
        let mut ranges = stream::iter((next..total).step_by(BLOCK as usize))
            .map(|start| {
                let validator = validator.as_ref();
                let received = &received;
                async move {
                    let end = (start + BLOCK).min(total) - 1;
                    let mut body = endpoint
                        .get(Some((start, Some(end))), validator, control)
                        .await?;
                    if body.response.status() != StatusCode::PARTIAL_CONTENT
                        || interval(&body) != Some((start, end, total))
                        || validator.zip(etag(&body)).is_some_and(|(a, b)| a != b)
                    {
                        return Err(RangeChanged.into());
                    }
                    let length = (end - start + 1) as usize;
                    let mut block = Vec::with_capacity(length);
                    while let Some(chunk) = body.chunk(&endpoint.sample, control).await? {
                        if chunk.len() > length - block.len() {
                            return Err(RangeChanged.into());
                        }
                        block.extend_from_slice(&chunk);
                        received(chunk.len());
                    }
                    if block.len() != length {
                        return Err(
                            io::Error::new(io::ErrorKind::UnexpectedEof, "分块下载不完整").into(),
                        );
                    }
                    Ok::<_, anyhow::Error>(block)
                }
            })
            .buffered(LANES);
        loop {
            match ranges.try_next().await {
                Ok(Some(block)) => {
                    let _disk = DISK.acquire().await?;
                    file.write_all(&block).await?;
                    file.flush().await?;
                    hash.update(&block);
                }
                Ok(None) => break,
                Err(e) if e.is::<RangeChanged>() => return Ok(Outcome::Single(None)),
                Err(e) => return Err(e),
            }
        }
        verifying();
        control.check_cancelled()?;
        if !self.digest.matches(hash) {
            // A resumed prefix or mirror may be stale. Retry once as an ordinary verified GET.
            file.set_len(0).await?;
            return Ok(Outcome::Single(None));
        }
        if self.sync_on_complete {
            file.sync_all().await?;
        }
        Ok(Outcome::Complete(total))
    }
}

#[cfg(test)]
#[path = "../../../../test/core/minecraft/download_segments.rs"]
mod tests;
