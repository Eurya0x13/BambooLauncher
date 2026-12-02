use bamboo_core::update::{self, Update};
use gpui_kit::{Context, Div, ParentElement as _, Styled as _, div};

use crate::design_system::{Button, ButtonState, ButtonVariant, StatusTone, status, tokens::*};

use super::{
    super::widgets::{muted, panel_on, row},
    AppShell,
};

#[derive(Default)]
pub(in crate::desktop) enum State {
    #[default]
    Idle,
    Checking,
    Current,
    Available(Update),
    Failed(String),
}

impl AppShell {
    fn check_for_update(&mut self, cx: &mut Context<Self>) {
        if matches!(self.updates, State::Checking) {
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
        let feedback = match &self.updates {
            State::Idle => None,
            State::Checking => Some(status(tr!("正在检查启动器更新"), StatusTone::Active, cx)),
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
            _ => update::RELEASES.to_owned(),
        };
        let download = match &self.updates {
            State::Available(update) => update.download.clone(),
            _ => None,
        };
        panel_on(self.appearance.workspace_surface(cx), cx)
            .w_full()
            .child(TEXT_H3.apply(div().child(tr!("启动器更新"))))
            .child(muted(
                format!("Bamboo Launcher {}", update::current_version()),
                cx,
            ))
            .children(feedback)
            .child(
                row()
                    .flex_wrap()
                    .child(
                        Button::new("update-check", tr!("检查更新"))
                            .tile()
                            .variant(ButtonVariant::Outline)
                            .state(ButtonState::disabled_if(matches!(
                                self.updates,
                                State::Checking
                            )))
                            .on_click(cx.listener(|view, _, _, cx| view.check_for_update(cx))),
                    )
                    .child(
                        Button::new("open-releases", tr!("查看发行版"))
                            .tile()
                            .variant(ButtonVariant::Outline)
                            .on_click(move |_, _, cx| cx.open_url(&release_page)),
                    )
                    .children(download.map(|url| {
                        Button::new("download-update", tr!("下载新版本"))
                            .tile()
                            .variant(ButtonVariant::Primary)
                            .on_click(move |_, _, cx| cx.open_url(&url))
                    })),
            )
    }
}
