use std::time::{Duration, Instant};

use gpui_kit::{AppContext as _, Context, Entity, IntoElement, Render, WeakEntity, Window, div};

use super::{AppShell, DownloadState, Route};
use crate::design_system::{palette, tokens::TEXT_BODY};
use crate::desktop::{app_shell::Workspace, home::Sidebar};
use gpui_kit::{InteractiveElement as _, ParentElement as _, Pixels, Point, Styled as _};

// The queue is also used by persistence, launch guards and the native tray.
// Keep one canonical job per ticket, and one timer for all running transfers.
pub(in crate::desktop) struct DownloadMonitor {
    shell: WeakEntity<AppShell>,
    watching: bool,
    pub(in crate::desktop) sidebar: Option<(Sidebar, f32, Point<Pixels>)>,
    pub(in crate::desktop) page: Option<Workspace>,
}

impl DownloadMonitor {
    pub(in crate::desktop) fn new(cx: &mut Context<AppShell>) -> Entity<Self> {
        let shell = cx.entity();
        cx.new(|cx| {
            cx.observe(&shell, |_, _, cx| cx.notify()).detach();
            Self {
                shell: shell.downgrade(),
                watching: false,
                sidebar: None,
                page: None,
            }
        })
    }

    pub(super) fn watch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.watching, true) {
            return;
        }
        cx.spawn_in(window, async move |monitor, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(160))
                    .await;
                let active = monitor.update_in(cx, |monitor, window, cx| monitor.poll(window, cx));
                if !matches!(active, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    fn poll(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let mut changed = false;
        let Ok(done) = self.shell.update(cx, |shell, shell_cx| {
            #[cfg(target_os = "android")]
            shell.notification_action(shell_cx);

            let mut done = Vec::new();
            for download in &mut shell.downloads {
                let DownloadState::Running {
                    job,
                    paused,
                    cancelling,
                } = &download.state
                else {
                    continue;
                };

                let progress = job.progress();
                let rate = download.rate.current();
                if *paused || *cancelling {
                    download.rate = Default::default();
                } else {
                    download.rate.observe(&progress, Instant::now());
                }
                // Cached instance cards and mod summaries show the stage, not byte progress.
                if progress.stage != download.progress.stage
                    && matches!(shell.route, Route::Instances | Route::Detail(_))
                {
                    shell_cx.notify();
                }

                if progress != download.progress || rate != download.rate.current() {
                    download.progress = progress;
                    changed = true;
                }

                if let Some(result) = job.result() {
                    download.progress = job.progress();
                    done.push((download.id, result));
                }
            }
            done
        }) else {
            return false;
        };

        if changed {
            cx.notify();
        }
        for (id, result) in done {
            let _ = self.shell.update(cx, |shell, cx| {
                if let Some(index) = shell
                    .downloads
                    .iter()
                    .position(|item| item.id == id && item.in_progress())
                {
                    shell.finish_download(index, result, window, cx);
                }
                #[cfg(target_os = "android")]
                shell.publish_downloads(cx);
            });
        }
        self.watching = self.shell.upgrade().is_some_and(|shell| {
            shell
                .read(cx)
                .downloads
                .iter()
                .any(|item| item.in_progress())
        });
        self.watching
    }
}

impl Render for DownloadMonitor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.page.is_none() && self.sidebar.is_none() {
            return div();
        }
        self.shell
            .update(cx, |shell, cx| {
                let sidebar = self.sidebar.map(|(bar, height, origin)| {
                    TEXT_BODY.apply(
                        div()
                            .absolute()
                            .left(origin.x)
                            .top(origin.y)
                            .text_color(palette(cx).text)
                            .child(shell.sidebar(bar, height, window, cx)),
                    )
                });
                let page = self.page.and_then(|frame| match shell.route {
                    Route::Download(id) => {
                        let page = shell.download_page(id, frame.chrome, window, cx);
                        Some(frame.scaffold(page, cx))
                    }
                    Route::Detail(id) => {
                        let instance = shell.library.instance(id)?;
                        let wings = shell.detail_wings(frame.chrome);
                        let side = shell.detail_column(instance, wings, frame.chrome, window, cx);
                        let column = div()
                            .relative()
                            .size_full()
                            .on_key_down(cx.listener(AppShell::page_back_key))
                            .child(side);
                        Some(frame.wrap(column, cx))
                    }
                    _ => None,
                });
                div()
                    .relative()
                    .size_full()
                    .children(sidebar)
                    .children(page)
            })
            .unwrap_or_else(|_| div())
    }
}
