mod appearance;
pub(super) use bamboo_ui_accounts::head as account_head;
mod external;
mod microsoft_login;
mod stage;

#[cfg(test)]
use std::sync::mpsc;
use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};

use bamboo_ui_accounts::{Action, SessionState};
use bamboo_ui_widgets::Dispatch;
use gpui_kit::{
    AnyElement, ClipboardItem, Context, Entity, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, ScrollHandle, StatefulInteractiveElement as _, Styled as _, Window,
    div, prelude::FluentBuilder as _,
};
use uuid::Uuid;

use crate::{
    design_system::{
        Button, ButtonVariant, ControlSize, FormBody, FormDialog, IconName, InputState, StatusTone,
        loading_spinner, palette, status, text_field, tokens::*,
    },
    minecraft::account::{
        microsoft, offline_name_error,
        store::{self, Accounts},
    },
};

use microsoft_login::MicrosoftLogin;

use super::{
    app_shell::AppShell,
    model::{Account, AccountKind, ItemId},
    widgets::{column, dialog_item, focus_text_or_container, input, muted, row},
};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum AccountStep {
    #[default]
    Methods,
    Microsoft,
    Offline,
    External,
}

impl AccountStep {
    fn reserve_auth_height(self, microsoft: &MicrosoftLogin, choosing_profile: bool) -> bool {
        match self {
            Self::Microsoft => matches!(
                microsoft,
                MicrosoftLogin::Idle | MicrosoftLogin::Running { .. }
            ),
            Self::External => !choosing_profile,
            Self::Methods | Self::Offline => false,
        }
    }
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
    name: Entity<InputState>,
    error: Option<&'static str>,
    focus: FocusHandle,
    return_focus: FocusHandle,
    method_focus: [FocusHandle; METHODS.len()],
    microsoft: MicrosoftLogin,
    microsoft_action: FocusHandle,
    reauth: Option<Uuid>,
}

// Only the method picker can leave in two stages. Never retain form or login state.
struct ClosingMethods {
    started: Instant,
    focus: FocusHandle,
    return_focus: FocusHandle,
    method_focus: [FocusHandle; METHODS.len()],
}

impl AccountEditor {
    fn can_return_to_methods(&self) -> bool {
        self.step != AccountStep::Methods
            && self.reauth.is_none()
            && !matches!(self.microsoft, MicrosoftLogin::Complete { .. })
    }

    fn new(return_focus: FocusHandle, window: &mut Window, cx: &mut Context<AppShell>) -> Self {
        let name = input("输入玩家名称", window, cx, |view, _| {
            if let Some(editor) = &mut view.accounts.editor {
                editor.error = None;
            }
        });

        Self {
            step: AccountStep::Methods,
            external: None,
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

/// The switcher and the wardrobe are panels on the same page. Previewing
/// another account does not change the account used to launch the game.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AccountView {
    Current,
    List,
    Preview(ItemId),
}

impl AccountView {
    fn back(self) -> Option<Self> {
        match self {
            Self::Preview(_) => Some(Self::List),
            Self::List => Some(Self::Current),
            Self::Current => None,
        }
    }
}

pub(super) struct AccountPage {
    appearance: Option<appearance::Form>,
    editor: Option<AccountEditor>,
    closing: Option<ClosingMethods>,
    add_focus: FocusHandle,
    row_focus: HashMap<ItemId, FocusHandle>,
    sessions: HashMap<ItemId, SessionState>,
    query: Entity<InputState>,
    filter: Option<AccountKind>,
    view: AccountView,
    workspace: ScrollHandle,
}

impl AccountPage {
    fn matches(&self, account: &Account, query: &str) -> bool {
        self.filter.is_none_or(|kind| account.kind == kind)
            && account.name.to_lowercase().contains(query)
    }

    pub(super) fn new(
        accounts: &[Account],
        window: &mut Window,
        cx: &mut Context<AppShell>,
    ) -> Self {
        Self {
            query: input("搜索玩家名称", window, cx, |_, _| {}),
            filter: None,
            view: AccountView::Current,
            workspace: ScrollHandle::new(),
            editor: None,
            closing: None,
            appearance: None,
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
    fn account_action(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            Action::Add => self.open_account_editor(window, cx),
            Action::Select(id) => {
                if let AccountView::Preview(_) = self.accounts.view {
                    self.set_account_view(AccountView::Current, window, cx);
                }
                self.select_account(id, cx);
            }
            Action::Appearance(id) => {
                self.set_account_view(AccountView::Preview(id), window, cx);
            }
            Action::Rename(id) => self.rename_account(id, window, cx),
            Action::Retry(id) => self.restore_account_session(id, cx),
            Action::Remove(id) => self.remove_account(id, window, cx),
            Action::Login(id, uuid, server) => {
                self.open_account_editor(window, cx);

                if let Some(editor) = &mut self.accounts.editor {
                    if self.accounts.view == AccountView::List {
                        editor.return_focus = self.accounts.row_focus[&id].clone();
                    }
                    editor.reauth = Some(uuid);
                }

                if let Some(server) = &server {
                    self.open_external(Some(server), window, cx);
                } else {
                    self.go_account_step(AccountStep::Microsoft, window, cx);
                }
            }
        }
    }

    fn open_account_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.accounts.closing = None;
        self.accounts.editor = Some(AccountEditor::new(
            self.accounts.add_focus.clone(),
            window,
            cx,
        ));
        self.go_account_step(AccountStep::Methods, window, cx);
    }

    fn go_account_step(&mut self, step: AccountStep, window: &mut Window, cx: &mut Context<Self>) {
        if self.accounts.closing.is_some() {
            return;
        }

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
                let index = METHODS
                    .iter()
                    .position(|(method, ..)| *method == previous)
                    .unwrap_or(0);
                editor.method_focus[index].focus(window, cx);
            }
            AccountStep::Offline => {
                focus_text_or_container(&editor.name, &editor.focus, window, cx)
            }
            AccountStep::Microsoft | AccountStep::External => editor.focus.focus(window, cx),
        }

        if step == AccountStep::Microsoft {
            self.start_microsoft_login(window, cx);
        }

        cx.notify();
    }

    #[cfg(target_os = "android")]
    pub(super) fn has_account_dialog(&self) -> bool {
        self.accounts.editor.is_some()
            || self.accounts.closing.is_some()
            || self
                .accounts
                .appearance
                .as_ref()
                .is_some_and(|f| f.import.is_some())
    }

    pub(super) fn dismiss_account_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.accounts.closing.is_some() {
            return true;
        }

        let Some(editor) = &self.accounts.editor else {
            return self.dismiss_skin_import(window, cx);
        };

        if editor.can_return_to_methods() {
            self.go_account_step(AccountStep::Methods, window, cx);
        } else {
            self.close_account_editor(window, cx);
        }
        true
    }

    fn close_account_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = self.accounts.editor.take() {
            if let MicrosoftLogin::Complete { uuid, .. } = editor.microsoft {
                self.focus_account(uuid, window, cx);
            } else if editor.step == AccountStep::Methods && !cx.reduce_motion() {
                let started = Instant::now();
                self.accounts.closing = Some(ClosingMethods {
                    started,
                    focus: editor.focus,
                    return_focus: editor.return_focus,
                    method_focus: editor.method_focus,
                });
                cx.spawn_in(window, async move |view, cx| {
                    cx.background_executor().timer(MOTION_FAST).await;
                    let _ = view.update_in(cx, |view, window, cx| {
                        let closing = &mut view.accounts.closing;
                        if let Some(exit) = closing.take_if(|d| d.started == started) {
                            exit.return_focus.focus(window, cx);
                            cx.notify();
                        }
                    });
                })
                .detach();
            } else {
                editor.return_focus.focus(window, cx);
            }

            cx.notify();
        }
    }

    fn submit_account(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(target_os = "android")]
        use bamboo_design::android::{Haptic, feedback};

        let Some(editor) = &mut self.accounts.editor else {
            return;
        };

        if editor.step != AccountStep::Offline {
            return;
        }

        let name = editor.name.read(cx).value().trim().to_owned();
        if let Some(error) = account_name_error(&self.library.accounts, &name, None) {
            #[cfg(target_os = "android")]
            feedback(cx, Haptic::Reject);
            editor.error = Some(error);
            focus_text_or_container(&editor.name, &editor.focus, window, cx);
            cx.notify();
            return;
        }

        match store::update_accounts(|accounts| accounts.add(&name)) {
            Ok((saved, uuid)) => {
                #[cfg(target_os = "android")]
                feedback(cx, Haptic::Confirm);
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
                #[cfg(target_os = "android")]
                feedback(cx, Haptic::Reject);
                editor.error = Some(tr!("无法保存离线账户。"));
                focus_text_or_container(&editor.name, &editor.focus, window, cx);
                cx.notify();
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
        let query = self.accounts.query.read(cx).value().trim().to_lowercase();
        let target = self.library.accounts.iter().find(|account| {
            self.accounts.view == AccountView::List
                && account.uuid == uuid
                && self.accounts.matches(account, &query)
        });
        let focus = target
            .and_then(|account| self.accounts.row_focus.get(&account.id))
            .unwrap_or(&self.accounts.add_focus);
        focus.focus(window, cx);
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
                    appearance::invalidate(uuid, cx);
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
                    appearance::invalidate(uuid, cx);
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
        let editor = self.accounts.editor.as_ref();
        let (step, focus, methods, exit) = if let Some(editor) = editor {
            (editor.step, &editor.focus, &editor.method_focus, 0.)
        } else if let Some(dialog) = &self.accounts.closing {
            let exit =
                crate::design_system::motion_progress(dialog.started, Instant::now(), MOTION_FAST);
            if exit < 1. {
                window.request_animation_frame();
            }
            (
                AccountStep::Methods,
                &dialog.focus,
                &dialog.method_focus,
                exit,
            )
        } else {
            return self.skin_import_dialog(window, cx);
        };

        let title = match step {
            AccountStep::Methods => tr!("添加账户"),
            AccountStep::Microsoft => tr!("微软登录"),
            AccountStep::Offline => tr!("离线账户"),
            AccountStep::External => tr!("外置登录"),
        };

        let body: FormBody =
            match step {
                AccountStep::Methods => {
                    let rows = METHODS.into_iter().enumerate().map(
                        |(index, (step, kind, detail, glyph))| {
                            dialog_item(
                                ("sign-in-method", kind as u32),
                                glyph,
                                kind.label(),
                                tr!(detail),
                                cx,
                            )
                            .track_focus(&methods[index])
                            .on_click(cx.listener(
                                move |view, _, window, cx| view.go_account_step(step, window, cx),
                            ))
                        },
                    );
                    bamboo_ui_widgets::list::ListRow::group(rows, cx)
                        .with_symbols()
                        .build()
                        .into()
                }
                AccountStep::Microsoft => self.microsoft_form(editor?, cx),
                AccountStep::Offline => {
                    let editor = editor?;
                    column()
                        .child(text_field(
                            "offline-player",
                            tr!("玩家名称"),
                            &editor.name,
                            editor.error,
                            cx,
                        ))
                        .child(Self::account_submit(
                            Button::new("submit-account", tr!("添加账户")).on_click(
                                cx.listener(|view, _, window, cx| view.submit_account(window, cx)),
                            ),
                        ))
                        .into()
                }
                AccountStep::External => self.external_form(editor?.external.as_ref()?, cx),
            };
        let back = editor
            .is_some_and(AccountEditor::can_return_to_methods)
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

        let form = FormDialog::new(title, focus)
            .exit_progress(exit)
            .leading(back)
            .trailing(close);
        let form = if matches!(step, AccountStep::Microsoft | AccountStep::External) {
            let editor = editor?;
            let choosing = editor
                .external
                .as_ref()
                .is_some_and(external::Form::choosing_profile);
            // Keep a stable frame while credentials or authorization are pending. Results
            // inherit that frame and shrink to their measured height, capped for long lists.
            let min = if step.reserve_auth_height(&editor.microsoft, choosing) {
                METRIC_ACCOUNT_AUTH_HEIGHT
            } else {
                gpui_kit::Pixels::ZERO
            };
            form.reserve_size(gpui_kit::size(
                LAYOUT_DIALOG_WIDTH,
                METRIC_ACCOUNT_AUTH_HEIGHT,
            ))
            .fit_height(min)
        } else {
            form
        };
        Some(
            form.render(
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

    fn account_submit(button: Button) -> impl IntoElement {
        row()
            .justify_end()
            .pt(SPACE_S2)
            .child(button.tile().variant(ButtonVariant::Primary))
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
