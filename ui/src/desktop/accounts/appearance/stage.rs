//! The character on a scene and the wardrobe beside it.
use super::*;
use crate::desktop::home::Wings;
use crate::desktop::staging::{stage_action, units};
use bamboo_ui_accounts::head;
use gpui_kit::{Div, FontWeight};

const PAD: f32 = logical::SPACE_S5;

impl Form {
    fn changed(&self) -> bool {
        self.pending.is_some() || self.trying_cape.is_some()
    }

    fn custom_skin(&self) -> bool {
        match &self.data {
            Some(Data::Offline(model)) => model.is_some(),
            Some(Data::Online(wardrobe)) => wardrobe.active_model().is_some(),
            None => false,
        }
    }
}

impl AppShell {
    pub(in crate::desktop) fn stage_account(&self) -> Option<&Account> {
        let find = |id: ItemId| self.library.accounts.iter().find(|item| item.id == id);

        self.accounts
            .subject
            .and_then(find)
            .or_else(|| self.library.selected_account())
    }

    /// Keep the figure in step with the account that the scene presents.
    pub(in crate::desktop) fn sync_character(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !matches!(self.route, Route::Accounts | Route::Skins) {
            return;
        }

        let shown = self.accounts.appearance.as_ref().map(|form| form.uuid);
        let Some((id, uuid, kind)) = self
            .stage_account()
            .map(|account| (account.id, account.uuid, account.kind))
        else {
            self.accounts.appearance = None;
            return;
        };

        if kind == AccountKind::External {
            self.accounts.appearance = None;
        } else if shown != Some(uuid) && self.prepare_appearance(id, window, cx) {
            self.prime_appearance(cx);
        }
    }

    pub(in crate::desktop) fn reset_character_view(&mut self, cx: &mut Context<Self>) {
        if let Some(form) = self.skin_form() {
            form.player.update(cx, |player, cx| player.reset_view(cx));
        }
    }

    pub(in crate::desktop::accounts) fn look_labels(&self) -> Vec<String> {
        let Some(form) = &self.accounts.appearance else {
            return Vec::new();
        };
        if form.current.is_none() {
            return Vec::new();
        }

        let skin = match form.pending.and_then(|index| form.tiles.get(index)) {
            Some(tile) => tr_format!("试穿 {}", tile.name),
            None if form.custom_skin() => tr!("自定义皮肤").to_owned(),
            None => tr!("默认皮肤").to_owned(),
        };
        let cape = form.selected_cape().and_then(|id| match &form.data {
            Some(Data::Online(wardrobe)) => wardrobe
                .capes
                .iter()
                .find(|cape| cape.id == id)
                .map(|cape| cape.alias.clone()),
            _ => form
                .local_capes
                .iter()
                .find(|cape| cape.0 == id)
                .map(|cape| cape.1.clone()),
        });

        vec![skin, cape.unwrap_or_else(|| tr!("未使用披风").to_owned())]
    }

    /// The figure is a square whose middle carries the body.
    pub(in crate::desktop::accounts) fn stage_character(
        &self,
        side: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let frame = div()
            .size(units(side))
            .flex()
            .items_center()
            .justify_center();
        let Some(form) = &self.accounts.appearance else {
            let account = self.stage_account();
            return frame.children(account.map(|account| {
                let size = units(200.).to_pixels(window.rem_size());
                head(account, size, window, cx)
            }));
        };

        if form.current.is_none() && form.pending.is_none() {
            return frame.children(
                form.refreshing
                    .then(|| loading_spinner(ICON_MEDIUM, cx).into_any_element()),
            );
        }

        form.player
            .update(cx, |player, cx| player.set_portrait(Some(side), cx));
        frame.child(form.player.clone())
    }

    pub(in crate::desktop::accounts) fn wardrobe_panel(
        &self,
        panel: Div,
        wings: Wings,
        room: f32,
        cx: &Context<Self>,
    ) -> Div {
        let heading = |hint: &'static str| {
            row()
                .justify_between()
                .h(ui_length(BUTTON_SMALL))
                .child(
                    div()
                        .text_size(ui_length(TEXT_H2.size))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(tr!("衣柜")),
                )
                .child(TEXT_CAPTION.apply(muted(hint, cx)))
        };
        let panel = panel
            .flex()
            .flex_col()
            .p(units(PAD))
            .gap(ui_length(SPACE_S3));
        let Some(form) = &self.accounts.appearance else {
            let message = if self.stage_account().is_some() {
                tr!("外置账户的皮肤和披风由对应的皮肤站管理。")
            } else {
                tr!("暂无账户，点击「添加账户」选择登录方式。")
            };
            return panel.child(heading("")).child(muted(message, cx));
        };
        let failed = form.stale && !form.refreshing;
        let error = form.error.clone().map(|error| {
            row()
                .gap(SPACE_S2)
                .child(
                    status(error, StatusTone::Danger, cx)
                        .flex_1()
                        .min_w_0()
                        .line_clamp(2),
                )
                .children(failed.then(|| {
                    Button::new("reload-skin", tr!("重试"))
                        .tile()
                        .size(ControlSize::Small)
                        .on_click(cx.listener(|view, _, _, cx| view.load_appearance(None, cx)))
                }))
        });
        let hint = if form.refreshing {
            tr!("正在同步外观…")
        } else if form.online {
            tr!("保存后会修改微软账户的皮肤")
        } else {
            tr!("点击试穿，保存后生效")
        };
        let used = PAD * 2. + 30. + 50. + 12. * 3.;
        let used = used + if error.is_some() { 48. } else { 0. };
        let width = wings.right / wings.scale - PAD * 2. - 2.;
        let libraries = self.libraries(form, width, room - used, true, cx);

        panel
            .child(heading(hint))
            .children(error)
            .child(
                div()
                    .id("wardrobe-libraries")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(libraries),
            )
            .child(self.wardrobe_actions(form, cx))
    }

    fn wardrobe_actions(&self, form: &Form, cx: &Context<Self>) -> Div {
        let locked = form.write_locked() || form.loading_gallery;
        let changed = form.changed();
        let undo = if changed {
            Some((tr!("还原"), false))
        } else {
            form.custom_skin().then_some((tr!("恢复默认皮肤"), true))
        };
        let save = if form.online {
            tr!("上传外观")
        } else {
            tr!("保存外观")
        };

        row()
            .flex_shrink_0()
            .gap(ui_length(SPACE_COMPACT))
            .children(undo.map(|(label, reset)| {
                Button::new("undo-look", label)
                    .tile()
                    .variant(ButtonVariant::Outline)
                    .fill_height(METRIC_MENU_ROW)
                    .state(ButtonState::disabled_if(reset && locked || form.busy))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        if reset {
                            view.load_appearance(Some(Change::Reset), cx);
                        } else {
                            view.undo_look(cx);
                        }
                    }))
            }))
            .child(
                div().flex_1().child(
                    stage_action("save-look", save, true, changed && !locked, cx)
                        .state(ButtonState::disabled_if(!changed || locked))
                        .on_click(cx.listener(|view, _, _, cx| view.save_look(cx))),
                ),
            )
    }

    fn undo_look(&mut self, cx: &mut Context<Self>) {
        let Some(form) = self.skin_form().filter(|form| !form.busy) else {
            return;
        };

        form.trying_cape = None;
        if form.pending.is_some() {
            form.preview_skin(None, cx);
        } else {
            form.sync_player(cx);
            cx.notify();
        }
    }

    fn save_look(&mut self, cx: &mut Context<Self>) {
        let Some(form) = self.skin_form().filter(|form| !form.write_locked()) else {
            return;
        };
        let skin = form
            .pending
            .and_then(|index| form.tiles.get(index))
            .map(|tile| tile.preview.skin.clone());
        let cape = form.trying_cape;

        if let Some(skin) = skin {
            form.cape_next = cape.is_some();
            self.load_appearance(Some(Change::Upload(skin)), cx);
        } else if let Some(id) = cape {
            self.toggle_cape(id, cx);
        }
    }
}
