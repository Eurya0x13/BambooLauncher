//! Character preview, quick account switcher and the wardrobe or account list.
use super::*;
use crate::design_system::{Continuous as _, Curve, sized_icon};
use crate::desktop::staging::{ToolbarSearch, counted_filter};
use crate::desktop::staging::{chip, fit_title, measured_stage_title, units};
use crate::desktop::widgets::{empty, menu};
use bamboo_ui_accounts::layout::Layout;
use bamboo_ui_home::layout::Layout as Chrome;
use bamboo_ui_widgets::list::ListRow;
use gpui_kit::{Div, MouseButton, px};

/// The first slots of the strip. The current account always takes one.
fn quick(accounts: &[Account], active: Option<ItemId>, room: usize) -> Vec<&Account> {
    let current = accounts.iter().find(|item| Some(item.id) == active);
    let rest = accounts.iter().filter(|item| Some(item.id) != active);

    current.into_iter().chain(rest).take(room).collect()
}

impl AppShell {
    pub(in crate::desktop) fn accounts_stage(
        &self,
        chrome: Chrome,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        if self.library.accounts.is_empty() {
            let dispatch = Dispatch::new(cx, Self::account_action);
            let add = Button::labeled_icon("add-account", tr!("添加账户"), IconName::Plus)
                .variant(ButtonVariant::Primary)
                .track_focus(&self.accounts.add_focus)
                .on_click(dispatch.click(Action::Add));
            let (title, _) = measured_stage_title(tr!("还没有账户"), window, cx);

            return div().size_full().child(
                column()
                    .id("accounts-empty")
                    .size_full()
                    .px(px(chrome.inset))
                    .child(
                        column()
                            .min_h(px(chrome.height - chrome.header))
                            .flex_none()
                            .justify_center()
                            .items_center()
                            .gap(ui_length(SPACE_S4))
                            .child(title)
                            .child(add),
                    )
                    .map(crate::design_system::elastic_viewport),
            );
        }

        let scale = self.appearance.ui_scale();
        let width = (chrome.width - chrome.inset * 2.) / scale;
        let metrics = Layout::new(width, (chrome.height - chrome.header) / scale);
        let character = self.stage_character(metrics.figure, window, cx);
        let identity = self.account_identity(metrics, window, cx);
        let strip = self.account_strip(metrics, window, cx);
        let preview = div()
            .relative()
            .flex_none()
            .w(units(metrics.left))
            .h(units(metrics.preview))
            .child(
                character
                    .absolute()
                    .left(units(metrics.figure_left))
                    .bottom(units(metrics.figure_bottom)),
            )
            .child(
                div()
                    .id("account-identity")
                    .absolute()
                    .top_0()
                    .bottom(units(metrics.strip + logical::SPACE_S1))
                    .w(units(metrics.identity))
                    .child(identity)
                    .map(crate::design_system::elastic_viewport),
            )
            .child(strip.absolute().bottom_0().w_full().h(units(metrics.strip)))
            .when(
                metrics.stacked && self.accounts.appearance.is_some(),
                |area| {
                    // Identity actions scroll independently in the stacked layout.
                    // Keep reset visible at the outer edge of the character canvas.
                    let reset = Button::icon_only(
                        "reset-character-view",
                        tr!("重置视角"),
                        IconName::RotateCcw,
                    )
                    .variant(ButtonVariant::Outline)
                    .on_click(cx.listener(|view, _, _, cx| view.reset_character_view(cx)));

                    area.child(div().absolute().right_0().top_0().child(reset))
                },
            );

        let panel = div()
            .bg(self.appearance.workspace_surface(cx))
            .g2(Curve::Group)
            .overflow_hidden();
        let panel = if self.accounts.view == AccountView::List {
            self.account_panel(panel, metrics, window, cx)
        } else {
            self.wardrobe_panel(panel, metrics, cx)
        };
        let transition = crate::desktop::page_scaffold::PageTransition::section(
            "accounts-section",
            self.accounts.view == AccountView::List,
            window,
            cx,
        );
        let panel = transition
            .apply(panel)
            .flex_none()
            .w(units(metrics.panel))
            .h(units(metrics.panel_height));
        let frame = div().relative().size_full().overflow_hidden();
        if metrics.stacked {
            let workspace = div().size_full().child(
                column()
                    .id("accounts-workspace")
                    .track_scroll(&self.accounts.workspace)
                    .size_full()
                    .overflow_y_scroll()
                    .px(px(chrome.inset))
                    .py(units(metrics.top))
                    .gap(ui_length(SPACE_S3))
                    .child(preview)
                    .child(panel)
                    .map(|body| {
                        crate::design_system::elastic_scroll(&self.accounts.workspace, body)
                    }),
            );
            return frame.child(workspace);
        }

        let left = div()
            .absolute()
            .left(px(chrome.inset))
            .top(units(metrics.top))
            .child(preview);
        let right = div()
            .absolute()
            .right(px(chrome.inset))
            .top(units(metrics.top))
            .child(panel);
        frame.child(left).child(right)
    }

    pub(in crate::desktop) fn step_back_account(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(panel) = self.accounts.view.back() else {
            return false;
        };
        self.set_account_view(panel, window, cx);
        true
    }

    pub(super) fn set_account_view(
        &mut self,
        panel: AccountView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let previous = std::mem::replace(&mut self.accounts.view, panel);
        let list = panel == AccountView::List;
        self.accounts
            .workspace
            .scroll_to_top_of_item(usize::from(list));

        if list
            && let AccountView::Preview(id) = previous
            && let Some(account) = self.library.accounts.iter().find(|item| item.id == id)
        {
            self.focus_account(account.uuid, window, cx);
        } else {
            self.page_focus.focus(window, cx);
        }
        cx.notify();
    }

    fn account_identity(&self, metrics: Layout, window: &Window, cx: &Context<Self>) -> Div {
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
            .text_color(if active { c.accent_ink } else { c.text_muted })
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
            Button::labeled_icon(key, label, glyph)
                .when(metrics.compact, |button| button.padding(SPACE_S2, SPACE_S1))
        };
        let dispatch = Dispatch::new(cx, Self::account_action);
        let select = (!active).then(|| {
            action("use-character", tr!("选用"), IconName::Check)
                .variant(ButtonVariant::Primary)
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
        let reset = (!metrics.stacked && self.accounts.appearance.is_some()).then(|| {
            action("reset-character-view", tr!("重置视角"), IconName::RotateCcw)
                .on_click(cx.listener(|view, _, _, cx| view.reset_character_view(cx)))
        });

        column()
            .gap_0()
            .items_start()
            .child(eyebrow)
            .child(fit_title(
                &account.name,
                metrics.identity,
                if metrics.compact {
                    TEXT_H1.line_height.into()
                } else {
                    TEXT_HERO.line_height.into()
                },
                window,
                cx,
            ))
            .child(
                row()
                    .flex_wrap()
                    .gap(ui_length(SPACE_S2))
                    .pt(ui_length(SPACE_S2))
                    .children(labels.map(|label| chip(cx).max_w_full().truncate().child(label)))
                    .children(session.map(|state| {
                        let (label, tone) = state.label();
                        status(label, tone, cx)
                    })),
            )
            .child(
                row()
                    .flex_wrap()
                    .gap(ui_length(SPACE_S2))
                    .pt(ui_length(if metrics.compact { SPACE_S2 } else { SPACE_S4 }))
                    .children(select)
                    .children(login)
                    .children(retry)
                    .children(rename)
                    .children(reset),
            )
    }

    fn account_strip(&self, metrics: Layout, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let accounts = &self.library.accounts;
        let total = accounts.len();
        let button = if metrics.compact {
            f32::from(BUTTON_MEDIUM)
        } else {
            logical::METRIC_ACCOUNT_TILE
        };
        let all_width = logical::METRIC_ACCOUNT_NAME;
        let add_width = f32::from(BUTTON_MEDIUM.max(CONTROL_MIN_TARGET));
        let (slots, slot) = metrics.slots(all_width + add_width, total);
        let portraits = slot < MEASURE_ACCOUNT_SLOT;
        let picks: Vec<_> = quick(accounts, self.library.active_account, slots);
        let shown = self.stage_account().map(|account| account.id);
        let dispatch = Dispatch::new(cx, Self::account_action);
        let picks: Vec<_> = picks
            .into_iter()
            .map(|account| {
                let active = shown == Some(account.id);
                let current = self.library.active_account == Some(account.id);
                let size = if metrics.compact {
                    METRIC_AVATAR_SMALL
                } else {
                    METRIC_TILE_ART
                };
                let avatar = bamboo_ui_accounts::head(
                    account,
                    size * self.appearance.ui_scale(),
                    window,
                    cx,
                );
                let name = account.name.clone();
                let kind = account.kind.label();
                let label = tr_format!("切换到{}，{}", account.name, account.description());

                bamboo_ui_widgets::card::Portrait {
                    width: slot,
                    height: button,
                    compact: metrics.compact,
                    portrait_only: portraits,
                    active,
                    current,
                }
                .button(("quick-account", account.id), label, avatar, name, kind, cx)
                .on_click(dispatch.click(Action::Select(account.id)))
            })
            .collect();
        let listing = self.accounts.view == AccountView::List;
        let everyone = tr_format!("全部 {total}", total = total);
        let all = Button::labeled_icon("all-accounts", everyone, IconName::User)
            .padding(SPACE_S2, SPACE_S1)
            .full_width()
            .selected(listing)
            .on_click(cx.listener(move |view, _, window, cx| {
                let next = if listing {
                    AccountView::Current
                } else {
                    AccountView::List
                };
                view.set_account_view(next, window, cx);
            }));
        let add = Button::icon_only("add-account-quick", tr!("添加账户"), IconName::Plus)
            .when(!listing, |button| {
                button.track_focus(&self.accounts.add_focus)
            })
            .on_click(dispatch.click(Action::Add));

        div()
            .bg(self.appearance.workspace_surface(cx))
            .g2(Curve::Group)
            .occlude()
            .flex()
            .items_center()
            .px(ui_length(SPACE_S3))
            .gap(ui_length(SPACE_S2))
            .child(
                row()
                    .min_w_0()
                    .flex_1()
                    .gap(ui_length(SPACE_S2))
                    .children(picks),
            )
            .child(div().flex_none().w(units(all_width)).child(all))
            .child(add)
    }

    fn account_panel(
        &self,
        panel: Div,
        metrics: Layout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let accounts = &self.library.accounts;
        let dispatch = Dispatch::new(cx, Self::account_action);
        let close = Button::icon_only("close-account-list", tr!("返回衣柜"), IconName::Close)
            .variant(ButtonVariant::Ghost)
            .on_click(cx.listener(|view, _, window, cx| {
                view.step_back_account(window, cx);
            }));
        let add = if metrics.compact {
            Button::icon_only("add-account", tr!("添加账户"), IconName::Plus)
        } else {
            Button::labeled_icon("add-account", tr!("添加账户"), IconName::Plus)
        }
        .variant(ButtonVariant::Primary)
        .track_focus(&self.accounts.add_focus)
        .on_click(dispatch.click(Action::Add));
        let gap = if metrics.compact { SPACE_S2 } else { SPACE_S3 };
        let padding = if metrics.compact { SPACE_S3 } else { SPACE_S5 };
        let heading = row()
            .gap(ui_length(SPACE_S1))
            .child(TEXT_H2.apply_title(div().min_w_0().truncate().child(tr!("账户"))))
            .when(!metrics.compact, |r| {
                r.child(TEXT_DETAIL.apply(muted(tr_format!("{} 个", accounts.len()), cx)))
            })
            .child(div().flex_1())
            .child(add)
            .child(close);
        let search =
            ToolbarSearch::new("account-search", tr!("搜索玩家名称"), &self.accounts.query)
                .render(false);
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

            let button = counted_filter(("account-filter", index), label, count, active).on_click(
                cx.listener(move |view, _, _, cx| {
                    view.accounts.filter = kind;
                    cx.notify();
                }),
            );

            Some(button)
        });
        let filters: Vec<_> = filters.collect();
        let query = self.accounts.query.read(cx).value().trim().to_lowercase();
        let visible = accounts
            .iter()
            .filter(|item| self.accounts.matches(item, &query));
        let rows: Vec<_> = visible
            .map(|account| self.account_line(account, metrics.compact, window, cx))
            .collect();
        let blank = rows
            .is_empty()
            .then(|| empty(tr!("没有符合条件的账户。"), cx));

        panel
            .flex()
            .flex_col()
            .gap(ui_length(gap))
            .pt(ui_length(padding))
            .child(
                column()
                    .flex_shrink_0()
                    .gap(ui_length(gap))
                    .px(ui_length(padding))
                    .child(heading)
                    .child(search),
            )
            .child(
                column()
                    .id("account-list")
                    .role(Role::List)
                    .aria_label(tr!("账户列表"))
                    .gap_0()
                    .flex_1()
                    .min_h_0()
                    .px(ui_length(padding))
                    .pb(ui_length(padding))
                    .when(filters.len() > 1, |body| {
                        // Let the first row expand and show focus above the scroll edge.
                        let ring = STROKE_FOCUS + STROKE_FOCUS_OFFSET;
                        body.mt(-ring).pt(ring).child(
                            row()
                                .flex_none()
                                .flex_wrap()
                                .gap(ui_length(SPACE_S2))
                                .pb(ui_length(gap))
                                .children(filters),
                        )
                    })
                    .children(blank)
                    .children(rows)
                    .map(crate::design_system::elastic_viewport),
            )
    }

    fn account_line(
        &self,
        account: &Account,
        compact: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let c = palette(cx);
        let id = account.id;
        let current = self.library.active_account == Some(id);
        let selection = crate::design_system::selection_amount(
            ("account-selection", id).into(),
            current,
            window,
            cx,
        );
        let session = self.accounts.sessions.get(&id).copied();
        let dispatch = Dispatch::new(cx, Self::account_action);
        let avatar = bamboo_ui_accounts::head(
            account,
            METRIC_TILE_ART * self.appearance.ui_scale(),
            window,
            cx,
        );
        let name = account.name.clone();
        let (detail, tone) = match session {
            Some(state) if state != SessionState::Ready => {
                let (label, tone) = state.label();
                (label.to_owned(), tone.color(c))
            }
            _ => (account.description(), c.text_muted),
        };
        let label = tr_format!("切换到{}，{}", account.name, account.description());
        let text = ListRow::summary(Some(name), Some(detail), tone);
        let choose = ListRow::with_artwork(
            ("choose-account", id),
            label,
            current,
            avatar,
            text,
            METRIC_ACCOUNT_ROW,
            c,
        )
        .track_focus(&self.accounts.row_focus[&id])
        .on_click(dispatch.click(Action::Select(id)));
        let login = Action::Login(id, account.uuid, account.server.clone());
        let renew = (!compact && session == Some(SessionState::Reauthorize)).then(|| {
            Button::new(("renew-account", id), tr!("重新登录"))
                .tile()
                .size(ControlSize::Small)
                .on_click(dispatch.click(login.clone()))
        });
        let used = (current && renew.is_none()).then(|| {
            row()
                .opacity(selection)
                .gap(ui_length(SPACE_TIGHT))
                .text_size(ui_length(TEXT_LABEL.size))
                .text_color(c.text)
                .child(sized_icon(IconName::Check, ICON_INLINE))
                .when(!compact, |row| row.child(tr!("使用中")))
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

        div().flex_none().py(ui_length(SPACE_MICRO)).child(
            row()
                .gap(ui_length(SPACE_S1))
                .pr(ui_length(SPACE_S1))
                .when(selection > 0., |row| {
                    row.bg(c.surface_selected.opacity(selection))
                        .g2(Curve::Control)
                })
                .child(div().flex_1().min_w_0().child(choose))
                .children(used)
                .children(renew)
                .child(more),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_returns_to_the_list_before_leaving_the_account_page() {
        let preview = AccountView::Preview(7);
        assert_eq!(preview.back(), Some(AccountView::List));
        assert_eq!(AccountView::List.back(), Some(AccountView::Current));
        assert!(AccountView::Current.back().is_none());
    }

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
        assert!(names(0, 0).is_empty());
    }
}
