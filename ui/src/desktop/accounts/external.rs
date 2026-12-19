use super::*;
use crate::design_system::ButtonState;
use crate::minecraft::account::external::{self, Choices, Login};
use gpui_kit::AppContext;

pub(super) struct Form {
    server: Entity<InputState>,
    user: Entity<InputState>,
    password: Entity<InputState>,
    id: Arc<()>,
    busy: bool,
    error: Option<String>,
    choices: Option<Arc<Choices>>,
    fixed: bool,
}

impl AppShell {
    pub(super) fn open_external(
        &mut self,
        server: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let endpoint = input("https://example.org/api/yggdrasil", window, cx, |_, _| {});
        if let Some(url) = server {
            endpoint.update(cx, |state, cx| state.set_value(url.to_owned(), window, cx));
        }

        let user = input("输入皮肤站账户", window, cx, |_, _| {});
        let password = cx.new(|cx| InputState::new(window, cx).masked(true));

        let Some(editor) = self.accounts.editor.as_mut() else {
            return;
        };

        editor.step = AccountStep::External;
        focus_text_on_desktop(
            if server.is_some() { &user } else { &endpoint },
            &editor.focus,
            window,
            cx,
        );
        editor.external = Some(Form {
            server: endpoint,
            user,
            password,
            id: Arc::new(()),
            busy: false,
            error: None,
            choices: None,
            fixed: server.is_some(),
        });
        cx.notify();
    }

    pub(super) fn external_form(&self, form: &Form, cx: &Context<Self>) -> AnyElement {
        let mut body = column().gap(SPACE_S2).children(
            form.error
                .clone()
                .map(|error| status(error, StatusTone::Danger, cx)),
        );

        if form.busy {
            return body
                .child(status(tr!("正在验证外置账户…"), StatusTone::Active, cx))
                .into_any_element();
        }

        if let Some(choices) = &form.choices {
            return body
                .child(muted(tr!("选择要使用的角色"), cx))
                .children(choices.profiles.iter().enumerate().map(|(index, p)| {
                    let id = p.id;

                    Button::new(("choose-profile", index), p.name.clone())
                        .tile()
                        .full_width()
                        .variant(ButtonVariant::Outline)
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.submit_external(Some(id), window, cx)
                        }))
                }))
                .into_any_element();
        }

        body = body.child(muted(
            tr!("只填写可信皮肤站的专用凭据，请勿输入微软密码。"),
            cx,
        ));

        if form.fixed {
            body = body.child(muted(form.server.read(cx).value().to_string(), cx));
        } else {
            body = body.child(text_field(
                "external-root",
                tr!("Yggdrasil API 根地址"),
                &form.server,
                None,
                cx,
            ));
        }

        body.child(text_field(
            "external-user",
            tr!("皮肤站账户"),
            &form.user,
            None,
            cx,
        ))
        .child(text_field(
            "external-password",
            tr!("皮肤站密码"),
            &form.password,
            None,
            cx,
        ))
        .child(
            row().justify_end().child(
                Button::new("external-submit", tr!("登录"))
                    .tile()
                    .variant(ButtonVariant::Primary)
                    .state(ButtonState::disabled_if(form.busy))
                    .on_click(
                        cx.listener(|view, _, window, cx| view.submit_external(None, window, cx)),
                    ),
            ),
        )
        .into_any_element()
    }

    fn submit_external(&mut self, role: Option<Uuid>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.accounts.editor.as_mut() else {
            return;
        };

        let Some(form) = editor.external.as_mut() else {
            return;
        };

        if form.busy {
            return;
        }

        let server = form.server.read(cx).value().to_string();
        let user = form.user.read(cx).value().to_string();
        let password = form.password.read(cx).value().to_string();

        form.password = cx.new(|cx| InputState::new(window, cx).masked(true));
        let choices = form.choices.clone();
        let id = form.id.clone();
        form.busy = true;
        form.error = None;
        editor.focus.focus(window, cx);
        cx.notify();
        let job = cx.background_executor().spawn(async move {
            match (choices, role) {
                (Some(list), Some(profile)) => list.choose(profile).map(Login::Complete),
                _ => external::login(&server, &user, &password),
            }
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = job.await;
            let _ = view.update_in(cx, |view, window, cx| {
                let Some(editor) = view.accounts.editor.as_mut() else {
                    return;
                };

                let Some(form) = editor.external.as_mut().filter(|f| Arc::ptr_eq(&id, &f.id))
                else {
                    return;
                };

                form.busy = false;
                let result = result.and_then(|login| match login {
                    Login::Choose(list) => {
                        form.choices = Some(Arc::new(list));
                        Ok(None)
                    }
                    Login::Complete(account) => {
                        let key = account.key();
                        anyhow::ensure!(
                            editor.reauth.is_none_or(|uuid| uuid == key),
                            tr!("请选择原来的外置角色。")
                        );
                        let (saved, ()) =
                            store::update_accounts(|users| users.set_external(account))?;
                        Ok(Some((saved, key)))
                    }
                });

                match result {
                    Ok(Some((saved, key))) => {
                        appearance::invalidate(key, cx);
                        view.accounts.editor = None;
                        view.restore_accounts(saved, cx);

                        if let Some(account) = view.library.accounts.iter().find(|a| a.uuid == key)
                        {
                            view.accounts
                                .sessions
                                .insert(account.id, SessionState::Ready);
                        }

                        view.focus_account(key, window, cx);
                        view.notify_success(tr!("已保存外置账户"), cx);
                    }
                    Ok(None) => {}
                    Err(error) => {
                        form.error = Some(format!("{error:#}"));
                        form.choices = None;
                    }
                }

                cx.notify();
            });
        })
        .detach();
    }
}
