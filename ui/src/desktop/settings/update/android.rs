use std::{
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use bamboo_core::update::{AndroidPackage, AndroidTransfer};
use gpui_kit::Context;

use super::{AppShell, State, package::Phase};
use crate::android::InstallUpdate;

impl AppShell {
    pub(super) fn download_android_update(
        &mut self,
        package: AndroidPackage,
        cx: &mut Context<Self>,
    ) {
        let bytes = Arc::new(AtomicU64::new(0));
        let transfer = AndroidTransfer::default();
        self.updates = State::Package(Phase::Downloading(
            package.clone(),
            transfer.clone(),
            bytes.clone(),
        ));
        let observed = bytes.clone();
        cx.spawn(async move |view, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(250))
                    .await;

                if !view
                    .update(cx, |view, cx| {
                        if matches!(
                            &view.updates,
                            State::Package(Phase::Downloading(_, _, current))
                                if Arc::ptr_eq(current, &observed)
                        ) {
                            cx.notify();
                            return true;
                        }

                        false
                    })
                    .unwrap_or(false)
                {
                    break;
                }
            }
        })
        .detach();
        cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let result = package.download(&transfer, |n| bytes.store(n, Ordering::Relaxed));
                    (package, transfer.cancelled(), result)
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                view.updates = match result {
                    (_, true, _) => State::Idle,
                    (p, _, Ok(())) => State::Package(Phase::Ready(p)),
                    (p, _, Err(_)) => State::Package(Phase::Retry(
                        p,
                        tr!("下载或校验更新包失败，请重试。").into(),
                    )),
                };
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn install_android_update(
        &mut self,
        package: AndroidPackage,
        install: InstallUpdate,
        cx: &mut Context<Self>,
    ) {
        if !matches!(&self.updates, State::Package(Phase::Ready(p)) if *p == package) {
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

        self.updates = State::Package(Phase::Installing(package.clone()));
        cx.spawn(async move |view, cx| {
            let (package, result) = cx
                .background_executor()
                .spawn(async move {
                    let result = install(&package);
                    (package, result)
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                view.updates = State::Package(Phase::Ready(package));

                if let Err(message) = result {
                    view.notify_warning(message, cx);
                }

                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}
