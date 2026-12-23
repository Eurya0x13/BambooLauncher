#[cfg(target_os = "android")]
mod android;
#[cfg(any(windows, target_os = "linux"))]
mod desktop;

use bamboo_core::update::{self, Update};
use gpui_kit::{Context, Div, ParentElement as _, Styled as _};

use crate::design_system::{Button, ButtonState, ButtonVariant, IconName, StatusTone, status};

use super::{
    super::widgets::{muted, row},
    AppShell,
};

#[derive(Default)]
pub(in crate::desktop) enum State {
    #[default]
    Idle,
    Checking,
    Current,
    Available(Update),
    #[cfg(target_os = "android")]
    Android(android::Phase),
    #[cfg(any(windows, target_os = "linux"))]
    Desktop(desktop::Phase),
    Failed(String),
}

impl AppShell {
    fn update_busy(&self) -> bool {
        match self.updates {
            State::Checking => true,
            #[cfg(any(windows, target_os = "linux"))]
            State::Desktop(ref phase) => phase.busy(),
            #[cfg(target_os = "android")]
            State::Android(ref phase) => phase.busy(),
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

    pub(super) fn update_stage_body(&self, cx: &Context<Self>) -> Div {
        self.update_content(super::super::widgets::column().w_full(), false, cx)
    }

    pub(super) fn update_panel(&self, cx: &Context<Self>) -> Div {
        self.update_content(self.settings_panel(cx), true, cx)
    }

    fn update_content(&self, container: Div, heading: bool, cx: &Context<Self>) -> Div {
        let feedback = match &self.updates {
            State::Idle | State::Checking => None,
            #[cfg(any(windows, target_os = "linux"))]
            State::Desktop(phase) => Some(phase.feedback(cx)),
            #[cfg(target_os = "android")]
            State::Android(phase) => Some(phase.feedback(cx)),
            State::Current => Some(status(tr!("没有可用的新版本"), StatusTone::Success, cx)),
            State::Available(update) => Some(status(
                format!("{} - {}", tr!("发现新版本"), update.version),
                StatusTone::Success,
                cx,
            )),
            State::Failed(error) => Some(status(
                format!("{} - {error}", tr!("检查更新失败")),
                StatusTone::Danger,
                cx,
            )),
        };
        let release_page = match &self.updates {
            State::Available(update) => update.page.clone(),
            #[cfg(any(windows, target_os = "linux"))]
            State::Desktop(phase) => format!("{}/tag/v{}", update::RELEASES, phase.version()),
            #[cfg(target_os = "android")]
            State::Android(phase) => format!("{}/tag/v{}", update::RELEASES, phase.version()),
            _ => update::RELEASES.to_owned(),
        };
        #[cfg(target_os = "android")]
        let download = self.android_update_button(cx);
        #[cfg(any(windows, target_os = "linux"))]
        let download = self.desktop_update_button(cx);
        #[cfg(not(any(target_os = "android", windows, target_os = "linux")))]
        let download = match &self.updates {
            State::Available(update) => update.download.clone().map(|url| {
                Button::new("download-update", tr!("下载新版本"))
                    .tile()
                    .variant(ButtonVariant::Primary)
                    .on_click(move |_, _, cx| cx.open_url(&url))
            }),
            _ => None,
        };
        let panel = container
            .children(
                heading.then(|| self.detail_section(IconName::RefreshCw, tr!("启动器更新"), cx)),
            )
            .child(muted(
                format!("Bamboo Launcher {}", update::current_version()),
                cx,
            ))
            .children(feedback);
        #[cfg(any(windows, target_os = "linux"))]
        let panel = panel.children(self.desktop_update_progress(cx));

        panel.child(
            row()
                .flex_wrap()
                .child(
                    Button::new("update-check", tr!("检查更新"))
                        .tile()
                        .variant(ButtonVariant::Outline)
                        .state(ButtonState::disabled_if(self.update_busy()))
                        .on_click(cx.listener(|view, _, _, cx| view.check_for_update(cx))),
                )
                .child(
                    Button::new("open-releases", tr!("查看发行版"))
                        .tile()
                        .variant(ButtonVariant::Outline)
                        .on_click(move |_, _, cx| cx.open_url(&release_page)),
                )
                .children(download),
        )
    }
}
