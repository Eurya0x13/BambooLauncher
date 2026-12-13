mod appearance;
mod external;

use std::{
    collections::HashMap,
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, ClipboardItem, Context, Entity, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, StatefulInteractiveElement as _, Styled as _, Window, div,
};
use uuid::Uuid;

use crate::{
    design_system::{
        Button, ButtonVariant, ControlSize, FormDialog, IconName, InputState, StatusTone, icon,
        loading_spinner, palette, panel_selection_fill, selection_amount, status, status_text,
        text_field, tokens::*,
    },
    minecraft::account::{
        microsoft, offline_name_error,
        store::{self, Accounts},
    },
};

use super::{
    app_shell::AppShell,
    model::{Account, AccountKind, ItemId},
    page_scaffold::PageScaffold,
    widgets::{column, empty, focus_text_on_desktop, input, muted, row},
};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum AccountStep {
    #[default]
    Methods,
    Microsoft,
    Offline,
    External,
    Appearance,
}

const METHODS: [(AccountStep, AccountKind, &str, IconName); 3] = [
    (
        AccountStep::Microsoft,
        AccountKind::Microsoft,
        "在浏览器用 Microsoft 账户登录",
        IconName::PanelsTopLeft,
    ),
    (
        AccountStep::Offline,
        AccountKind::Offline,
        "设置玩家名称，在本机使用",
        IconName::UserRound,
    ),
    (
        AccountStep::External,
        AccountKind::External,
        "使用皮肤站等 Yggdrasil 服务的账户",
        IconName::Server,
    ),
];

struct AccountEditor {
    step: AccountStep,
    external: Option<external::Form>,
    appearance: Option<appearance::Form>,
    name: Entity<InputState>,
    error: Option<&'static str>,
    focus: FocusHandle,
    return_focus: FocusHandle,
    method_focus: [FocusHandle; 3],
    microsoft: MicrosoftLogin,
    microsoft_action: FocusHandle,
    reauth: Option<Uuid>,
}

impl AccountEditor {
    fn new(return_focus: FocusHandle, window: &mut Window, cx: &mut Context<AppShell>) -> Self {
        let name = input("输入玩家名称", window, cx, |view, _| {
            if let Some(editor) = &mut view.accounts.editor {
                editor.error = None;
            }
        });
        Self {
            step: AccountStep::Methods,
            external: None,
            appearance: None,
            name,
            error: None,
            focus: cx.focus_handle().tab_stop(false),
            return_focus,
            method_focus: std::array::from_fn(|_| cx.focus_handle()),
            microsoft: MicrosoftLogin::Idle,
            microsoft_action: cx.focus_handle(),
            reauth: None,
        }
    }
}

enum MicrosoftLogin {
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
    fn browser_uri(&mut self, timer: Option<Instant>) -> Option<&str> {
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum SessionState {
    Checking,
    Ready,
    Unavailable,
    Reauthorize,
}

impl SessionState {
    fn label(self) -> (&'static str, StatusTone) {
        match self {
            Self::Checking => (tr!("正在恢复登录…"), StatusTone::Active),
            Self::Ready => (tr!("已登录"), StatusTone::Success),
            Self::Unavailable => (tr!("暂时无法验证登录"), StatusTone::Warning),
            Self::Reauthorize => (tr!("登录已失效"), StatusTone::Warning),
        }
    }
}

pub(super) struct AccountPage {
    editor: Option<AccountEditor>,
    add_focus: FocusHandle,
    row_focus: HashMap<ItemId, FocusHandle>,
    sessions: HashMap<ItemId, SessionState>,
}

impl AccountPage {
    pub(super) fn new(accounts: &[Account], cx: &mut Context<AppShell>) -> Self {
        Self {
            editor: None,
            add_focus: cx.focus_handle(),
            sessions: HashMap::new(),
            row_focus: accounts
                .iter()
                .map(|account| (account.id, cx.focus_handle()))
                .collect(),
        }
    }
}

impl AppShell {
    pub(super) fn accounts_page(
        &self,
        compact: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PageScaffold {
        let colors = palette(cx);
        let page = PageScaffold::new("accounts-page", tr!("账户管理"), DESKTOP_MAIN_PADDING)
            .actions(
                Button::labeled_icon("add-account", tr!("添加账户"), IconName::Plus)
                    .tile()
                    .variant(ButtonVariant::Primary)
                    .track_focus(&self.accounts.add_focus)
                    .on_click(
                        cx.listener(|view, _, window, cx| view.open_account_editor(window, cx)),
                    ),
            );
        if self.library.accounts.is_empty() {
            return page.body(empty(tr!("暂无账户，点击「添加账户」选择登录方式。"), cx));
        }

        let surface = self.appearance.workspace_surface(cx);
        let selected_fill = panel_selection_fill(surface, colors);
        let items = self
            .library
            .accounts
            .iter()
            .enumerate()
            .map(|(index, account)| {
                let id = account.id;
                let current = self.library.active_account == Some(id);
                let session = self.accounts.sessions.get(&id).copied();
                let selected = selection_amount(("account-row", id).into(), current, window, cx);
                let identity = row()
                    .w_full()
                    .min_w_0()
                    .child(appearance::head(account.uuid, SPACE_S12, window, cx))
                    .child(
                        column()
                            .gap(SPACE_S1)
                            .flex_1()
                            .child(
                                row()
                                    .min_w_0()
                                    .gap(SPACE_S2)
                                    .child(TEXT_H3.apply(
                                        div().min_w_0().truncate().child(account.name.clone()),
                                    ))
                                    .when(current, |name| {
                                        name.child(
                                            status(tr!("使用中"), StatusTone::Success, cx)
                                                .flex_shrink_0(),
                                        )
                                    }),
                            )
                            .child(
                                row()
                                    .flex_wrap()
                                    .gap(SPACE_S2)
                                    .child(TEXT_CAPTION.apply(
                                        muted(account.description(), cx).min_w_0().truncate(),
                                    ))
                                    .children(session.map(|state| {
                                        let (label, tone) = state.label();
                                        if current && state == SessionState::Ready {
                                            status_text(label, tone, cx)
                                        } else {
                                            status(label, tone, cx)
                                        }
                                    })),
                            ),
                    );
                let choose = Button::with_content(
                    ("choose-account", id),
                    tr_format!("切换到{}，{}", account.name, account.description()),
                    identity,
                )
                .tile()
                .full_width()
                .variant(ButtonVariant::Ghost)
                .selected_in_content(current)
                .padding(SPACE_S4, SPACE_S3)
                .track_focus(&self.accounts.row_focus[&id])
                .on_click(cx.listener(move |view, _, _, cx| view.select_account(id, cx)));

                row()
                    .id(("account-row", id))
                    .role(Role::ListItem)
                    .aria_selected(current)
                    .relative()
                    .gap_0()
                    .when(index > 0, |item| {
                        item.border_t(STROKE_DIVIDER).border_color(colors.border)
                    })
                    .when(compact, |item| item.flex_col().items_end())
                    .bg(selected_fill.opacity(selected))
                    .when(current, |item| {
                        item.child(
                            div()
                                .absolute()
                                .left_0()
                                .top_0()
                                .bottom_0()
                                .w(STROKE_SELECTION)
                                .bg(colors.accent),
                        )
                    })
                    .child(
                        div()
                            .min_w_0()
                            .when(compact, |area| area.w_full())
                            .when(!compact, |area| area.flex_1())
                            .child(choose),
                    )
                    .child(Self::account_actions(account, session, compact, cx))
            });
        let accounts = column()
            .gap_0()
            .id("account-list")
            .role(Role::List)
            .aria_label(tr!("账户列表"))
            .border(STROKE_DIVIDER)
            .border_color(colors.border)
            .bg(surface)
            .children(items);
        page.body(accounts)
    }

    fn account_actions(
        account: &Account,
        session: Option<SessionState>,
        compact: bool,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let id = account.id;
        let colors = palette(cx);
        let action = |key: &'static str, label: &'static str, glyph| {
            Button::labeled_icon((key, id), label, glyph)
                .tile()
                .variant(ButtonVariant::Ghost)
                .padding(SPACE_S2, SPACE_S1)
                .size(ControlSize::Small)
        };
        row()
            .gap(SPACE_S1)
            .min_w_0()
            .flex_wrap()
            .justify_end()
            .when(compact, |actions| actions.px(SPACE_S3).pb(SPACE_S3))
            .when(!compact, |actions| actions.pr(SPACE_S2))
            .children((account.kind != AccountKind::External).then(|| {
                let label = if account.kind == AccountKind::Offline {
                    tr!("皮肤")
                } else {
                    tr!("皮肤与披风")
                };
                action("account-skin", label, IconName::Shirt).on_click(
                    cx.listener(move |view, _, window, cx| view.open_appearance(id, window, cx)),
                )
            }))
            .children((account.kind == AccountKind::Offline).then(|| {
                action("rename-account", tr!("重命名"), IconName::Pencil).on_click(
                    cx.listener(move |view, _, window, cx| view.rename_account(id, window, cx)),
                )
            }))
            .children((session == Some(SessionState::Unavailable)).then(|| {
                action(
                    "retry-account-session",
                    tr!("重试验证"),
                    IconName::RefreshCw,
                )
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.restore_account_session(id, cx);
                }))
            }))
            .children((account.kind != AccountKind::Offline).then(|| {
                let uuid = account.uuid;
                let server = account.server.clone();
                action("sign-in-again", tr!("重新登录"), IconName::LogIn).on_click(cx.listener(
                    move |view, _, window, cx| {
                        view.open_account_editor(window, cx);
                        if let Some(editor) = &mut view.accounts.editor {
                            editor.return_focus = view.accounts.row_focus[&id].clone();
                            editor.reauth = Some(uuid);
                        }
                        if let Some(server) = &server {
                            view.open_external(Some(server), window, cx);
                        } else {
                            view.go_account_step(AccountStep::Microsoft, window, cx);
                        }
                    },
                ))
            }))
            .child(
                row()
                    .gap(SPACE_S2)
                    .child(div().w(STROKE_DIVIDER).h(ICON_MEDIUM).bg(colors.border))
                    .child(
                        action("remove-account", tr!("移除"), IconName::Trash).on_click(
                            cx.listener(move |view, _, window, cx| {
                                view.remove_account(id, window, cx)
                            }),
                        ),
                    ),
            )
    }

    fn open_account_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.accounts.editor = Some(AccountEditor::new(
            self.accounts.add_focus.clone(),
            window,
            cx,
        ));
        self.go_account_step(AccountStep::Methods, window, cx);
    }

    fn go_account_step(&mut self, step: AccountStep, window: &mut Window, cx: &mut Context<Self>) {
        if step == AccountStep::External {
            self.open_external(None, window, cx);
            return;
        }
        let Some(editor) = &mut self.accounts.editor else {
            return;
        };
        editor.external = None;
        let previous = editor.step;
        editor.step = step;
        editor.error = None;
        editor.microsoft = MicrosoftLogin::Idle;
        if step == AccountStep::Methods {
            editor.reauth = None;
        }
        match step {
            AccountStep::Methods => {
                let index = match previous {
                    AccountStep::Offline => 1,
                    AccountStep::External => 2,
                    _ => 0,
                };
                editor.method_focus[index].focus(window, cx);
            }
            AccountStep::Offline => focus_text_on_desktop(&editor.name, &editor.focus, window, cx),
            AccountStep::Microsoft | AccountStep::External | AccountStep::Appearance => {
                editor.focus.focus(window, cx)
            }
        }
        if step == AccountStep::Microsoft {
            self.start_microsoft_login(window, cx);
        }
        cx.notify();
    }

    fn start_microsoft_login(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.accounts.editor.as_mut() else {
            return;
        };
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
                                        cx.remove_asset::<appearance::Head>(&uuid);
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

    fn microsoft_form(&self, editor: &AccountEditor, cx: &Context<Self>) -> AnyElement {
        use microsoft::SignInProgress;

        let body = column().gap(SPACE_S4);
        let primary = |id, label| {
            Button::new(id, label)
                .tile()
                .variant(ButtonVariant::Primary)
                .track_focus(&editor.microsoft_action)
        };
        let activity = |label| {
            row()
                .id("microsoft-login-progress")
                .role(Role::Status)
                .gap(SPACE_S2)
                .child(loading_spinner(ICON_MEDIUM, cx))
                .child(status_text(label, StatusTone::Active, cx))
        };
        match &editor.microsoft {
            MicrosoftLogin::Idle | MicrosoftLogin::Running { progress: None, .. } => body
                .child(activity(tr!("正在请求微软登录码…")))
                .into_any_element(),
            MicrosoftLogin::Running {
                progress: Some(SignInProgress::CheckingXbox),
                ..
            } => body
                .child(activity(tr!("微软授权已完成，正在连接 Xbox 服务…")))
                .into_any_element(),
            MicrosoftLogin::Running {
                progress: Some(SignInProgress::CheckingMinecraft),
                ..
            } => body
                .child(activity(tr!("正在核验 Minecraft Java 版账户…")))
                .into_any_element(),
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
                                .variant(ButtonVariant::Outline)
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
                                .variant(ButtonVariant::Outline)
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

    fn close_account_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = self.accounts.editor.take() {
            if let MicrosoftLogin::Complete { uuid, .. } = editor.microsoft {
                self.focus_account(uuid, window, cx);
            } else {
                editor.return_focus.focus(window, cx);
            }
            cx.notify();
        }
    }

    fn submit_account(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.accounts.editor else {
            return;
        };
        if editor.step != AccountStep::Offline {
            return;
        }
        let name = editor.name.read(cx).value().trim().to_owned();
        if let Some(error) = account_name_error(&self.library.accounts, &name, None) {
            editor.error = Some(error);
            focus_text_on_desktop(&editor.name, &editor.focus, window, cx);
            cx.notify();
            return;
        }
        match store::update_accounts(|accounts| accounts.add(&name)) {
            Ok((saved, uuid)) => {
                let selected = saved.active == Some(uuid);
                self.accounts.editor = None;
                self.restore_accounts(saved, cx);
                self.focus_account(uuid, window, cx);
                self.notify_success(
                    if selected {
                        tr!("已添加并选用账户")
                    } else {
                        tr!("已添加账户")
                    },
                    cx,
                );
            }
            Err(error) => {
                editor.error = Some(tr!("无法保存离线账户。"));
                focus_text_on_desktop(&editor.name, &editor.focus, window, cx);
                self.notify_error(
                    tr_format!("无法保存离线账户 - {error:#}", error = error),
                    cx,
                );
            }
        }
    }

    fn select_account(&mut self, id: ItemId, cx: &mut Context<Self>) {
        let Some(account) = self
            .library
            .accounts
            .iter()
            .find(|account| account.id == id)
        else {
            return;
        };
        match store::update_accounts(|accounts| accounts.select(account.uuid)) {
            Ok((saved, ())) => {
                self.restore_accounts(saved, cx);
                self.restore_selected_session(cx);
            }
            Err(error) => {
                self.notify_error(tr_format!("无法选用账户 - {error:#}", error = error), cx)
            }
        }
    }

    pub(super) fn restore_selected_session(&mut self, cx: &mut Context<Self>) {
        if let Some(account) = self.library.selected_account()
            && account.kind != AccountKind::Offline
        {
            self.restore_account_session(account.id, cx);
        }
    }

    fn restore_account_session(&mut self, id: ItemId, cx: &mut Context<Self>) {
        let Some((uuid, kind)) = self
            .library
            .accounts
            .iter()
            .find(|account| account.id == id && account.kind != AccountKind::Offline)
            .map(|account| (account.uuid, account.kind))
        else {
            return;
        };
        if matches!(
            self.accounts.sessions.get(&id),
            Some(SessionState::Checking | SessionState::Reauthorize)
        ) {
            return;
        }
        self.accounts.sessions.insert(id, SessionState::Checking);
        cx.notify();
        let job = cx.background_executor().spawn(async move {
            if kind == AccountKind::External {
                crate::minecraft::account::external::restore(uuid)
            } else {
                store::restore_microsoft_session(uuid)
            }
        });
        cx.spawn(async move |view, cx| {
            let result = job.await;
            let _ = view.update(cx, |view, cx| {
                if view.accounts.sessions.get(&id) != Some(&SessionState::Checking) {
                    return;
                }
                let Some(account) = view
                    .library
                    .accounts
                    .iter_mut()
                    .find(|account| account.id == id)
                else {
                    return;
                };
                let state = match result {
                    Ok(name) => {
                        account.name = name;
                        SessionState::Ready
                    }
                    Err(error)
                        if error.is::<microsoft::ReauthorizationRequired>()
                            || error
                                .is::<crate::minecraft::account::external::ReauthorizationRequired>(
                            ) =>
                    {
                        SessionState::Reauthorize
                    }
                    Err(_) => SessionState::Unavailable,
                };
                view.accounts.sessions.insert(id, state);
                cx.notify();
            });
        })
        .detach();
    }

    fn restore_accounts(&mut self, saved: Accounts, cx: &mut Context<Self>) {
        self.library.restore_accounts(saved);
        self.accounts.row_focus.retain(|id, _| {
            self.library
                .accounts
                .iter()
                .any(|account| account.id == *id)
        });
        self.accounts
            .sessions
            .retain(|id, _| self.accounts.row_focus.contains_key(id));
        for account in &self.library.accounts {
            self.accounts
                .row_focus
                .entry(account.id)
                .or_insert_with(|| cx.focus_handle());
        }
        cx.notify();
    }

    fn focus_account(&self, uuid: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(account) = self
            .library
            .accounts
            .iter()
            .find(|account| account.uuid == uuid)
        {
            self.accounts.row_focus[&account.id].focus(window, cx);
        }
    }

    fn rename_account(&mut self, id: ItemId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(account) = self
            .library
            .accounts
            .iter()
            .find(|account| account.id == id)
        else {
            return;
        };
        let name = account.name.clone();
        let uuid = account.uuid;
        self.prompt(
            tr!("重命名账户"),
            tr!("玩家名称"),
            name,
            tr!("保存"),
            window,
            cx,
            move |view, name| account_name_error(&view.library.accounts, name, Some(id)),
            move |view, name, window, cx| match store::update_accounts(|accounts| {
                accounts.rename(uuid, &name)
            }) {
                Ok((saved, renamed)) => {
                    cx.remove_asset::<appearance::Head>(&uuid);
                    view.restore_accounts(saved, cx);
                    view.focus_account(renamed, window, cx);
                    view.notify_success(tr!("已重命名账户"), cx);
                }
                Err(error) => {
                    view.notify_error(tr_format!("无法重命名账户 - {error:#}", error = error), cx)
                }
            },
        );
    }

    fn remove_account(&mut self, id: ItemId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(account) = self
            .library
            .accounts
            .iter()
            .find(|account| account.id == id)
        else {
            return;
        };
        let uuid = account.uuid;
        self.confirm(
            tr!("移除账户"),
            tr_format!("从启动器移除「{}」？", account.name),
            Vec::new(),
            tr!("移除账户"),
            ButtonVariant::Danger,
            window,
            cx,
            move |view, window, cx| match store::update_accounts(|accounts| accounts.remove(uuid)) {
                Ok((saved, ())) => {
                    cx.remove_asset::<appearance::Head>(&uuid);
                    store::forget_microsoft_session(uuid);
                    view.restore_accounts(saved, cx);
                    view.restore_selected_session(cx);
                    view.accounts.add_focus.focus(window, cx);
                    view.notify_success(tr!("已移除账户"), cx);
                }
                Err(error) => {
                    view.notify_error(tr_format!("无法移除账户 - {error:#}", error = error), cx)
                }
            },
        );
    }

    pub(super) fn account_dialog(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let editor = self.accounts.editor.as_ref()?;
        let colors = palette(cx);
        let title = match editor.step {
            AccountStep::Methods => tr!("添加账户"),
            AccountStep::Microsoft => tr!("微软登录"),
            AccountStep::Offline => tr!("离线账户"),
            AccountStep::External => tr!("外置登录"),
            AccountStep::Appearance => {
                if editor.appearance.as_ref()?.online {
                    tr!("皮肤与披风")
                } else {
                    tr!("离线皮肤")
                }
            }
        };

        let body = match editor.step {
            AccountStep::Methods => column()
                .gap(SPACE_S2)
                .children(METHODS.into_iter().enumerate().map(
                    |(index, (step, kind, detail, glyph))| {
                        let content = row()
                            .w_full()
                            .py(SPACE_S2)
                            .child(
                                div()
                                    .size(BUTTON_SMALL)
                                    .bg(colors.surface_selected)
                                    .text_color(colors.accent)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(icon(glyph)),
                            )
                            .child(
                                column()
                                    .flex_1()
                                    .gap(SPACE_S1)
                                    .child(TEXT_H3.apply(div().child(kind.label())))
                                    .child(TEXT_CAPTION.apply(muted(tr!(detail), cx))),
                            )
                            .child(icon(IconName::ChevronRight));
                        Button::with_content(("sign-in-method", kind as u32), kind.label(), content)
                            .tile()
                            .full_width()
                            .variant(ButtonVariant::Outline)
                            .track_focus(&editor.method_focus[index])
                            .on_click(cx.listener(move |view, _, window, cx| {
                                view.go_account_step(step, window, cx)
                            }))
                    },
                ))
                .into_any_element(),
            AccountStep::Microsoft => self.microsoft_form(editor, cx),
            AccountStep::Offline => column()
                .child(text_field(
                    "offline-player",
                    tr!("玩家名称"),
                    &editor.name,
                    editor.error,
                    cx,
                ))
                .child(self.account_submit(tr!("添加账户"), cx))
                .into_any_element(),
            AccountStep::External => self.external_form(editor.external.as_ref()?, cx),
            AccountStep::Appearance => {
                self.appearance_form(editor.appearance.as_ref()?, window, cx)
            }
        };
        let back = (!matches!(editor.step, AccountStep::Methods | AccountStep::Appearance)
            && !matches!(editor.microsoft, MicrosoftLogin::Complete { .. }))
        .then(|| {
            Button::icon_only(
                "account-method-back",
                tr!("返回登录方式"),
                IconName::ArrowLeft,
            )
            .variant(ButtonVariant::Ghost)
            .on_click(cx.listener(|view, _, window, cx| {
                view.go_account_step(AccountStep::Methods, window, cx)
            }))
        });
        let close = Button::icon_only("close-account-editor", tr!("关闭账户弹窗"), IconName::Close)
            .variant(ButtonVariant::Ghost)
            .on_click(cx.listener(|view, _, window, cx| view.close_account_editor(window, cx)));
        let owner = cx.weak_entity();
        Some(
            FormDialog::new(title, &editor.focus)
                .width(ACCOUNT_DESKTOP_DIALOG_WIDTH)
                .leading(back)
                .trailing(close)
                .render(
                    body,
                    move |window, cx| {
                        let _ = owner.update(cx, |view, cx| view.close_account_editor(window, cx));
                    },
                    window,
                    cx,
                )
                .into_any_element(),
        )
    }

    fn account_submit(&self, label: &'static str, cx: &Context<Self>) -> impl IntoElement {
        row().justify_end().pt(SPACE_S2).child(
            Button::new("submit-account", label)
                .tile()
                .variant(ButtonVariant::Primary)
                .on_click(cx.listener(|view, _, window, cx| view.submit_account(window, cx))),
        )
    }
}

fn account_name_error(
    accounts: &[Account],
    name: &str,
    current: Option<ItemId>,
) -> Option<&'static str> {
    if let Some(error) = offline_name_error(name) {
        return Some(error);
    }
    let lower = name.to_lowercase();
    accounts
        .iter()
        .any(|account| {
            account.kind == AccountKind::Offline
                && Some(account.id) != current
                && account.name.to_lowercase() == lower
        })
        .then_some(tr!("已有同名离线账户。"))
}

#[cfg(test)]
#[path = "../../../test/ui/desktop/accounts.rs"]
mod tests;
