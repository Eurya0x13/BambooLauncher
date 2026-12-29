//! Local development shell only. The task drops with its owning window.
use super::{AppShell, Context, Task, Window};
use crate::design_system::dev::Watcher;
use std::{path::PathBuf, time::Duration};

#[cfg(target_os = "android")]
fn path() -> Option<PathBuf> {
    crate::minecraft::private_data_dir()
        .ok()
        .map(|dir| dir.join("bamboo-dev/tokens.toml"))
}

#[cfg(not(target_os = "android"))]
fn path() -> Option<PathBuf> {
    std::env::var_os("BAMBOO_DEV_TOKENS")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

pub(super) fn watch(window: &mut Window, cx: &mut Context<AppShell>) -> Option<Task<()>> {
    let path = path()?;
    log::info!("Watching design tokens at {}", path.display());
    let mut watcher = Watcher::new(path);
    Some(cx.spawn_in(window, async move |view, cx| {
        let mut last_error = None;
        loop {
            let (next, change) = cx
                .background_executor()
                .spawn(async move {
                    let change = watcher.poll();
                    (watcher, change)
                })
                .await;
            watcher = next;
            match change {
                Ok(Some(snapshot)) => {
                    if view
                        .update_in(cx, |view, window, cx| {
                            snapshot.install();
                            view.apply_theme(window, cx);
                            cx.notify();
                            window.refresh();
                        })
                        .is_err()
                    {
                        break;
                    }
                    last_error = None;
                    log::info!("Reloaded design tokens");
                }
                Ok(None) => {}
                Err(error) => {
                    let message = format!("{error:#}");
                    if last_error.as_ref() != Some(&message) {
                        log::warn!("Keeping the previous design tokens: {message}");
                        last_error = Some(message);
                    }
                }
            }
            cx.background_executor()
                .timer(Duration::from_millis(350))
                .await;
        }
    }))
}
