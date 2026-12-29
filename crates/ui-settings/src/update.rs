//! Launcher update presentation. The owner supplies a snapshot and handles every action.
use bamboo_design::design_system::{
    Button, ButtonState, ButtonVariant, IconName, StatusTone, progress, scaled_bamboo_mark, status,
    tokens::*,
};
use bamboo_ui_widgets::{Dispatch, column, muted, row};
use gpui_kit::{App, Div, FontWeight, ParentElement as _, Styled as _, div};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    CopyVersion,
    Check,
    Releases,
    Download,
    Cancel,
    Install,
}

#[derive(Clone, Copy)]
pub enum Installer {
    System,
    Restart,
}

pub enum State<'a> {
    Idle,
    Checking,
    Current,
    Available {
        version: String,
        downloadable: bool,
    },
    Failed(&'a str),
    Downloading {
        version: &'a str,
        received: u64,
        total: u64,
        cancelling: bool,
    },
    Ready {
        version: &'a str,
        installer: Installer,
    },
    Installing(Installer),
    Cancelled,
    Retry(&'a str),
}

pub struct Panel<'a> {
    pub version: &'a str,
    pub compact: bool,
    pub scale: f32,
    pub state: State<'a>,
    pub actions: Dispatch<Action>,
}

struct Presentation {
    check: ButtonState,
    feedback: Option<(String, StatusTone)>,
    fraction: Option<f32>,
    operation: Option<(Action, &'static str, ButtonState)>,
}

impl State<'_> {
    fn presentation(&self, compact: bool) -> Presentation {
        let mut view = Presentation {
            check: ButtonState::Ready,
            feedback: None,
            fraction: None,
            operation: None,
        };
        let download = (Action::Download, tr!("下载新版本"), ButtonState::Ready);

        let (text, tone) = match self {
            Self::Idle => return view,
            Self::Checking => {
                view.check = if compact {
                    ButtonState::Disabled
                } else {
                    ButtonState::Loading
                };
                return view;
            }
            Self::Current => (tr!("没有可用的新版本").to_owned(), StatusTone::Success),
            Self::Available {
                version,
                downloadable,
            } => {
                view.operation = downloadable.then_some(download);
                (
                    format!("{} - {version}", tr!("发现新版本")),
                    StatusTone::Success,
                )
            }
            Self::Failed(error) => (
                format!("{} - {error}", tr!("检查更新失败")),
                StatusTone::Danger,
            ),
            Self::Downloading {
                version,
                received,
                total,
                cancelling,
            } => {
                let n = (*received).min(*total);
                view.check = ButtonState::Disabled;
                view.operation = Some((
                    Action::Cancel,
                    tr!("取消下载"),
                    ButtonState::disabled_if(*cancelling),
                ));
                view.fraction = (*total > 0).then(|| n as f32 / *total as f32);
                let label = if *cancelling {
                    tr!("正在取消")
                } else {
                    tr!("下载启动器更新")
                };
                let text = if *total == 0 {
                    format!("{label} - {version}")
                } else {
                    format!(
                        "{label} - {version} - {:.1} / {:.1} MiB",
                        n as f64 / 1048576.,
                        *total as f64 / 1048576.
                    )
                };

                (text, StatusTone::Active)
            }
            Self::Ready { version, installer } => {
                let (label, message) = match installer {
                    Installer::System => (
                        tr!("安装更新"),
                        format!("{} · {version}", tr!("更新包已下载，安装前将核对签名。")),
                    ),
                    Installer::Restart => (
                        tr!("安装并重启"),
                        tr_format!("{} 已通过 SHA-256 校验", version),
                    ),
                };
                view.operation = Some((Action::Install, label, ButtonState::Ready));

                (message, StatusTone::Success)
            }
            Self::Installing(installer) => {
                view.check = ButtonState::Disabled;
                let message = match installer {
                    Installer::System => tr!("正在准备系统安装"),
                    Installer::Restart => tr!("正在安装并等待新版窗口就绪"),
                };

                (message.to_owned(), StatusTone::Active)
            }
            Self::Cancelled => {
                view.operation = Some(download);
                (tr!("已取消下载").to_owned(), StatusTone::Neutral)
            }
            Self::Retry(error) => {
                view.operation = Some(download);
                ((*error).to_owned(), StatusTone::Danger)
            }
        };
        view.feedback = Some((text, tone));
        view
    }
}

impl Panel<'_> {
    pub fn render(self, panel: Div, cx: &App) -> Div {
        let view = self.state.presentation(self.compact);
        let name = column()
            .min_w_0()
            .flex_1()
            .gap(ui_length(SPACE_S1))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(ui_length(TEXT_H2.size))
                    .line_height(ui_length(TEXT_H2.line_height))
                    .child("Bamboo Launcher"),
            )
            .child(TEXT_DETAIL.apply(muted(format!("v{}", self.version), cx)));
        let copy = Button::icon_only("copy-launcher-version", tr!("复制版本号"), IconName::Copy)
            .variant(ButtonVariant::Ghost)
            .on_click(self.actions.click(Action::CopyVersion));
        let scale = if self.compact { 1.5 } else { 2. };
        let identity = row()
            .w_full()
            .gap(ui_length(SPACE_S4))
            .child(scaled_bamboo_mark(cx, scale * self.scale))
            .child(name)
            .child(copy);
        let check = Button::labeled_icon("update-check", tr!("检查更新"), IconName::RefreshCw)
            .variant(ButtonVariant::Primary)
            .tile()
            .state(view.check)
            .on_click(self.actions.click(Action::Check));
        let releases =
            Button::labeled_icon("open-releases", tr!("查看发行版"), IconName::ArrowUpRight)
                .variant(ButtonVariant::Ghost)
                .tile()
                .on_click(self.actions.click(Action::Releases));
        let operation = view.operation.map(|(action, label, state)| {
            let (id, variant) = if action == Action::Cancel {
                ("cancel-launcher-update", ButtonVariant::Outline)
            } else {
                ("download-update", ButtonVariant::Primary)
            };
            Button::new(id, label)
                .tile()
                .variant(variant)
                .state(state)
                .on_click(self.actions.click(action))
        });

        panel
            .gap(ui_length(SPACE_S4))
            .child(identity)
            .children(view.feedback.map(|(text, tone)| status(text, tone, cx)))
            .children(view.fraction.map(|fraction| {
                progress(
                    "launcher-update-progress",
                    tr!("下载启动器更新"),
                    fraction,
                    cx,
                )
            }))
            .child(
                row()
                    .flex_wrap()
                    .child(check)
                    .child(releases)
                    .children(operation),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installer_controls_ready_and_busy_messages() {
        for (installer, label, busy) in [
            (Installer::System, tr!("安装更新"), tr!("正在准备系统安装")),
            (
                Installer::Restart,
                tr!("安装并重启"),
                tr!("正在安装并等待新版窗口就绪"),
            ),
        ] {
            let ready = State::Ready {
                version: "1.2",
                installer,
            }
            .presentation(false);
            assert!(matches!(
                ready.operation,
                Some((Action::Install, title, ButtonState::Ready)) if title == label
            ));
            assert!(ready.feedback.unwrap().0.contains("1.2"));

            let active = State::Installing(installer).presentation(true);
            assert!(active.check == ButtonState::Disabled);
            assert!(active.operation.is_none());
            assert_eq!(active.feedback.unwrap().0, busy);
        }
    }

    #[test]
    fn download_progress_handles_missing_and_stale_totals() {
        for (total, fraction) in [(0, None), (4, Some(1.0)), (20, Some(0.5))] {
            for cancelling in [false, true] {
                let view = State::Downloading {
                    version: "1.2",
                    received: 10,
                    total,
                    cancelling,
                }
                .presentation(false);
                assert_eq!(view.fraction, fraction);
                assert!(view.check == ButtonState::Disabled);
                let expected = ButtonState::disabled_if(cancelling);
                assert!(matches!(
                    view.operation,
                    Some((Action::Cancel, _, state)) if state == expected
                ));
            }
        }
    }

    #[test]
    fn retry_and_download_require_an_actionable_release() {
        let unavailable = State::Available {
            version: "1.2".into(),
            downloadable: false,
        };
        assert!(unavailable.presentation(false).operation.is_none());
        for state in [
            State::Available {
                version: "1.2".into(),
                downloadable: true,
            },
            State::Retry("failure"),
            State::Cancelled,
        ] {
            let view = state.presentation(true);
            assert!(view.check == ButtonState::Ready);
            assert!(matches!(
                view.operation,
                Some((Action::Download, _, ButtonState::Ready))
            ));
        }
        assert!(State::Checking.presentation(false).check == ButtonState::Loading);
        assert!(State::Checking.presentation(true).check == ButtonState::Disabled);
    }
}
