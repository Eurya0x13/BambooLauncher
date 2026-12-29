use super::*;
use crate::desktop::staging::{field_face, fit_title, stage_panel, units};
use crate::desktop::widgets::menu;

impl AppShell {
    /// The same eight destinations in one selector, for a page without room for tabs.
    fn detail_picker(&self, instance: &Instance, cx: &Context<Self>) -> gpui_kit::AnyElement {
        let tab = self.detail.tab;
        let active = (tab == DetailTab::Content).then_some(self.detail.content.kind);
        let mut choices = vec![
            Choice::new((DetailTab::Settings, None), tr!("设置")),
            Choice::new((DetailTab::Tools, None), tr!("工具")),
            Choice::new((DetailTab::Logs, None), tr!("日志")),
            Choice::new(
                (DetailTab::Mods, None),
                format!("{} · {}", tr!("模组"), instance.mods.len()),
            ),
        ];
        choices.extend(ResourceKind::CONTENT.map(|kind| {
            let label = format!("{} · {}", kind.label(), instance.content_count(kind));
            Choice::new((DetailTab::Content, Some(kind)), label)
        }));
        menu::attach_choices(
            "detail-picker",
            field_face("detail-view", self.detail_view_title(), false, false, cx),
            tr!("实例详情"),
            choices,
            (tab, active),
            cx.listener(|view, &(tab, kind), window, cx| {
                if let Some(kind) = kind {
                    view.open_content_category(kind, window, cx);
                } else {
                    view.set_detail_tab(tab, window, cx);
                }
            }),
        )
    }

    /// One card names the instance, launches it and lists its eight views.
    pub(in crate::desktop::instances) fn detail_head(
        &self,
        instance: &Instance,
        width: f32,
        height: f32,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let id = instance.id;
        let parent = self.detail_parent();
        let back = Button::back("back-from-instance", parent)
            .track_focus(&self.detail.back_focus)
            .on_click(cx.listener(|view, _, window, cx| view.leave_detail(window, cx)));

        let title = fit_title(
            &instance.name,
            width * 0.5,
            f32::from(TEXT_H1.line_height),
            window,
            cx,
        );
        let more = self.instance_actions(
            instance,
            super::super::menu::Trigger::Overflow(BUTTON_MEDIUM),
            cx.weak_entity(),
        );
        let (label, blocked) = self.launch_state(id);
        let launch = Button::icon_only("detail-launch", label, IconName::Play)
            .variant(ButtonVariant::Primary)
            .state(ButtonState::disabled_if(blocked))
            .on_click(cx.listener(move |view, _, w, cx| view.launch_game(id, w, cx)));
        let heading = row()
            .gap(units(logical::SPACE_S2))
            .child(back)
            .child(div().min_w_0().flex_1().child(title));
        let actions = row()
            .gap(units(logical::SPACE_S2))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(self.detail_picker(instance, cx)),
            )
            .child(launch)
            .child(more);

        let content = div()
            .id("detail-actions")
            .max_h(units(height * 0.45))
            .p(units(logical::SPACE_S2))
            .child(
                column()
                    .gap(units(logical::SPACE_S1))
                    .child(heading)
                    .child(actions)
                    .children(self.instance_download_button(id, cx))
                    .children(self.launch_error_button(id, cx)),
            )
            .map(crate::design_system::elastic_viewport);

        stage_panel(cx)
            .flex_shrink_0()
            .overflow_hidden()
            .child(content)
    }
}
