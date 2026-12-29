use std::{
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

use bamboo_ui_accounts::SessionState;
use gpui_kit::{
    AnyElement, ClipboardItem, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    Role, StatefulInteractiveElement as _, Styled as _, Window, div,
};
use uuid::Uuid;

use crate::{
    design_system::{
        Button, ButtonVariant, Continuous as _, Curve, FormDialog, StatusTone, palette, status,
        tokens::*,
    },
    minecraft::account::{microsoft, store},
};

use super::{
    super::widgets::{column, muted, row},
    AccountEditor, AppShell, appearance,
};

pub(super) enum MicrosoftLogin {
    Idle,
    Running {
        id: Arc<()>,
        _cancel: mpsc::Sender<()>,
        progress: Option<microsoft::SignInProgress>,
        open_at: Option<Instant>,
    },
    Failed(String),
    Complete {
        uuid: Uuid,
        name: String,
    },
}

impl MicrosoftLogin {
    // A manual open also consumes the pending automatic launch.
    pub(super) fn browser_uri(&mut self, timer: Option<Instant>) -> Option<&str> {
        let Self::Running {
            progress: Some(microsoft::SignInProgress::AwaitingAuthorization(verification)),
            open_at,
            ..
        } = self
        else {
            return None;
        };

        if let Some(now) = timer
            && now < (*open_at)?
        {
            return None;
        }

        *open_at = None;
        Some(&verification.uri)
    }
}

enum SignInEvent {
    Progress(microsoft::SignInProgress),
    Finished(anyhow::Result<microsoft::Account>),
}

impl AppShell {
    pub(super) fn start_microsoft_login(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.accounts.editor.as_mut() else {
            return;
        };

        if matches!(editor.microsoft, MicrosoftLogin::Running { .. }) {
            return;
        }

        let id = Arc::new(());
        let (cancel, cancelled) = mpsc::channel();
        let (send, events) = mpsc::channel();
        let worker = std::thread::Builder::new()
            .name("bamboo-microsoft-sign-in".into())
            .spawn(move || {
                let account = microsoft::sign_in(&cancelled, |progress| {
                    send.send(SignInEvent::Progress(progress))
                        .map_err(|_| anyhow::anyhow!(tr!("已取消微软登录。")))
                });
                let _ = send.send(SignInEvent::Finished(account));
            });

        if worker.is_err() {
            editor.microsoft = MicrosoftLogin::Failed(tr!("无法启动微软登录任务。").into());
            editor.microsoft_action.focus(window, cx);
            cx.notify();
            return;
        }

        editor.microsoft = MicrosoftLogin::Running {
            id: id.clone(),
            _cancel: cancel,
            progress: None,
            open_at: None,
        };
        editor.focus.focus(window, cx);
        cx.notify();
        cx.spawn_in(window, async move |view, cx| {
            loop {
                let event = match events.try_recv() {
                    Ok(event) => Some(event),
                    Err(mpsc::TryRecvError::Empty) => None,
                    Err(mpsc::TryRecvError::Disconnected) => Some(SignInEvent::Finished(Err(
                        anyhow::anyhow!(tr!("无法启动微软登录任务。")),
                    ))),
                };
                let active = view
                    .update_in(cx, |view, window, cx| {
                        let Some(editor) = view.accounts.editor.as_mut() else {
                            return false;
                        };

                        let MicrosoftLogin::Running {
                            id: current,
                            progress,
                            open_at,
                            ..
                        } = &mut editor.microsoft
                        else {
                            return false;
                        };

                        if !Arc::ptr_eq(current, &id) {
                            return false;
                        }

                        match event {
                            None => {
                                if let Some(uri) =
                                    editor.microsoft.browser_uri(Some(Instant::now()))
                                {
                                    cx.open_url(uri);
                                    cx.notify();
                                }

                                return true;
                            }
                            Some(SignInEvent::Progress(stage)) => {
                                match &stage {
                                    microsoft::SignInProgress::AwaitingAuthorization(
                                        verification,
                                    ) => {
                                        editor.microsoft_action.focus(window, cx);

                                        if progress.is_none() {
                                            cx.write_to_clipboard(ClipboardItem::new_string(
                                                verification.code.clone(),
                                            ));
                                            *open_at =
                                                Some(Instant::now() + Duration::from_secs(2));
                                        }
                                    }
                                    _ => {
                                        *open_at = None;
                                        editor.focus.focus(window, cx);
                                    }
                                }

                                *progress = Some(stage);
                            }
                            Some(SignInEvent::Finished(result)) => {
                                let result = result.and_then(|profile| {
                                    let uuid = profile.uuid;
                                    let name = profile.name.clone();
                                    anyhow::ensure!(
                                        editor.reauth.is_none_or(|expected| expected == uuid),
                                        tr!("请选择要重新登录的 Microsoft 账户。")
                                    );
                                    let (saved, ()) = store::update_accounts(|accounts| {
                                        accounts.set_microsoft(profile)
                                    })?;

                                    Ok((saved, uuid, name))
                                });

                                match result {
                                    Ok((saved, uuid, name)) => {
                                        appearance::invalidate(uuid, cx);
                                        editor.microsoft = MicrosoftLogin::Complete { uuid, name };
                                        editor.microsoft_action.focus(window, cx);
                                        view.restore_accounts(saved, cx);

                                        if let Some(account) = view
                                            .library
                                            .accounts
                                            .iter()
                                            .find(|account| account.uuid == uuid)
                                        {
                                            view.accounts
                                                .sessions
                                                .insert(account.id, SessionState::Ready);
                                        }
                                    }
                                    Err(error) => {
                                        editor.microsoft =
                                            MicrosoftLogin::Failed(format!("{error:#}"));
                                        editor.microsoft_action.focus(window, cx);
                                        cx.notify();
                                    }
                                }

                                return false;
                            }
                        }

                        cx.notify();
                        true
                    })
                    .unwrap_or(false);

                if !active {
                    break;
                }

                cx.background_executor()
                    .timer(Duration::from_millis(150))
                    .await;
            }
        })
        .detach();
    }

    pub(super) fn microsoft_form(&self, editor: &AccountEditor, cx: &Context<Self>) -> AnyElement {
        use microsoft::SignInProgress;

        let body = column().gap(SPACE_S4);
        let primary = |id, label| {
            Button::new(id, label)
                .tile()
                .variant(ButtonVariant::Primary)
                .track_focus(&editor.microsoft_action)
        };
        let activity = |label| FormDialog::loading_row("microsoft-login-progress", label, cx);

        let waiting =
            |label| FormDialog::waiting("microsoft-login-progress", label, cx).into_any_element();

        match &editor.microsoft {
            MicrosoftLogin::Idle | MicrosoftLogin::Running { progress: None, .. } => {
                waiting(tr!("正在请求微软登录码…"))
            }
            MicrosoftLogin::Running {
                progress: Some(SignInProgress::CheckingXbox),
                ..
            } => waiting(tr!("微软授权已完成，正在连接 Xbox 服务…")),
            MicrosoftLogin::Running {
                progress: Some(SignInProgress::CheckingMinecraft),
                ..
            } => waiting(tr!("正在核验 Minecraft Java 版账户…")),
            MicrosoftLogin::Running {
                progress: Some(SignInProgress::AwaitingAuthorization(verification)),
                open_at,
                ..
            } => {
                let colors = palette(cx);
                let code = verification.code.clone();
                let copy_uri = verification.uri.clone();

                body.child(
                    column()
                        .gap(SPACE_S1)
                        .child(activity(tr!("正在等待微软授权…")))
                        .child(muted(
                            if open_at.is_some() {
                                tr!("登录码已复制到剪贴板，2 秒后打开浏览器。")
                            } else {
                                tr!("在微软页面输入下方登录码，完成授权后返回 Bamboo Launcher。")
                            },
                            cx,
                        )),
                )
                .child(
                    row()
                        .flex_wrap()
                        .justify_between()
                        .p(SPACE_S2)
                        .bg(colors.surface_selected)
                        .g2(Curve::Control)
                        .child(
                            column()
                                .gap(SPACE_S1)
                                .ml(SPACE_S1)
                                .child(TEXT_CAPTION.apply(muted(tr!("登录码"), cx)))
                                .child(TEXT_MONO.apply(div().child(code.clone()))),
                        )
                        .child(
                            Button::new("copy-microsoft-code", tr!("复制登录码"))
                                .tile()
                                .variant(ButtonVariant::Ghost)
                                .on_click(move |_, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(code.clone()))
                                }),
                        ),
                )
                .child(
                    row()
                        .flex_wrap()
                        .justify_end()
                        .child(
                            Button::new("copy-microsoft-link", tr!("复制登录链接"))
                                .tile()
                                .variant(ButtonVariant::Ghost)
                                .on_click(move |_, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        copy_uri.clone(),
                                    ))
                                }),
                        )
                        .child(
                            primary("open-microsoft-login", tr!("打开微软登录页面")).on_click(
                                cx.listener(|view, _, _, cx| {
                                    if let Some(editor) = &mut view.accounts.editor
                                        && let Some(uri) = editor.microsoft.browser_uri(None)
                                    {
                                        cx.open_url(uri);
                                        cx.notify();
                                    }
                                }),
                            ),
                        ),
                )
                .into_any_element()
            }
            MicrosoftLogin::Complete { name, .. } => body
                .child(
                    column()
                        .id("microsoft-login-result")
                        .role(Role::Status)
                        .gap(SPACE_S1)
                        .child(status(tr!("微软登录成功"), StatusTone::Success, cx))
                        .child(TEXT_H3.apply(div().child(name.clone()))),
                )
                .child(row().justify_end().child(
                    primary("finish-microsoft-login", tr!("完成")).on_click(
                        cx.listener(|view, _, window, cx| view.close_account_editor(window, cx)),
                    ),
                ))
                .into_any_element(),
            MicrosoftLogin::Failed(error) => body
                .child(
                    div()
                        .id("microsoft-login-error")
                        .role(Role::Alert)
                        .child(status(error.clone(), StatusTone::Danger, cx)),
                )
                .child(row().justify_end().child(
                    primary("retry-microsoft-login", tr!("重试")).on_click(
                        cx.listener(|view, _, window, cx| view.start_microsoft_login(window, cx)),
                    ),
                ))
                .into_any_element(),
        }
    }
}
