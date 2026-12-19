use std::{
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use crate::design_system::ButtonState;
use bamboo_core::update::{AndroidPackage, AndroidTransfer};
use gpui_kit::{App, Context, Div};

use super::{AppShell, Button, ButtonVariant, State, StatusTone, status};
use crate::android::{InstallUpdate, Installer};

pub(in crate::desktop) enum Phase {
    Retry(AndroidPackage, String),
    Downloading(AndroidPackage, AndroidTransfer, Arc<AtomicU64>),
    Ready(AndroidPackage),
    Installing(AndroidPackage),
}

impl Phase {
    pub(super) fn busy(&self) -> bool {
        matches!(self, Self::Downloading(..) | Self::Installing(_))
    }

    pub(super) fn version(&self) -> &str {
        match self {
            Self::Downloading(p, ..) | Self::Retry(p, _) | Self::Ready(p) | Self::Installing(p) => {
                p.version()
            }
        }
    }

    pub(super) fn feedback(&self, cx: &App) -> Div {
        match self {
            Self::Retry(_, error) => status(error.clone(), StatusTone::Danger, cx),
            Self::Downloading(package, _, bytes) => {
                let pct = (bytes.load(Ordering::Relaxed) * 100 / package.size()).min(100);

                status(
                    format!(
                        "{} · {} · {pct}%",
                        tr!("下载并校验更新包"),
                        package.version()
                    ),
                    StatusTone::Active,
                    cx,
                )
            }
            Self::Ready(p) => status(
                format!(
                    "{} · {}",
                    tr!("更新包已下载，安装前将核对签名。"),
                    p.version()
                ),
                StatusTone::Success,
                cx,
            ),
            Self::Installing(_) => status(tr!("正在准备系统安装"), StatusTone::Active, cx),
        }
    }
}

impl AppShell {
    pub(super) fn android_update_button(&self, cx: &Context<Self>) -> Option<Button> {
        let install = cx.global::<Installer>().0?;
        let (package, ready) = match &self.updates {
            State::Available(update) => (update.android.clone()?, false),
            State::Android(Phase::Retry(package, _)) => (package.clone(), false),
            State::Android(Phase::Downloading(_, transfer, _)) => {
                let transfer = transfer.clone();
                return Some(
                    Button::new("cancel-android-update", tr!("取消下载"))
                        .tile()
                        .variant(ButtonVariant::Outline)
                        .state(ButtonState::disabled_if(transfer.cancelled()))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            transfer.cancel();
                            cx.notify();
                        })),
                );
            }
            State::Android(Phase::Ready(package)) => (package.clone(), true),
            _ => return None,
        };

        let label = if ready {
            tr!("安装更新")
        } else {
            tr!("下载新版本")
        };

        Some(
            Button::new("download-update", label)
                .tile()
                .variant(ButtonVariant::Primary)
                .on_click(cx.listener(move |view, _, _, cx| {
                    if !view.update_busy() {
                        if ready {
                            view.install_android_update(package.clone(), install, cx);
                        } else {
                            view.download_android_update(package.clone(), cx);
                        }
                    }
                })),
        )
    }

    fn download_android_update(&mut self, package: AndroidPackage, cx: &mut Context<Self>) {
        let bytes = Arc::new(AtomicU64::new(0));
        let transfer = AndroidTransfer::default();
        self.updates = State::Android(Phase::Downloading(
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
                            State::Android(Phase::Downloading(_, _, current))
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
                    (p, _, Ok(())) => State::Android(Phase::Ready(p)),
                    (p, _, Err(_)) => State::Android(Phase::Retry(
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

    fn install_android_update(
        &mut self,
        package: AndroidPackage,
        install: InstallUpdate,
        cx: &mut Context<Self>,
    ) {
        if !matches!(&self.updates, State::Android(Phase::Ready(p)) if *p == package) {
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

        self.updates = State::Android(Phase::Installing(package.clone()));
        cx.spawn(async move |view, cx| {
            let (package, result) = cx
                .background_executor()
                .spawn(async move {
                    let result = install(&package);
                    (package, result)
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                view.updates = State::Android(Phase::Ready(package));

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
