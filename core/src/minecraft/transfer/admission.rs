use std::{
    cell::RefCell,
    collections::BTreeMap,
    sync::{Arc, Mutex},
    time::Duration,
};

use anyhow::Result;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, watch};

use super::Control;
use crate::minecraft::{Stage, WORKERS};

const MIB: u64 = 1024 * 1024;
pub(super) const LARGE_FILE: u64 = 64 * MIB;
const BYTE_BUDGET: u64 = 160 * MIB;
const LARGE_SLOTS: usize = 2;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Priority {
    Metadata,
    Launch,
    Content,
}

#[derive(Clone, Copy)]
struct Request {
    priority: Priority,
    bytes: u64,
    large: bool,
}

impl Request {
    fn new(stage: Stage, size: Option<u64>) -> Self {
        let priority = match stage {
            Stage::Metadata | Stage::PackArchive => Priority::Metadata,
            Stage::JavaCheck
            | Stage::JavaFiles
            | Stage::Client
            | Stage::Libraries
            | Stage::Loader => Priority::Launch,
            _ => Priority::Content,
        };
        Self {
            priority,
            // Budget outstanding work, not allocated memory. Unknown sizes use an
            // estimate and large files leave room for other streams.
            bytes: size.unwrap_or(4 * MIB).clamp(1, LARGE_FILE),
            large: size.is_some_and(|size| size >= LARGE_FILE),
        }
    }
}

type Key = (Priority, u64);

#[derive(Default)]
struct State {
    next: u64,
    pending: BTreeMap<Key, Request>,
    files: usize,
    large: usize,
    bytes: u64,
}

impl State {
    fn fits(&self, request: Request) -> bool {
        self.files < WORKERS
            && (!request.large || self.large < LARGE_SLOTS)
            && self.bytes + request.bytes <= BYTE_BUDGET
    }

    fn reserve(&mut self, request: Request) {
        self.files += 1;
        self.large += usize::from(request.large);
        self.bytes += request.bytes;
    }
}

#[derive(Default)]
pub(in crate::minecraft) struct Admission {
    state: Mutex<State>,
    changed: watch::Sender<()>,
}

impl Admission {
    async fn acquire(&self, request: Request) -> Permit<'_> {
        let mut changes = self.changed.subscribe();
        let key = {
            let mut state = self.state.lock().unwrap();
            if state.pending.is_empty() && state.fits(request) {
                state.reserve(request);
                return Permit {
                    admission: self,
                    request,
                };
            }
            let key = (request.priority, state.next);
            state.next += 1;
            state.pending.insert(key, request);
            key
        };
        let mut queued = Queued {
            admission: self,
            key: Some(key),
        };
        loop {
            {
                let mut state = self.state.lock().unwrap();
                let first = state
                    .pending
                    .iter()
                    .find(|(_, request)| state.fits(**request));
                if first.is_some_and(|(first, _)| *first == key) {
                    state.pending.remove(&key);
                    state.reserve(request);
                    queued.key = None;
                    self.changed.send_replace(());
                    return Permit {
                        admission: self,
                        request,
                    };
                }
            }
            // The sender lives for the lifetime of the queue.
            changes.changed().await.expect("download queue closed");
        }
    }
}

struct Queued<'a> {
    admission: &'a Admission,
    key: Option<Key>,
}

impl Drop for Queued<'_> {
    fn drop(&mut self) {
        if let Some(key) = self.key {
            self.admission.state.lock().unwrap().pending.remove(&key);
            self.admission.changed.send_replace(());
        }
    }
}

struct Permit<'a> {
    admission: &'a Admission,
    request: Request,
}

impl Drop for Permit<'_> {
    fn drop(&mut self) {
        let mut state = self.admission.state.lock().unwrap();
        state.files -= 1;
        state.large -= usize::from(self.request.large);
        state.bytes -= self.request.bytes;
        if !state.pending.is_empty() {
            self.admission.changed.send_replace(());
        }
    }
}

pub(in crate::minecraft) struct FileAdmission<'a> {
    request: Request,
    active: Option<Permit<'a>>,
    candidate: Option<&'a Candidate>,
}

pub(in crate::minecraft) struct Candidate {
    window: Arc<Semaphore>,
    permit: RefCell<Option<OwnedSemaphorePermit>>,
}

impl Candidate {
    pub(in crate::minecraft) async fn take(
        window: Arc<Semaphore>,
        control: &Control,
    ) -> Result<Self> {
        let candidate = Self {
            window,
            permit: RefCell::new(None),
        };
        candidate.enter(control).await?;
        Ok(candidate)
    }

    pub(in crate::minecraft) fn park(&self) {
        self.permit.borrow_mut().take();
    }

    pub(in crate::minecraft) async fn enter(&self, control: &Control) -> Result<()> {
        if self.permit.borrow().is_some() {
            return Ok(());
        }
        loop {
            control.ready().await?;
            match control
                .until_interrupted(self.window.clone().acquire_owned())
                .await
            {
                Ok(permit) => {
                    self.permit.replace(Some(permit?));
                    return Ok(());
                }
                Err(e) if e.is::<super::Paused>() => continue,
                Err(e) => return Err(e),
            }
        }
    }
}

impl<'a> FileAdmission<'a> {
    pub(in crate::minecraft) async fn acquire(
        control: &'a Control,
        stage: Stage,
        size: Option<u64>,
        candidate: Option<&'a Candidate>,
    ) -> Result<Self> {
        let request = Request::new(stage, size);
        let active = control
            .until_interrupted(control.admission.acquire(request))
            .await?;
        Ok(Self {
            request,
            active: Some(active),
            candidate,
        })
    }

    pub(super) async fn wait(&mut self, delay: Duration, control: &'a Control) -> Result<()> {
        self.active.take();
        if let Some(candidate) = self.candidate {
            candidate.park();
        }
        control.until_interrupted(tokio::time::sleep(delay)).await?;
        if let Some(candidate) = self.candidate {
            candidate.enter(control).await?;
        }
        self.active = Some(
            control
                .until_interrupted(control.admission.acquire(self.request))
                .await?,
        );
        Ok(())
    }
}

#[cfg(test)]
#[path = "../../../../test/core/minecraft/download_admission.rs"]
mod tests;
