//! Adapt native update packages to the shared settings panel.
use super::{Action, AppShell, PanelState, State, Update};
#[cfg(any(windows, target_os = "linux"))]
use bamboo_core::update::desktop::{Package, Transfer};
#[cfg(target_os = "android")]
use bamboo_core::update::{AndroidPackage as Package, AndroidTransfer as Transfer};
use bamboo_ui_settings::update::Installer;
use gpui_kit::{App, Context, Window};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

pub(in crate::desktop) enum Phase {
    Downloading(Package, Transfer, Arc<AtomicU64>),
    Ready(Package),
    Installing(Package),
    #[cfg(any(windows, target_os = "linux"))]
    Cancelled(Package),
    Retry(Package, String),
}

impl Phase {
    pub(super) fn busy(&self) -> bool {
        matches!(self, Self::Downloading(..) | Self::Installing(_))
    }

    pub(super) fn version(&self) -> &str {
        match self {
            Self::Downloading(p, ..) | Self::Ready(p) | Self::Installing(p) | Self::Retry(p, _) => {
                p.version()
            }
            #[cfg(any(windows, target_os = "linux"))]
            Self::Cancelled(p) => p.version(),
        }
    }

    pub(super) fn snapshot(&self) -> PanelState<'_> {
        #[cfg(target_os = "android")]
        let installer = Installer::System;
        #[cfg(any(windows, target_os = "linux"))]
        let installer = Installer::Restart;

        match self {
            Self::Downloading(package, transfer, bytes) => PanelState::Downloading {
                version: package.version(),
                received: bytes.load(Ordering::Relaxed),
                total: package.size(),
                cancelling: transfer.cancelled(),
            },
            Self::Ready(package) => PanelState::Ready {
                version: package.version(),
                installer,
            },
            Self::Installing(_) => PanelState::Installing(installer),
            #[cfg(any(windows, target_os = "linux"))]
            Self::Cancelled(_) => PanelState::Cancelled,
            Self::Retry(_, error) => PanelState::Retry(error),
        }
    }
}

pub(super) fn available<'a>(update: &'a Update, _cx: &App) -> Option<&'a Package> {
    #[cfg(target_os = "android")]
    {
        _cx.global::<crate::android::Installer>().0?;
        update.android.as_ref()
    }
    #[cfg(any(windows, target_os = "linux"))]
    update.desktop.as_ref()
}

impl AppShell {
    pub(super) fn package_action(
        &mut self,
        action: Action,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match (action, &self.updates) {
            (Action::Cancel, State::Package(Phase::Downloading(_, transfer, _))) => {
                transfer.cancel();
                cx.notify();
            }
            (Action::Install, State::Package(Phase::Ready(package))) => {
                #[cfg(target_os = "android")]
                if let Some(install) = cx.global::<crate::android::Installer>().0 {
                    self.install_android_update(package.clone(), install, cx);
                }
                #[cfg(any(windows, target_os = "linux"))]
                self.confirm_desktop_update(package.clone(), _window, cx);
            }
            (Action::Download, state) => {
                let package = match state {
                    State::Available(update) => available(update, cx),
                    State::Package(Phase::Retry(package, _)) => Some(package),
                    #[cfg(any(windows, target_os = "linux"))]
                    State::Package(Phase::Cancelled(package)) => Some(package),
                    _ => None,
                };
                let Some(package) = package.cloned() else {
                    return;
                };

                #[cfg(target_os = "android")]
                self.download_android_update(package, cx);
                #[cfg(any(windows, target_os = "linux"))]
                self.fetch_desktop_update(package, cx);
            }
            _ => {}
        }
    }
}
