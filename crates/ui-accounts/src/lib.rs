#[macro_use]
extern crate bamboo_i18n;

mod avatar;
pub use avatar::{head, invalidate};

use bamboo_design::{
    design_system::{
        Button, ButtonVariant, Continuous as _, ControlSize, Curve, IconName, StatusTone, palette,
        panel_selection_fill, selection_amount, status, status_text, tokens::*,
    },
    page_scaffold::{PageScaffold, WorkspaceLayout},
};
use bamboo_ui_types::{Account, AccountKind, ItemId};
use bamboo_ui_widgets::{Dispatch, column, detail_section, empty, muted, panel_on, row};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, FocusHandle, Hsla, InteractiveElement as _, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, Window, div,
};
use std::collections::HashMap;
use uuid::Uuid;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SessionState {
    Checking,
    Ready,
    Unavailable,
    Reauthorize,
}

impl SessionState {
    pub fn label(self) -> (&'static str, StatusTone) {
        match self {
            Self::Checking => (tr!("正在恢复登录…"), StatusTone::Active),
            Self::Ready => (tr!("已登录"), StatusTone::Success),
            Self::Unavailable => (tr!("暂时无法验证登录"), StatusTone::Warning),
            Self::Reauthorize => (tr!("登录已失效"), StatusTone::Warning),
        }
    }
}

#[derive(Clone)]
pub enum Action {
    Add,
    Select(ItemId),
    Appearance(ItemId),
    Rename(ItemId),
    Retry(ItemId),
    Remove(ItemId),
    Login(ItemId, Uuid, Option<String>),
}

pub struct AccountList<'a> {
    pub items: &'a [Account],
    pub active: Option<ItemId>,
    pub add_focus: &'a FocusHandle,
    pub row_focus: &'a HashMap<ItemId, FocusHandle>,
    pub sessions: &'a HashMap<ItemId, SessionState>,
    pub surface: Hsla,
    pub backdrop: bool,
    pub scale: f32,
    pub actions: Dispatch<Action>,
}

impl AccountList<'_> {
    pub fn render(
        &self,
        layout: WorkspaceLayout,
        window: &mut Window,
        cx: &mut App,
    ) -> PageScaffold {
        let colors = palette(cx);
        let page = PageScaffold::new("accounts-page", tr!("账户管理"), DESKTOP_MAIN_PADDING)
            .actions(
                Button::labeled_icon("add-account", tr!("添加账户"), IconName::Plus)
                    .tile()
                    .variant(ButtonVariant::Primary)
                    .track_focus(self.add_focus)
                    .on_click(self.actions.click(Action::Add)),
            );

        if self.items.is_empty() {
            return page.body(empty(tr!("暂无账户，点击「添加账户」选择登录方式。"), cx));
        }

        let surface = self.surface;
        let selected_fill = panel_selection_fill(surface, colors);
        let items = self.items.iter().enumerate().map(|(index, account)| {
            let id = account.id;
            let current = self.active == Some(id);
            let session = self.sessions.get(&id).copied();
            let compact = layout.stack_account(self.scale)
                || (layout.compact && session == Some(SessionState::Unavailable));
            let selected = selection_amount(("account-row", id).into(), current, window, cx);
            let identity =
                row()
                    .w_full()
                    .min_w_0()
                    .child(head(account, SPACE_S12, window, cx))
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
            .padding(SPACE_S3, SPACE_S2)
            .track_focus(&self.row_focus[&id])
            .on_click(self.actions.click(Action::Select(id)));

            let fill = selected_fill.opacity(selected);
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
                .when_else(
                    cfg!(target_os = "android"),
                    // The divider stays a native top border, so the fill has its own layer.
                    |item| item.child(div().absolute().inset_0().bg(fill).g2(Curve::Control)),
                    |item| item.rounded(RADIUS_CONTROL).bg(fill),
                )
                .when(current, |item| {
                    item.child(
                        div()
                            .absolute()
                            .left(STROKE_SELECTION)
                            .top(gpui_kit::relative(0.3))
                            .bottom(gpui_kit::relative(0.3))
                            .w(STROKE_SELECTION)
                            .rounded_full()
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
                .child(self.account_actions(account, session, compact, cx))
        });
        let accounts = column()
            .gap_0()
            .id("account-list")
            .role(Role::List)
            .aria_label(tr!("账户列表"))
            .children(items);
        let count = self.items.len();
        let title = detail_section(self.backdrop, IconName::User, tr!("账户列表"), cx)
            .child(TEXT_CAPTION.apply(muted(tr_format!("共 {total} 项", total = count), cx)));

        page.body(
            panel_on(surface, cx)
                .p(if layout.compact { SPACE_S2 } else { SPACE_S4 })
                .gap_0()
                .child(title)
                .child(accounts),
        )
    }

    fn account_actions(
        &self,
        account: &Account,
        session: Option<SessionState>,
        compact: bool,
        cx: &mut App,
    ) -> gpui_kit::Div {
        let id = account.id;
        let colors = palette(cx);

        let action = |key: &'static str, label: &'static str, glyph| {
            Button::labeled_icon((key, id), label, glyph)
                .tile()
                .variant(ButtonVariant::Ghost)
                .padding(SPACE_S2, SPACE_S1)
                .min_width(if compact || key == "remove-account" {
                    SPACE_S0
                } else {
                    BUTTON_MEDIUM * 3.
                })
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
                let label = tr!("皮肤与披风");

                action("account-skin", label, IconName::Shirt)
                    .on_click(self.actions.click(Action::Appearance(id)))
            }))
            .children((account.kind == AccountKind::Offline).then(|| {
                action("rename-account", tr!("重命名"), IconName::Pencil)
                    .on_click(self.actions.click(Action::Rename(id)))
            }))
            .children((session == Some(SessionState::Unavailable)).then(|| {
                action(
                    "retry-account-session",
                    tr!("重试验证"),
                    IconName::RefreshCw,
                )
                .on_click(self.actions.click(Action::Retry(id)))
            }))
            .children((account.kind != AccountKind::Offline).then(|| {
                let uuid = account.uuid;
                let server = account.server.clone();

                action("sign-in-again", tr!("重新登录"), IconName::LogIn)
                    .on_click(self.actions.click(Action::Login(id, uuid, server)))
            }))
            .child(
                row()
                    .gap(SPACE_S2)
                    .child(div().w(STROKE_DIVIDER).h(ICON_MEDIUM).bg(colors.border))
                    .child(
                        action("remove-account", tr!("移除"), IconName::Trash)
                            .on_click(self.actions.click(Action::Remove(id))),
                    ),
            )
    }
}
