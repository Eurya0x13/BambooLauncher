//! Keep per-origin FIFO order while looking past a congested origin. The hint
//! comes from the declared URL. Redirects and mirror selection still have to
//! acquire a permit for the actual endpoint before sending a request.
use std::{collections::VecDeque, sync::Arc};

use anyhow::Result;
use futures_util::{Stream, StreamExt as _, stream::FuturesUnordered};
use tokio::sync::Semaphore;
use url::Origin;

use super::{Candidate, Control, WORKERS, http::HOST_LIMIT};

pub(crate) const WINDOW: usize = WORKERS * 2;
// Stop polling input after this many pending descriptors (plus the remainder
// of one batch). No files, sockets or response buffers are opened for them.
const LOOKAHEAD: usize = 256;

struct Lane<T> {
    origin: Option<Origin>,
    pending: VecDeque<T>,
    active: usize,
}

pub(crate) async fn dispatch<T, B, F>(
    control: &Control,
    batches: impl Stream<Item = Result<B>>,
    origin: impl Fn(&T) -> Option<Origin>,
    start: impl Fn(usize, T, Candidate) -> F,
) -> Result<()>
where
    B: IntoIterator<Item = T>,
    F: Future<Output = Result<()>>,
{
    let window = Arc::new(Semaphore::new(WINDOW));
    let mut lanes: VecDeque<Lane<T>> = VecDeque::new();
    let mut running = FuturesUnordered::new();
    let mut pending = 0;
    let mut worker = 0;
    let mut exhausted = false;

    futures_util::pin_mut!(batches);
    let result: Result<()> = async {
        while !exhausted || pending != 0 || !running.is_empty() {
            // Do not consume the remaining file slots waiting for the same
            // HTTP pool. A healthy origin can still appear in a later batch.
            let next = lanes
                .iter()
                .position(|lane| !lane.pending.is_empty() && lane.active < HOST_LIMIT);
            tokio::select! {
                batch = batches.next(), if !exhausted && pending < LOOKAHEAD => {
                    let Some(batch) = batch else {
                        exhausted = true;
                        continue;
                    };
                    for item in batch? {
                        let key = origin(&item);
                        if let Some(lane) = lanes.iter_mut().find(|lane| lane.origin == key) {
                            lane.pending.push_back(item);
                        } else {
                            lanes.push_back(Lane {
                                origin: key,
                                pending: VecDeque::from([item]),
                                active: 0,
                            });
                        }
                        pending += 1;
                    }
                }
                candidate = Candidate::take(window.clone(), control), if next.is_some() => {
                    let mut lane = lanes.remove(next.unwrap()).unwrap();
                    let task = start(worker, lane.pending.pop_front().unwrap(), candidate?);
                    worker += 1;
                    pending -= 1;
                    lane.active += 1;
                    let key = lane.origin.clone();
                    running.push(async move { (key, task.await) });
                    lanes.push_back(lane);
                }
                Some((key, outcome)) = running.next(), if !running.is_empty() => {
                    outcome?;
                    let i = lanes.iter().position(|lane| lane.origin == key).unwrap();
                    lanes[i].active -= 1;
                    if lanes[i].active == 0 && lanes[i].pending.is_empty() {
                        lanes.remove(i);
                    }
                }
            }
        }

        control.check_cancelled()
    }
    .await;

    if result.is_err() {
        // Preserve the initial error. Let active writes and publications exit
        // through their normal cancellation paths before returning it.
        control.cancel();
        while running.next().await.is_some() {}
    }

    result
}

#[cfg(test)]
#[path = "../../../test/core/download/scheduler.rs"]
mod tests;
