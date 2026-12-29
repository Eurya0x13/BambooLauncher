use super::{AppShell, State, package::Phase};
use crate::design_system::ButtonVariant;
use bamboo_core::update::desktop::{Package, Transfer};
use gpui_kit::{Context, Window};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};
use std::time::Duration;

impl AppShell {
    pub(in crate::desktop) fn installing_launcher(&self) -> bool {
        matches!(self.updates, State::Package(Phase::Installing(_)))
    }

    pub(super) fn fetch_desktop_update(&mut self, package: Package, cx: &mut Context<Self>) {
        let transfer = Transfer::default();
        let bytes = Arc::new(AtomicU64::new(0));
        self.updates = State::Package(Phase::Downloading(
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
                        if matches!(view.updates, State::Package(Phase::Downloading(..))) {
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
                view.updates = State::Package(match result {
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

    pub(super) fn confirm_desktop_update(
        &mut self,
        p: Package,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
            move |view, _, cx| view.apply_desktop_update(p, cx),
        );
    }

    fn apply_desktop_update(&mut self, p: Package, cx: &mut Context<Self>) {
        if !matches!(&self.updates, State::Package(Phase::Ready(ready)) if *ready == p) {
            return;
        }

        if self.game_launch.is_active()
            || self.forwarding_room()
            || self.downloads.iter().any(|d| d.in_progress())
            || !self.repairing.is_empty()
            || !self.detail.saving.is_empty()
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

        self.updates = State::Package(Phase::Installing(p.clone()));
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
                    view.updates = State::Package(Phase::Retry(package, format!("{e:#}")));
                    view.notify_error(format!("{e:#}"), cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }
}
