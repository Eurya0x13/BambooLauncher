//! Accounts on a scene. The current character stands in the open.
//! A strip below switches quickly. The side panel manages the rest.
use super::*;
use crate::design_system::{Continuous as _, Curve, search_field_on, sized_icon};
use crate::desktop::staging::stage_hover;
use crate::desktop::staging::{BOTTOM, TOP, chip, face, fit_title, stage_panel, units};
use crate::desktop::{home::Wings, widgets::empty, widgets::menu};
use bamboo_ui_home::layout::Layout;
use gpui_kit::{Div, FontWeight, MouseButton, px};

const STRIP: f32 = MEASURE_ACCOUNT_STRIP;
const SLOT: f32 = MEASURE_ACCOUNT_SLOT;
const PAD: f32 = logical::SPACE_S5;

/// The first slots of the strip. The current account always takes one.
fn quick(accounts: &[Account], active: Option<ItemId>, room: usize) -> Vec<&Account> {
    let current = accounts.iter().find(|item| Some(item.id) == active);
    let rest = accounts.iter().filter(|item| Some(item.id) != active);

    current.into_iter().chain(rest).take(room.max(1)).collect()
}

impl AppShell {
    pub(in crate::desktop) fn accounts_stage(
        &self,
        wings: Wings,
        chrome: Layout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let scale = wings.scale;
        let room = (chrome.height - chrome.header) / scale - TOP - BOTTOM;
        let open = (chrome.width - wings.inset * 2. - wings.right) / scale - 17.;
        let figure = (room - STRIP + 30.).min(680.);
        let center = (open + 160.) * 0.5;
        let character = self.stage_character(figure, window, cx);
        let identity = self.account_identity(wings, window, cx);
        let strip = self.account_strip(open, window, cx);
        let panel = stage_panel(cx).overflow_hidden();
        let panel = if self.accounts.listing {
            self.account_panel(panel, window, cx)
        } else {
            self.wardrobe_panel(panel, wings, room, cx)
        };
        let left = div()
            .absolute()
            .inset_0()
            .child(
                character
                    .absolute()
                    .left(px(wings.inset + (center - figure * 0.5) * scale))
                    .bottom(units(BOTTOM + STRIP - 24.)),
            )
            .child(
                identity
                    .absolute()
                    .left(px(wings.inset))
                    .top(units(TOP))
                    .w(px(wings.left)),
            )
            .child(
                strip
                    .absolute()
                    .left(px(wings.inset))
                    .bottom(units(BOTTOM))
                    .w(units(open))
                    .h(units(STRIP)),
            );
        let (slide, fade) = crate::desktop::page_scaffold::PageTurn::section(
            "accounts-section",
            self.accounts.listing,
            window,
            cx,
        );
        let right = div().absolute().inset_0().child(
            panel
                .absolute()
                .opacity(1. - 0.28 * fade)
                .right(px(wings.inset - 14. * scale * slide))
                .top(units(TOP))
                .w(px(wings.right))
                .h(units(room)),
        );

        div()
            .relative()
            .size_full()
            .child(self.enter_from(left, -1., cx))
            .child(self.enter_from(right, 1., cx))
    }

    fn account_identity(&self, wings: Wings, window: &Window, cx: &Context<Self>) -> Div {
        let c = palette(cx);
        let Some(account) = self.stage_account() else {
            return column().child(muted(tr!("还没有账户"), cx));
        };
        let id = account.id;
        let active = self.library.active_account == Some(id);
        let session = self.accounts.sessions.get(&id).copied();
        let eyebrow = row()
            .gap(ui_length(SPACE_S2))
            .h(ui_length(METRIC_ACCOUNT_BADGE))
            .text_size(ui_length(TEXT_BODY.size))
            .text_color(if active { c.accent } else { c.text_muted })
            .child(sized_icon(
                if active {
                    IconName::Check
                } else {
                    IconName::Eye
                },
                ICON_SMALL,
            ))
            .child(if active {
                tr!("当前角色")
            } else {
                tr!("正在查看")
            });
        let labels = [account.description()]
            .into_iter()
            .chain(self.look_labels());
        let action = |key: &'static str, label: &'static str, glyph: IconName| {
            face(
                key,
                label,
                (label_width(label), 38.),
                false,
                cx,
                move |_, _, _| {
                    row()
                        .justify_center()
                        .gap(ui_length(SPACE_S2))
                        .text_size(ui_length(TEXT_BODY.size))
                        .font_weight(FontWeight::MEDIUM)
                        .child(sized_icon(glyph, ICON_SMALL))
                        .child(label)
                },
            )
        };
        let dispatch = Dispatch::new(cx, Self::account_action);
        let select = (!active).then(|| {
            action("use-character", tr!("选用"), IconName::Check)
                .on_click(dispatch.click(Action::Select(id)))
        });
        let rename = (account.kind == AccountKind::Offline).then(|| {
            action("rename-character", tr!("重命名"), IconName::Pencil)
                .on_click(dispatch.click(Action::Rename(id)))
        });
        let login = matches!(session, Some(SessionState::Reauthorize)).then(|| {
            let login = Action::Login(id, account.uuid, account.server.clone());
            action("renew-character", tr!("重新登录"), IconName::LogIn)
                .on_click(dispatch.click(login))
        });
        let retry = matches!(session, Some(SessionState::Unavailable)).then(|| {
            action("retry-character", tr!("重试验证"), IconName::RefreshCw)
                .on_click(dispatch.click(Action::Retry(id)))
        });
        let reset = self.accounts.appearance.is_some().then(|| {
            action("reset-character-view", tr!("重置视角"), IconName::RotateCcw)
                .on_click(cx.listener(|view, _, _, cx| view.reset_character_view(cx)))
        });

        column()
            .gap_0()
            .items_start()
            .child(eyebrow)
            .child(fit_title(
                &account.name,
                wings.left / wings.scale,
                66.,
                window,
                cx,
            ))
            .child(
                row()
                    .flex_wrap()
                    .gap(ui_length(SPACE_S2))
                    .pt(ui_length(SPACE_S2))
                    .children(labels.map(|label| chip(cx).child(label)))
                    .children(session.map(|state| {
                        let (label, tone) = state.label();
                        status(label, tone, cx)
                    })),
            )
            .child(
                row()
                    .flex_wrap()
                    .gap(ui_length(SPACE_S2))
                    .pt(ui_length(SPACE_S4))
                    .children(select)
                    .children(login)
                    .children(retry)
                    .children(rename)
                    .children(reset),
            )
    }

    fn account_strip(&self, width: f32, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let c = palette(cx);
        let accounts = &self.library.accounts;
        let total = accounts.len();
        let free = width - 28. - 114. - 62.;
        let slots = (free / (SLOT + 9.)).floor() as usize;
        let picks: Vec<_> = quick(accounts, self.library.active_account, slots);
        let shown = self.stage_account().map(|account| account.id);
        let dispatch = Dispatch::new(cx, Self::account_action);
        let picks: Vec<_> = picks
            .into_iter()
            .map(|account| {
                let active = shown == Some(account.id);
                let current = self.library.active_account == Some(account.id);
                let avatar = bamboo_ui_accounts::head(account, px(36.), window, cx);
                let name = account.name.clone();
                let kind = account.kind.label();
                let label = tr_format!("切换到{}，{}", account.name, account.description());

                Button::animated(("quick-account", account.id), label, 200, move |f| {
                    let rest = if active {
                        c.surface_selected
                    } else {
                        c.surface_raised
                    };

                    row()
                        .relative()
                        .top(px(f.depth))
                        .w(units(SLOT))
                        .h(ui_length(METRIC_ACCOUNT_TILE))
                        .px(ui_length(SPACE_S3))
                        .gap(ui_length(SPACE_S3))
                        .bg(if active && !cfg!(target_os = "android") {
                            rest
                        } else {
                            rest.blend(stage_hover(c, f.hover))
                        })
                        .g2(Curve::Panel)
                        .child(div().flex_shrink_0().child(avatar))
                        .child(
                            column()
                                .gap_0()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(ui_length(TEXT_BODY.size))
                                        .line_height(ui_length(TEXT_BODY.line_height))
                                        .font_weight(FontWeight::MEDIUM)
                                        .child(name),
                                )
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(ui_length(TEXT_CAPTION.size))
                                        .line_height(ui_length(TEXT_CAPTION.line_height))
                                        .text_color(c.text_muted)
                                        .child(kind),
                                ),
                        )
                        .children(current.then(|| {
                            div()
                                .flex_shrink_0()
                                .text_color(c.accent)
                                .child(sized_icon(IconName::Check, ICON_SMALL))
                        }))
                })
                .selected_in_content(active)
                .on_click(dispatch.click(Action::Select(account.id)))
            })
            .collect();
        let listing = self.accounts.listing;
        let everyone = tr_format!("全部 {total}", total = total);
        let all = face(
            "all-accounts",
            everyone.clone(),
            (105., 62.),
            listing,
            cx,
            move |_, _, _| {
                row()
                    .justify_center()
                    .gap(ui_length(SPACE_S2))
                    .text_size(ui_length(TEXT_BODY.size))
                    .font_weight(FontWeight::MEDIUM)
                    .child(sized_icon(IconName::User, ICON_SMALL))
                    .child(everyone)
            },
        )
        .on_click(cx.listener(|view, _, _, cx| {
            view.accounts.listing = !view.accounts.listing;
            cx.notify();
        }));
        let add = face(
            "add-account-quick",
            tr!("添加账户"),
            (53., 62.),
            false,
            cx,
            |_, _, _| {
                row()
                    .justify_center()
                    .child(sized_icon(IconName::Plus, ICON_SMALL))
            },
        )
        .when(!listing, |button| {
            button.track_focus(&self.accounts.add_focus)
        })
        .on_click(dispatch.click(Action::Add));

        stage_panel(cx)
            .flex()
            .items_center()
            .px(ui_length(SPACE_S3))
            .gap(ui_length(SPACE_S2))
            .children(picks)
            .child(div().flex_1())
            .child(all)
            .child(add)
    }

    fn account_panel(&self, panel: Div, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let c = palette(cx);
        let accounts = &self.library.accounts;
        let dispatch = Dispatch::new(cx, Self::account_action);
        let close = Button::icon_only("close-account-list", tr!("返回衣柜"), IconName::Close)
            .variant(ButtonVariant::Ghost)
            .on_click(cx.listener(|view, _, _, cx| {
                view.accounts.listing = false;
                cx.notify();
            }));
        let add = Button::labeled_icon("add-account", tr!("添加账户"), IconName::Plus)
            .tile()
            .variant(ButtonVariant::Primary)
            .track_focus(&self.accounts.add_focus)
            .on_click(dispatch.click(Action::Add));
        let heading = row()
            .gap(ui_length(SPACE_COMPACT))
            .child(
                div()
                    .text_size(ui_length(TEXT_H2.size))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr!("账户")),
            )
            .child(TEXT_DETAIL.apply(muted(tr_format!("{} 个", accounts.len()), cx)))
            .child(div().flex_1())
            .child(add)
            .child(close);
        let search = search_field_on(
            "account-search",
            tr!("搜索玩家名称"),
            false,
            &self.accounts.query,
            c.surface_raised,
            cx,
        )
        .into_any_element();
        let filters = [
            (None, tr!("全部")),
            (Some(AccountKind::Microsoft), tr!("微软")),
            (Some(AccountKind::Offline), tr!("离线")),
            (Some(AccountKind::External), tr!("外置")),
        ]
        .into_iter()
        .enumerate()
        .filter_map(|(index, (kind, label))| {
            let count = accounts
                .iter()
                .filter(|item| kind.is_none_or(|kind| item.kind == kind))
                .count();
            let active = self.accounts.filter == kind;
            if count == 0 && !active && kind.is_some() {
                return None;
            }

            let label = format!("{label} {count}");
            let text = label.clone();
            let button = Button::animated(("account-filter", index), label, 180, move |f| {
                let fill = if active {
                    c.text
                } else {
                    c.surface_raised.blend(stage_hover(c, f.hover))
                };

                row()
                    .relative()
                    .top(px(f.depth))
                    .h(ui_length(BUTTON_SMALL))
                    .px(ui_length(SPACE_S3))
                    .bg(fill)
                    .g2(Curve::Control)
                    .text_size(ui_length(TEXT_BODY.size))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if active { c.canvas } else { c.text })
                    .child(text)
            })
            .selected_in_content(active)
            .on_click(cx.listener(move |view, _, _, cx| {
                view.accounts.filter = kind;
                cx.notify();
            }));

            Some(button)
        });
        let filters: Vec<_> = filters.collect();
        let query = self.accounts.query.read(cx).value().trim().to_lowercase();
        let visible: Vec<_> = accounts
            .iter()
            .filter(|item| self.accounts.filter.is_none_or(|kind| item.kind == kind))
            .filter(|item| item.name.to_lowercase().contains(&query))
            .collect();
        let message = if accounts.is_empty() {
            tr!("暂无账户，点击「添加账户」选择登录方式。")
        } else {
            tr!("没有符合条件的账户。")
        };
        let blank = visible
            .is_empty()
            .then(|| empty(message, cx).into_any_element());
        let rows: Vec<_> = visible
            .iter()
            .map(|account| self.account_line(account, window, cx))
            .collect();

        panel
            .flex()
            .flex_col()
            .gap(ui_length(SPACE_S3))
            .pt(units(PAD))
            .child(
                column()
                    .flex_shrink_0()
                    .gap(ui_length(SPACE_S3))
                    .px(units(PAD))
                    .child(heading)
                    .child(search)
                    .child(row().gap(ui_length(SPACE_S2)).children(filters)),
            )
            .child(
                column()
                    .id("account-list")
                    .role(Role::List)
                    .aria_label(tr!("账户列表"))
                    .gap_0()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(ui_length(SPACE_S3))
                    .pb(ui_length(SPACE_S3))
                    .children(blank)
                    .children(rows),
            )
    }

    fn account_line(&self, account: &Account, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let c = palette(cx);
        let id = account.id;
        let current = self.library.active_account == Some(id);
        let session = self.accounts.sessions.get(&id).copied();
        let dispatch = Dispatch::new(cx, Self::account_action);
        let avatar = bamboo_ui_accounts::head(account, px(34.), window, cx);
        let name = account.name.clone();
        let (detail, tone) = match session {
            Some(state) if state != SessionState::Ready => {
                let (label, tone) = state.label();
                (label.to_owned(), tone.color(c))
            }
            _ => (account.description(), c.text_muted),
        };
        let label = tr_format!("切换到{}，{}", account.name, account.description());
        let choose = Button::animated(("choose-account", id), label, 160, move |f| {
            let fill = if current {
                c.surface_selected
            } else {
                c.surface_hover.opacity(f.hover)
            };

            row()
                .w_full()
                .h(ui_length(METRIC_ACCOUNT_ROW))
                .px(ui_length(SPACE_COMPACT))
                .pr(ui_length(if current {
                    METRIC_ACCOUNT_CURRENT
                } else {
                    SPACE_S12
                }))
                .gap(ui_length(SPACE_S3))
                .bg(fill)
                .g2(Curve::Control)
                .child(div().flex_shrink_0().child(avatar))
                .child(
                    column()
                        .gap_0()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .truncate()
                                .text_size(ui_length(TEXT_BODY.size))
                                .line_height(ui_length(TEXT_BODY.line_height))
                                .font_weight(FontWeight::MEDIUM)
                                .child(name),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_size(ui_length(TEXT_CAPTION.size))
                                .line_height(ui_length(TEXT_CAPTION.line_height))
                                .text_color(tone)
                                .child(detail),
                        ),
                )
        })
        .full_width()
        .selected_in_content(current)
        .track_focus(&self.accounts.row_focus[&id])
        .on_click(dispatch.click(Action::Select(id)));
        let login = Action::Login(id, account.uuid, account.server.clone());
        let renew = (session == Some(SessionState::Reauthorize)).then(|| {
            Button::new(("renew-account", id), tr!("重新登录"))
                .tile()
                .size(ControlSize::Small)
                .on_click(dispatch.click(login.clone()))
        });
        let used = (current && renew.is_none()).then(|| {
            row()
                .gap(ui_length(SPACE_TIGHT))
                .text_size(ui_length(TEXT_LABEL.size))
                .text_color(c.accent)
                .child(sized_icon(IconName::Check, ICON_INLINE))
                .child(tr!("使用中"))
        });
        let more = Button::icon_only(("account-actions", id), tr!("更多操作"), IconName::Ellipsis)
            .size(ControlSize::Small)
            .variant(ButtonVariant::Ghost);
        let mut actions = Vec::new();
        if account.kind != AccountKind::External {
            actions.push((tr!("皮肤与披风"), IconName::Shirt, Action::Appearance(id)));
        }

        if account.kind == AccountKind::Offline {
            actions.push((tr!("重命名"), IconName::Pencil, Action::Rename(id)));
        } else {
            actions.push((tr!("重新登录"), IconName::LogIn, login));
        }

        if session == Some(SessionState::Unavailable) {
            actions.push((tr!("重试验证"), IconName::RefreshCw, Action::Retry(id)));
        }

        actions.push((tr!("移除"), IconName::Trash, Action::Remove(id)));
        let owner = cx.weak_entity();
        let more = menu::attach(
            ("account-menu", id),
            more,
            MouseButton::Left,
            account.name.clone(),
            move |popup, cx| {
                actions
                    .into_iter()
                    .enumerate()
                    .map(|(index, (label, glyph, action))| {
                        let owner = owner.clone();
                        let destructive = matches!(action, Action::Remove(_));

                        menu::entry(
                            index,
                            label,
                            glyph,
                            destructive,
                            popup.clone(),
                            cx,
                            move |window, cx| {
                                let _ = owner.update(cx, |view, cx| {
                                    view.account_action(action.clone(), window, cx);
                                });
                            },
                        )
                    })
                    .collect()
            },
        );

        div()
            .relative()
            .flex_shrink_0()
            .py(ui_length(SPACE_MICRO))
            .child(choose)
            .child(
                row()
                    .absolute()
                    .right(units(8.))
                    .top_0()
                    .h_full()
                    .gap(ui_length(SPACE_S2))
                    .children(used)
                    .child(
                        row()
                            .gap(ui_length(SPACE_S2))
                            .block_mouse_except_scroll()
                            .children(renew)
                            .child(more),
                    ),
            )
    }
}

/// Faces need a fixed width. Chinese labels are square, Latin ones are narrower.
fn label_width(label: &str) -> f32 {
    let text: f32 = label
        .chars()
        .map(|c| if c.is_ascii() { 7.8 } else { 14. })
        .sum();

    text + 52.
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_keeps_the_current_account_first() {
        let account = |id: usize| Account {
            id: id as ItemId,
            name: id.to_string(),
            uuid: Uuid::nil(),
            kind: AccountKind::Offline,
            server: None,
        };
        let accounts: Vec<_> = (0..5).map(account).collect();
        let names = |active: usize, room| {
            quick(&accounts, Some(accounts[active].id), room)
                .iter()
                .map(|item| item.name.clone())
                .collect::<Vec<_>>()
        };

        assert_eq!(names(3, 3), ["3", "0", "1"]);
        assert_eq!(names(0, 0), ["0"]);
    }
}
