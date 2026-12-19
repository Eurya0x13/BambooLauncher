use super::{AppShell, Button, ButtonVariant, State, StatusTone, status};
use crate::design_system::{ButtonState, progress};
use bamboo_core::update::desktop::{Package, Transfer};
use gpui_kit::{App, Context, Div, Window};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};
use std::time::Duration;

pub(in crate::desktop) enum Phase {
    Downloading(Package, Transfer, Arc<AtomicU64>),
    Ready(Package),
    Installing(Package),
    Cancelled(Package),
    Retry(Package, String),
}

impl Phase {
    pub(super) fn busy(&self) -> bool {
        matches!(self, Self::Downloading(..) | Self::Installing(_))
    }

    pub(super) fn version(&self) -> &str {
        match self {
            Self::Downloading(p, ..)
            | Self::Ready(p)
            | Self::Installing(p)
            | Self::Cancelled(p)
            | Self::Retry(p, _) => p.version(),
        }
    }

    pub(super) fn feedback(&self, cx: &App) -> Div {
        match self {
            Self::Downloading(p, t, bytes) => {
                let n = bytes.load(Ordering::Relaxed).min(p.size());
                let label = if t.cancelled() {
                    tr!("正在取消")
                } else {
                    tr!("下载启动器更新")
                };

                status(
                    format!(
                        "{} - {} - {:.1} / {:.1} MiB",
                        label,
                        p.version(),
                        n as f64 / 1048576.,
                        p.size() as f64 / 1048576.
                    ),
                    StatusTone::Active,
                    cx,
                )
            }
            Self::Ready(p) => status(
                tr_format!("{} 已通过 SHA-256 校验", p.version()),
                StatusTone::Success,
                cx,
            ),
            Self::Installing(_) => {
                status(tr!("正在安装并等待新版窗口就绪"), StatusTone::Active, cx)
            }
            Self::Cancelled(_) => status(tr!("已取消下载"), StatusTone::Neutral, cx),
            Self::Retry(_, e) => status(e.clone(), StatusTone::Danger, cx),
        }
    }
}

impl AppShell {
    pub(in crate::desktop) fn installing_launcher(&self) -> bool {
        matches!(self.updates, State::Desktop(Phase::Installing(_)))
    }

    pub(super) fn desktop_update_progress(&self, cx: &App) -> Option<impl gpui_kit::IntoElement> {
        let State::Desktop(Phase::Downloading(package, _, bytes)) = &self.updates else {
            return None;
        };

        Some(progress(
            "desktop-update-progress",
            tr!("下载启动器更新"),
            bytes.load(Ordering::Relaxed) as f32 / package.size() as f32,
            cx,
        ))
    }

    pub(super) fn desktop_update_button(&self, cx: &Context<Self>) -> Option<Button> {
        let (package, ready) = match &self.updates {
            State::Available(update) => (update.desktop.clone()?, false),
            State::Desktop(Phase::Downloading(_, transfer, _)) => {
                let t = transfer.clone();
                return Some(
                    Button::new("cancel-launcher-update", tr!("取消下载"))
                        .tile()
                        .variant(ButtonVariant::Outline)
                        .state(ButtonState::disabled_if(t.cancelled()))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            t.cancel();
                            cx.notify();
                        })),
                );
            }
            State::Desktop(Phase::Ready(p)) => (p.clone(), true),
            State::Desktop(Phase::Cancelled(p) | Phase::Retry(p, _)) => (p.clone(), false),
            _ => return None,
        };

        let label = if ready {
            tr!("安装并重启")
        } else {
            tr!("下载新版本")
        };

        Some(
            Button::new("download-update", label)
                .tile()
                .variant(ButtonVariant::Primary)
                .on_click(cx.listener(move |view, _, window, cx| {
                    if view.update_busy() {
                        return;
                    }

                    if ready {
                        view.confirm_desktop_update(package.clone(), window, cx);
                    } else {
                        view.fetch_desktop_update(package.clone(), cx);
                    }
                })),
        )
    }

    fn fetch_desktop_update(&mut self, package: Package, cx: &mut Context<Self>) {
        let transfer = Transfer::default();
        let bytes = Arc::new(AtomicU64::new(0));
        self.updates = State::Desktop(Phase::Downloading(
            package.clone(),
            transfer.clone(),
            bytes.clone(),
        ));
        let job = cx.background_executor().spawn(async move {
            let result = package.fetch(&transfer, |n| bytes.store(n, Ordering::Relaxed));
            (package, transfer.cancelled(), result)
        });
        cx.spawn(async move |view, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(250))
                    .await;

                if !view
                    .update(cx, |view, cx| {
                        if matches!(view.updates, State::Desktop(Phase::Downloading(..))) {
                            cx.notify();
                            true
                        } else {
                            false
                        }
                    })
                    .unwrap_or(false)
                {
                    break;
                }
            }
        })
        .detach();
        cx.spawn(async move |view, cx| {
            let (package, cancelled, result) = job.await;
            let _ = view.update(cx, |view, cx| {
                view.updates = State::Desktop(match result {
                    Ok(()) => Phase::Ready(package),
                    Err(_) if cancelled => Phase::Cancelled(package),
                    Err(e) => Phase::Retry(package, format!("{e:#}")),
                });
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn confirm_desktop_update(&mut self, p: Package, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(path) = std::env::current_exe() else {
            self.notify_error(tr!("无法定位启动器文件"), cx);
            return;
        };

        self.confirm(
            tr!("安装并重启"),
            tr_format!("将启动器更新到 {}，保留实例和设置。", p.version()),
            vec![
                path.display().to_string(),
                tr!("新版窗口启动失败时会恢复当前版本。").into(),
            ],
            tr!("安装并重启"),
            ButtonVariant::Primary,
            window,
            cx,
            move |view, window, cx| view.apply_desktop_update(p, window, cx),
        );
    }

    fn apply_desktop_update(&mut self, p: Package, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(&self.updates, State::Desktop(Phase::Ready(ready)) if *ready == p) {
            return;
        }

        if self.game_launch.is_active()
            || self.forwarding_room()
            || self.downloads.iter().any(|d| d.in_progress())
            || !self.repairing.is_empty()
            || self.instance_export.is_some()
            || self.archive_exporting
            || self.pack_update.is_some()
        {
            self.notify_warning(
                tr!("请先退出游戏和联机房间，等下载及维护任务结束后再安装。"),
                cx,
            );
            return;
        }

        self.updates = State::Desktop(Phase::Installing(p.clone()));
        let owner = cx.weak_entity();
        window.on_window_should_close(cx, move |_, cx| {
            owner
                .upgrade()
                .is_none_or(|v| !v.read(cx).installing_launcher())
        });
        cx.notify();
        cx.spawn(async move |view, cx| {
            let (package, result) = cx
                .background_executor()
                .spawn(async move {
                    let result = p.install();
                    (p, result)
                })
                .await;
            let _ = view.update(cx, |view, cx| match result {
                Ok(()) => cx.quit(),
                Err(e) => {
                    view.updates = State::Desktop(Phase::Retry(package, format!("{e:#}")));
                    view.notify_error(format!("{e:#}"), cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }
}
