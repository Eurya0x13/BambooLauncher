use std::collections::HashMap;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Entity, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, StatefulInteractiveElement as _, Styled as _, Window, div,
};
use uuid::Uuid;

use crate::{
    design_system::{
        Button, ButtonVariant, ControlSize, FormDialog, IconName, InputState, icon, palette,
        text_field, tokens::*,
    },
    minecraft::account::offline_name_error,
};

use super::{
    app_shell::AppShell,
    model::{Account, AccountKind, ItemId},
    page_scaffold::PageScaffold,
    store::{self, OfflineAccounts},
    widgets::{column, empty, focus_text_on_desktop, input, muted, picture, row},
};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum AccountStep {
    #[default]
    Methods,
    Microsoft,
    Offline,
    External,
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
    name: Entity<InputState>,
    error: Option<&'static str>,
    focus: FocusHandle,
    return_focus: FocusHandle,
    method_focus: [FocusHandle; 3],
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
            name,
            error: None,
            focus: cx.focus_handle().tab_stop(false),
            return_focus,
            method_focus: std::array::from_fn(|_| cx.focus_handle()),
        }
    }
}

pub(super) struct AccountPage {
    editor: Option<AccountEditor>,
    add_focus: FocusHandle,
    row_focus: HashMap<ItemId, FocusHandle>,
}

impl AccountPage {
    pub(super) fn new(accounts: &[Account], cx: &mut Context<AppShell>) -> Self {
        Self {
            editor: None,
            add_focus: cx.focus_handle(),
            row_focus: accounts
                .iter()
                .map(|account| (account.id, cx.focus_handle()))
                .collect(),
        }
    }
}

impl AppShell {
    pub(super) fn accounts_page(&self, cx: &Context<Self>) -> PageScaffold {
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
        let accounts = column()
            .gap(SPACE_S2)
            .id("account-list")
            .role(Role::List)
            .aria_label(tr!("账户列表"))
            .children(self.library.accounts.iter().map(|account| {
                let id = account.id;
                let current = self.library.active_account == Some(id);
                let avatar = match account.uuid.as_bytes()[0] % 3 {
                    0 => "desktop/avatar-1.png",
                    1 => "desktop/avatar-2.png",
                    _ => "desktop/avatar-3.png",
                };
                let content = row()
                    .w_full()
                    .py(SPACE_S1)
                    .child(picture(avatar, SPACE_S6 + SPACE_S4))
                    .child(
                        column()
                            .gap(SPACE_S1)
                            .child(TEXT_H3.apply(div().child(account.name.clone())))
                            .child(TEXT_CAPTION.apply(muted(account.description(), cx))),
                    );
                row()
                    .id(("account-row", id))
                    .role(Role::ListItem)
                    .aria_selected(current)
                    .relative()
                    .gap(SPACE_S2)
                    .pr(SPACE_S3)
                    .border(STROKE_DIVIDER)
                    .border_color(colors.border)
                    .bg(if current {
                        colors.surface_selected.opacity(surface.a)
                    } else {
                        surface
                    })
                    .when(current, |tile| {
                        tile.child(
                            div()
                                .absolute()
                                .left_0()
                                .top_0()
                                .bottom_0()
                                .w(STROKE_FOCUS)
                                .bg(colors.accent),
                        )
                    })
                    .child(
                        div().flex_1().min_w_0().child(
                            Button::with_content(
                                ("choose-account", id),
                                tr_format!("切换到{}，{}", account.name, account.description()),
                                content,
                            )
                            .tile()
                            .full_width()
                            .variant(ButtonVariant::Ghost)
                            .track_focus(&self.accounts.row_focus[&id])
                            .on_click(
                                cx.listener(move |view, _, _, cx| view.select_account(id, cx)),
                            ),
                        ),
                    )
                    .children((account.kind == AccountKind::Offline).then(|| {
                        Button::labeled_icon(
                            ("rename-account", id),
                            tr!("重命名"),
                            IconName::Pencil,
                        )
                        .tile()
                        .variant(ButtonVariant::Ghost)
                        .size(ControlSize::Small)
                        .on_click(cx.listener(
                            move |view, _, window, cx| view.rename_account(id, window, cx),
                        ))
                    }))
                    .child(
                        Button::labeled_icon(("remove-account", id), tr!("移除"), IconName::Trash)
                            .tile()
                            .variant(ButtonVariant::Ghost)
                            .size(ControlSize::Small)
                            .on_click(cx.listener(move |view, _, window, cx| {
                                view.remove_account(id, window, cx)
                            })),
                    )
                    .child(
                        div()
                            .w(ICON_MEDIUM)
                            .text_color(colors.accent)
                            .children(current.then(|| icon(IconName::Check))),
                    )
            }));
        page.body(accounts)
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
        let Some(editor) = &mut self.accounts.editor else {
            return;
        };
        let previous = editor.step;
        editor.step = step;
        editor.error = None;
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
            AccountStep::Microsoft | AccountStep::External => editor.focus.focus(window, cx),
        }
        cx.notify();
    }

    fn close_account_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = self.accounts.editor.take() {
            editor.return_focus.focus(window, cx);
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
                self.notify_message(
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
                self.notify_message(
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
            Ok((saved, ())) => self.restore_accounts(saved, cx),
            Err(error) => {
                self.notify_message(tr_format!("无法选用账户 - {error:#}", error = error), cx)
            }
        }
    }

    fn restore_accounts(&mut self, saved: OfflineAccounts, cx: &mut Context<Self>) {
        self.library
            .restore_offline_accounts(saved.profiles, saved.active);
        self.accounts.row_focus.retain(|id, _| {
            self.library
                .accounts
                .iter()
                .any(|account| account.id == *id)
        });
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
                    view.restore_accounts(saved, cx);
                    view.focus_account(renamed, window, cx);
                    view.notify_message(tr!("已重命名账户"), cx);
                }
                Err(error) => {
                    view.notify_message(tr_format!("无法重命名账户 - {error:#}", error = error), cx)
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
                    view.restore_accounts(saved, cx);
                    view.accounts.add_focus.focus(window, cx);
                    view.notify_message(tr!("已移除账户"), cx);
                }
                Err(error) => {
                    view.notify_message(tr_format!("无法移除账户 - {error:#}", error = error), cx)
                }
            },
        );
    }

    pub(super) fn account_dialog(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let editor = self.accounts.editor.as_ref()?;
        let colors = palette(cx);
        let title = match editor.step {
            AccountStep::Methods => tr!("添加账户"),
            AccountStep::Microsoft => tr!("微软登录"),
            AccountStep::Offline => tr!("离线账户"),
            AccountStep::External => tr!("外置登录"),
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
            AccountStep::Microsoft => empty(tr!("微软登录尚未接入。"), cx).into_any_element(),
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
            AccountStep::External => empty(tr!("外置登录尚未接入。"), cx).into_any_element(),
        };
        let back = (editor.step != AccountStep::Methods).then(|| {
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
