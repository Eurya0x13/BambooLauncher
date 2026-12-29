#[cfg(target_os = "android")]
mod android;
#[cfg(any(windows, target_os = "linux"))]
mod desktop;
#[cfg(any(windows, target_os = "linux", target_os = "android"))]
mod package;

use super::AppShell;
use bamboo_core::update::{self, Update};
use bamboo_ui_settings::update::{Action, Panel, State as PanelState};
use bamboo_ui_widgets::Dispatch;
use gpui_kit::{ClipboardItem, Context, Div, Window};

#[derive(Default)]
pub(in crate::desktop) enum State {
    #[default]
    Idle,
    Checking,
    Current,
    Available(Update),
    #[cfg(any(windows, target_os = "linux", target_os = "android"))]
    Package(package::Phase),
    Failed(String),
}

impl AppShell {
    fn update_busy(&self) -> bool {
        match self.updates {
            State::Checking => true,
            #[cfg(any(windows, target_os = "linux", target_os = "android"))]
            State::Package(ref phase) => phase.busy(),
            _ => false,
        }
    }

    fn check_for_update(&mut self, cx: &mut Context<Self>) {
        if self.update_busy() {
            return;
        }

        self.updates = State::Checking;
        cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async { update::check() })
                .await;
            let _ = view.update(cx, |view, cx| {
                view.updates = match result {
                    Ok(Some(release)) => State::Available(release),
                    Ok(None) => State::Current,
                    Err(error) => State::Failed(format!("{error:#}")),
                };
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn update_panel(&self, cx: &Context<Self>) -> Div {
        let state = match &self.updates {
            State::Idle => PanelState::Idle,
            State::Checking => PanelState::Checking,
            State::Current => PanelState::Current,
            State::Available(update) => {
                #[cfg(any(windows, target_os = "linux", target_os = "android"))]
                let downloadable = package::available(update, cx).is_some();
                #[cfg(not(any(windows, target_os = "linux", target_os = "android")))]
                let downloadable = update.download.is_some();

                PanelState::Available {
                    version: update.version.to_string(),
                    downloadable,
                }
            }
            #[cfg(any(windows, target_os = "linux", target_os = "android"))]
            State::Package(phase) => phase.snapshot(),
            State::Failed(error) => PanelState::Failed(error),
        };

        Panel {
            version: update::current_version(),
            compact: self.appearance.compact,
            scale: self.appearance.ui_scale(),
            state,
            actions: Dispatch::new(cx, Self::update_action),
        }
        .render(self.settings_panel(cx), cx)
    }

    fn update_action(&mut self, action: Action, _window: &mut Window, cx: &mut Context<Self>) {
        match action {
            Action::CopyVersion => {
                cx.write_to_clipboard(ClipboardItem::new_string(
                    update::current_version().to_owned(),
                ));
                self.notify_success(tr!("已复制"), cx);
            }
            Action::Check => self.check_for_update(cx),
            Action::Releases => match &self.updates {
                State::Available(update) => cx.open_url(&update.page),
                #[cfg(any(windows, target_os = "linux", target_os = "android"))]
                State::Package(phase) => {
                    cx.open_url(&format!("{}/tag/v{}", update::RELEASES, phase.version()));
                }
                _ => cx.open_url(update::RELEASES),
            },
            Action::Download | Action::Cancel | Action::Install => {
                #[cfg(any(windows, target_os = "linux", target_os = "android"))]
                self.package_action(action, _window, cx);
                #[cfg(not(any(windows, target_os = "linux", target_os = "android")))]
                if action == Action::Download
                    && let State::Available(update) = &self.updates
                    && let Some(url) = &update.download
                {
                    cx.open_url(url);
                }
            }
        }
    }
}
