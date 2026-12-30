//! Interactive character portrait and wardrobe.
use super::*;
use crate::desktop::staging::units;
use bamboo_ui_accounts::head;
use bamboo_ui_accounts::layout::Layout;
use gpui_kit::Div;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Portrait {
    Model,
    Loading,
    Avatar,
}

impl Portrait {
    fn resolve(has_skin: bool, trying: bool, refreshing: bool) -> Self {
        if has_skin || trying {
            Self::Model
        } else if refreshing {
            Self::Loading
        } else {
            Self::Avatar
        }
    }
}

impl Form {
    fn portrait(&self) -> Portrait {
        Portrait::resolve(
            self.current.is_some(),
            self.pending.is_some(),
            self.refreshing,
        )
    }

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
        if let AccountView::Preview(id) = self.accounts.view
            && let Some(item) = self.library.accounts.iter().find(|item| item.id == id)
        {
            return Some(item);
        }

        self.library.selected_account()
    }

    /// Keep the portrait in sync while previewing another account.
    pub(in crate::desktop) fn sync_character(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
        match form.portrait() {
            Portrait::Loading => return Vec::new(),
            Portrait::Avatar => return vec![tr!("暂时无法预览皮肤").to_owned()],
            Portrait::Model => {}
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

    pub(in crate::desktop::accounts) fn can_reset_character(&self) -> bool {
        self.accounts
            .appearance
            .as_ref()
            .is_some_and(|form| form.portrait() == Portrait::Model)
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
        let Some(form) = self
            .accounts
            .appearance
            .as_ref()
            .filter(|form| form.portrait() != Portrait::Avatar)
        else {
            let account = self.stage_account();
            return frame.children(account.map(|account| {
                let size = units(side * 0.4).to_pixels(window.rem_size());
                head(account, size, window, cx)
            }));
        };

        if form.portrait() == Portrait::Loading {
            return frame.child(loading_spinner(ICON_MEDIUM, cx));
        }

        form.player
            .update(cx, |player, cx| player.set_portrait(side, cx));
        frame.child(form.player.clone())
    }

    pub(in crate::desktop::accounts) fn wardrobe_panel(
        &self,
        panel: Div,
        metrics: Layout,
        cx: &Context<Self>,
    ) -> Div {
        let compact = metrics.compact;
        let pad = if compact { SPACE_S3 } else { SPACE_S5 };
        let gap = if compact { SPACE_S1 } else { SPACE_S3 };
        let footer = BUTTON_MEDIUM;
        let heading = |hint: &'static str| {
            row()
                .justify_between()
                .flex_none()
                .gap(ui_length(SPACE_S2))
                .h(ui_length(BUTTON_SMALL))
                .child(TEXT_H2.apply_title(div().flex_none().child(tr!("衣柜"))))
                .child(TEXT_CAPTION.apply(muted(hint, cx).min_w_0().truncate()))
        };
        let panel = panel
            .flex()
            .flex_col()
            .p(ui_length(pad))
            .gap(ui_length(gap));
        let Some(form) = &self.accounts.appearance else {
            let message = tr!("外置账户的皮肤和披风由对应的皮肤站管理。");
            return panel.child(heading("")).child(muted(message, cx));
        };
        let failed = form.stale && !form.refreshing;
        let error = form
            .error
            .clone()
            .or_else(|| failed.then(|| tr!("暂时无法预览皮肤").to_owned()))
            .map(|error| {
                row()
                    .gap(ui_length(SPACE_S2))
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
        let mut used = pad * 2. + footer + gap;
        if error.is_some() {
            used += SPACE_S12 + gap;
        }
        let width = metrics.panel - f32::from(pad * 2.);
        let room = metrics.panel_height - f32::from(used);
        let with_title = room - f32::from(BUTTON_SMALL + gap);
        // A phone gives the title's row to larger previews.
        let inline = compact || with_title < grid::minimum_pair_height();
        let height = if inline { room } else { with_title };
        let libraries = self.libraries(form, width, height, inline.then_some(hint), cx);

        panel
            .when(!inline, |el| el.child(heading(hint)))
            .children(error)
            .child(
                div()
                    .id("wardrobe-libraries")
                    .flex_1()
                    .min_h_0()
                    .child(libraries)
                    .map(crate::design_system::elastic_viewport),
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
            .gap(ui_length(SPACE_S2))
            .children(undo.map(|(label, reset)| {
                let button = Button::new("undo-look", label)
                    .full_width()
                    .state(ButtonState::disabled_if(
                        reset && locked || form.busy && !form.refreshing,
                    ))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        if reset {
                            view.load_appearance(Some(Change::Reset), cx);
                        } else {
                            view.undo_look(cx);
                        }
                    }));

                div().flex_1().min_w_0().child(button)
            }))
            .child(
                div().flex_1().min_w_0().child(
                    Button::labeled_icon("save-look", save, IconName::Check)
                        .loading_label(save)
                        .variant(ButtonVariant::Primary)
                        .full_width()
                        .state(if changed && form.busy && !form.refreshing {
                            ButtonState::Loading
                        } else {
                            ButtonState::disabled_if(!changed || locked)
                        })
                        .on_click(cx.listener(|view, _, _, cx| view.save_look(cx))),
                ),
            )
    }

    fn undo_look(&mut self, cx: &mut Context<Self>) {
        let Some(form) = self
            .skin_form()
            .filter(|form| !form.busy || form.refreshing)
        else {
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

#[cfg(test)]
mod portrait_tests {
    use super::Portrait;

    #[test]
    fn failed_sync_only_replaces_an_empty_portrait() {
        assert_eq!(Portrait::resolve(false, false, false), Portrait::Avatar);
        assert_eq!(Portrait::resolve(false, false, true), Portrait::Loading);
        for refreshing in [true, false] {
            assert_eq!(Portrait::resolve(true, false, refreshing), Portrait::Model);
            assert_eq!(Portrait::resolve(false, true, refreshing), Portrait::Model);
        }
    }
}
