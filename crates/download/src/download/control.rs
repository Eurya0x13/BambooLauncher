use anyhow::{Result, ensure};
use std::sync::{
    Arc, Condvar, Mutex,
    atomic::{AtomicBool, Ordering},
};

#[derive(Default)]
pub struct Control {
    pub(super) http_hosts: super::JobHosts,
    pub(super) admission: super::Admission,
    pub(super) cancelled: Arc<AtomicBool>,
    paused: Mutex<bool>,
    resume: Condvar,
    pub changed: tokio::sync::watch::Sender<u64>,
}

impl Control {
    // A blocking disk worker observes cancellation, but must never park while
    // holding a disk permit. Its async caller handles suspension.
    pub fn disk_control(&self) -> Self {
        Self {
            cancelled: self.cancelled.clone(),
            ..Self::default()
        }
    }

    pub fn wake(&self) {
        self.changed
            .send_modify(|generation| *generation = generation.wrapping_add(1));
    }

    pub fn check_cancelled(&self) -> Result<()> {
        ensure!(!self.cancelled.load(Ordering::Relaxed), tr!("已取消下载"));
        Ok(())
    }

    pub fn checkpoint(&self) -> Result<()> {
        let mut paused = self.paused.lock().unwrap();
        while *paused && !self.cancelled.load(Ordering::Relaxed) {
            paused = self.resume.wait(paused).unwrap();
        }

        self.check_cancelled()
    }

    pub async fn ready(&self) -> Result<()> {
        let mut changes = self.changed.subscribe();
        loop {
            self.check_cancelled()?;

            if !*self.paused.lock().unwrap() {
                return Ok(());
            }

            changes.changed().await?;
        }
    }

    pub async fn until_interrupted<F: std::future::Future>(&self, work: F) -> Result<F::Output> {
        let mut changes = self.changed.subscribe();
        tokio::pin!(work);

        loop {
            self.check_cancelled()?;

            if *self.paused.lock().unwrap() {
                return Err(super::Paused.into());
            }

            tokio::select! {
                result = &mut work => return Ok(result),
                change = changes.changed() => change?,
            }
        }
    }

    pub fn set_paused(&self, paused: bool) {
        *self.paused.lock().unwrap() = paused;
        self.wake();
        self.resume.notify_all();
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
        self.set_paused(false);
    }
}
