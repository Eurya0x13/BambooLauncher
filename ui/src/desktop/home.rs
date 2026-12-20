use super::{
    app_shell::{AppShell, Route},
    model::{Instance, ItemId},
    page_scaffold::PageScaffold,
    widgets::row,
};
use crate::design_system::{Button, ButtonVariant, IconName};
use bamboo_ui_home::{HomeActions, HomePage, active_tile_press};
use gpui_kit::{AnyElement, Context, Div, ParentElement as _, Window};
use std::time::Instant;

struct Actions<'a, 'b>(&'a AppShell, &'a Context<'b, AppShell>);

impl HomeActions for Actions<'_, '_> {
    fn status(&self, instance: &Instance) -> Div {
        self.0.instance_status(instance, self.1)
    }

    fn launch(&self, id: ItemId) -> Button {
        self.0.launch_button("home-launch", id, self.1)
    }

    fn details(&self, id: ItemId, button: Button) -> Button {
        button.on_click(
            self.1
                .listener(move |view, _, window, cx| view.open_detail(id, window, cx)),
        )
    }

    fn recent(&self, instance: &Instance, selected: bool, button: Button) -> AnyElement {
        let id = instance.id;
        let cx = self.1;
        self.0.instance_menu(
            instance,
            button.on_click(cx.listener(move |view, _, _, cx| {
                let now = Instant::now();
                if active_tile_press(view.home_tile_pressed, id, now).is_some() {
                    return;
                }

                view.home_tile_pressed = Some((id, now));

                if selected {
                    cx.notify();
                } else {
                    view.select_home_instance(id, cx);
                }
            })),
            cx.weak_entity(),
        )
    }
}

impl AppShell {
    pub(super) fn home_page(
        &self,
        window: &Window,
        width: gpui_kit::Pixels,
        cx: &Context<Self>,
    ) -> PageScaffold {
        let header = row()
            .child(
                Button::forward_link("home-all-instances", tr!("全部实例")).on_click(
                    cx.listener(|view, _, window, cx| view.navigate(Route::Instances, window, cx)),
                ),
            )
            .child(
                self.new_instance_button("home-new-instance", ButtonVariant::Outline, cx)
                    .track_focus(&self.home_create_focus),
            );
        HomePage {
            library: &self.library,
            news: &self.news,
            home_tile_pressed: self.home_tile_pressed,
            home_selection_changed: self.home_selection_changed,
            home_details_focus: &self.home_details_focus,
            divider: self.appearance.workspace_divider(cx),
            actions: &Actions(self, cx),
        }
        .render(header, window, width, cx)
    }

    pub(super) fn select_home_instance(&mut self, id: ItemId, cx: &mut Context<Self>) {
        if self.library.home == Some(id) {
            return;
        }

        let Some(instance) = self.library.instance(id) else {
            return;
        };

        match super::store::save_home_instance(instance) {
            Ok(()) => {
                self.library.home = Some(id);
                self.home_selection_changed = (self.route == Route::Home).then(Instant::now);
                self.notify_success(tr!("已设为首页实例"), cx);
            }
            Err(error) => {
                self.notify_error(tr_format!("保存首页实例失败：{error:#}", error = error), cx)
            }
        }
    }

    pub(super) fn new_instance_button(
        &self,
        id: &'static str,
        variant: ButtonVariant,
        cx: &Context<Self>,
    ) -> Button {
        Button::labeled_icon(id, tr!("新建实例"), IconName::Plus)
            .tile()
            .variant(variant)
            .on_click(cx.listener(|view, _, window: &mut Window, cx| view.open_create(window, cx)))
    }
}
