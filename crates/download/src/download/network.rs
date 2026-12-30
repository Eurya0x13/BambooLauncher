//! Share the process HTTP budget across jobs. An idle connection is never
//! reserved for hypothetical work. As requests finish, the next slot goes
//! to the least represented destination, then to its least represented job.
use std::{
    collections::{HashMap, VecDeque},
    sync::{
        LazyLock, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

use tokio::sync::oneshot;
use url::Origin;

const LIMIT: usize = 192;
pub(super) static NETWORK: LazyLock<Network> = LazyLock::new(Network::default);

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
pub(super) struct Job(usize);

impl Default for Job {
    fn default() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

#[derive(Default)]
pub(super) struct Network(Mutex<State>);

#[derive(Default)]
struct State {
    // At most LIMIT entries. Move the origin here instead of allocating
    // per-origin and per-job counters on the uncontended path.
    active: Vec<Request>,
    queue: VecDeque<Waiting>,
    next: u64,
    grants: u64,
}

struct Request {
    id: u64,
    job: Job,
    origin: Origin,
}

struct Waiting {
    request: Request,
    since: u64,
    wake: oneshot::Sender<()>,
}

pub(super) struct Slot<'a> {
    pool: &'a Network,
    id: u64,
}

impl State {
    fn balanced_index(&self) -> usize {
        // Only build a load snapshot when two or more requests compete.
        let mut origins = HashMap::new();
        let mut jobs = HashMap::new();

        for active in &self.active {
            *origins.entry(&active.origin).or_insert(0usize) += 1;
            *jobs.entry(active.job).or_insert(0usize) += 1;
        }

        self.queue
            .iter()
            .enumerate()
            .min_by_key(|(_, waiting)| {
                (
                    origins.get(&waiting.request.origin).copied().unwrap_or(0),
                    jobs.get(&waiting.request.job).copied().unwrap_or(0),
                )
            })
            .unwrap()
            .0
    }

    fn hand_off(&mut self) -> Option<oneshot::Sender<()>> {
        let oldest = self.queue.front()?;

        // After a window of grants, alternate oldest-first and balancing.
        // Continuous arrivals cannot starve old work, and a deep backlog
        // cannot force every slot back to the same destination.
        let aged = self.grants.wrapping_sub(oldest.since) >= LIMIT as u64;

        let index = if self.queue.len() == 1 || (aged && self.grants.is_multiple_of(2)) {
            0
        } else {
            self.balanced_index()
        };

        let waiting = self.queue.remove(index).unwrap();

        self.grants = self.grants.wrapping_add(1);
        self.active.push(waiting.request);

        Some(waiting.wake)
    }
}

impl Network {
    pub(super) async fn acquire(&self, job: Job, origin: Origin) -> Slot<'_> {
        let (slot, receiver) = {
            let mut state = self.0.lock().unwrap();
            let id = state.next;
            state.next = id.wrapping_add(1);
            let request = Request { id, job, origin };
            let slot = Slot { pool: self, id };

            if state.active.len() < LIMIT {
                state.active.push(request);
                return slot;
            }

            let (wake, receiver) = oneshot::channel();
            let since = state.grants;
            state.queue.push_back(Waiting {
                request,
                since,
                wake,
            });

            (slot, receiver)
        };
        receiver.await.expect("HTTP queue closed");
        slot
    }
}

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        let mut state = self.pool.0.lock().unwrap();

        // A grant is active before its wakeup is sent. If cancellation wins
        // that race we still return the slot and wake the next waiter.
        if let Some(index) = state.active.iter().position(|r| r.id == self.id) {
            state.active.swap_remove(index);
            let wake = state.hand_off();
            drop(state);

            if let Some(wake) = wake {
                let _ = wake.send(());
            }
        } else {
            let index = state
                .queue
                .iter()
                .position(|w| w.request.id == self.id)
                .expect("queued HTTP request");
            let cancelled = state.queue.remove(index);
            drop(state);
            drop(cancelled);
        }
    }
}

#[cfg(test)]
#[path = "../../../../test/core/download/network.rs"]
mod tests;
