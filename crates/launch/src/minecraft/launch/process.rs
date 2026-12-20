//! Per-launch controls. Only the worker owning Child can signal or reap it.
use super::{Event, LaunchControl};
use std::{
    io,
    process::{Child, ExitStatus},
    sync::{Condvar, Mutex},
    time::Duration,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    Request,
    Force,
}

#[derive(Default)]
struct State {
    pid: Option<u32>,
    pending: Option<Stop>,
    sent: Option<Stop>,
}
#[derive(Default)]
pub(super) struct Controller {
    state: Mutex<State>,
    wake: Condvar,
}

impl LaunchControl {
    pub fn process_id(&self) -> Option<u32> {
        self.0.process.state.lock().unwrap().pid
    }

    pub fn stop_sent(&self) -> Option<Stop> {
        self.0.process.state.lock().unwrap().sent
    }

    pub fn stop_game(&self, mode: Stop) -> bool {
        self.0.process.request(mode)
    }
}

impl Controller {
    fn request(&self, mode: Stop) -> bool {
        let mut state = self.state.lock().unwrap();
        if state.pid.is_none()
            || state.pending == Some(Stop::Force)
            || state.sent == Some(Stop::Force)
            || (mode == Stop::Request && (state.pending.is_some() || state.sent.is_some()))
        {
            return false;
        }

        state.pending = Some(mode);
        self.wake.notify_one();
        true
    }

    pub(super) fn attach(&self, pid: u32) -> Attachment<'_> {
        *self.state.lock().unwrap() = State {
            pid: Some(pid),
            ..Default::default()
        };
        Attachment(self)
    }

    pub(super) fn poll(
        &self,
        child: &mut Child,
        report: &impl Fn(Event),
    ) -> io::Result<Option<ExitStatus>> {
        let status = child.try_wait()?;
        let mut state = self.state.lock().unwrap();

        if status.is_some() {
            state.pid = None;
            state.pending = None;
            return Ok(status);
        }

        if let Some(mode) = state.pending.take() {
            if state.pid != Some(child.id()) {
                return Ok(None);
            }

            let result = match mode {
                Stop::Request => request_exit(child),
                Stop::Force => child.kill(),
            };

            match result {
                Ok(()) => state.sent = Some(mode),
                Err(error) => {
                    drop(state);
                    report(Event::Warning(tr_format!("无法发送退出请求 - {}", error)));
                }
            }
        }

        Ok(None)
    }

    pub(super) fn wait(
        &self,
        child: &mut Child,
        report: &impl Fn(Event),
    ) -> io::Result<ExitStatus> {
        loop {
            if let Some(status) = self.poll(child, report)? {
                return Ok(status);
            }

            let guard = self.state.lock().unwrap();
            let _wait = self
                .wake
                .wait_timeout_while(guard, Duration::from_millis(300), |s| s.pending.is_none())
                .unwrap();
        }
    }
}

pub(super) struct Attachment<'a>(&'a Controller);
impl Drop for Attachment<'_> {
    fn drop(&mut self) {
        let mut state = self.0.state.lock().unwrap();
        state.pid = None;
        state.pending = None;
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn request_exit(child: &Child) -> io::Result<()> {
    // The owning worker just checked try_wait. No other thread can reap this PID.
    if unsafe { libc::kill(child.id() as libc::pid_t, libc::SIGTERM) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(windows)]
fn request_exit(child: &Child) -> io::Result<()> {
    super::host::close_window(child.id())
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn request_exit(_: &Child) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(all(test, target_os = "linux"))]
#[path = "../../../../../test/core/minecraft/process_control.rs"]
mod tests;
