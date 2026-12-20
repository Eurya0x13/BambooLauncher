use super::*;
use crate::design_system::{control_glyph, tag};
pub(super) use bamboo_ui_instances::rows::{Columns, Rows};
use gpui_kit::component::Sizable as _;
use gpui_kit::{AnyElement, FontWeight, WeakEntity};

impl AppShell {
    pub(super) fn instance_row(
        &self,
        index: usize,
        instance: &Instance,
        columns: Columns,
        owner: WeakEntity<Self>,
        cx: &App,
    ) -> AnyElement {
        let list = &self.instance_list;
        let colors = palette(cx);
        let compact = self.appearance.compact_instances();
        let icon_size = if compact { BUTTON_SMALL } else { INSTANCE_ICON };

        let list_inset = SPACE_S3 + STROKE_CONTROL;
        let id = instance.id;
        let checked = list.selected.contains(&id);
        let content = row()
            .w_full()
            .py(if compact { px(0.) } else { SPACE_S1 })
            .children(list.multi_select.then(|| {
                div()
                    .w(SELECTION_COLUMN)
                    .flex_shrink_0()
                    .flex()
                    .justify_center()
                    .child(checkbox_mark(checked, cx))
            }))
            .when(!list.multi_select, |r| {
                r.child(
                    TEXT_CAPTION.apply(
                        muted(format!("{:02}", index + 1), cx)
                            .w(SELECTION_COLUMN)
                            .flex_shrink_0(),
                    ),
                )
            })
            .child(instance_mark(instance, false, icon_size, cx))
            .child(
                column()
                    .flex_1()
                    .gap(if compact { px(0.) } else { SPACE_S1 })
                    .child(
                        TEXT_BODY
                            .apply(div().child(instance.name.clone()))
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(instance_labels(instance, &list.organizer, checked, cx)),
            )
            .child(
                div()
                    .w(columns.version)
                    .flex_shrink_0()
                    .child(instance.version.clone()),
            )
            .child(
                div()
                    .w(columns.loader)
                    .flex_shrink_0()
                    .child(instance.loader.label()),
            )
            .child(
                div()
                    .w(columns.status)
                    .flex_shrink_0()
                    .child(self.instance_status(instance, cx)),
            )
            .child(
                div()
                    .w(ICON_MEDIUM)
                    .text_color(colors.text_muted)
                    .children((!list.multi_select).then(|| icon(IconName::ChevronRight))),
            );

        let label = if list.multi_select {
            tr_format!("选择实例 {}", instance.name)
        } else {
            tr_format!(
                "查看{}，{}，{}",
                instance.name,
                instance.version,
                instance.loader.label()
            )
        };

        let button = Button::with_content(("open-instance", id), label, content)
            .tile()
            .full_width()
            .variant(ButtonVariant::Ghost)
            .surface_opacity(self.appearance.workspace_surface_opacity())
            .track_focus(&list.row_focus[&id]);

        let button = if list.multi_select {
            button
                .selected_row(checked)
                .padding(list_inset, SPACE_S1 + STROKE_CONTROL)
                .state(ButtonState::disabled_if(instance.directory.is_none()))
        } else {
            button
        };

        div()
            .id(("instance-row", id))
            .role(Role::ListItem)
            .border_b(STROKE_DIVIDER)
            .border_color(self.appearance.workspace_divider(cx))
            .child(self.instance_menu(
                instance,
                button.on_click({
                    let owner = owner.clone();

                    move |_, window, cx| {
                        let _ = owner.update(cx, |view, cx| {
                            view.activate_instance(id, window, cx);
                        });
                    }
                }),
                owner,
            ))
            .into_any_element()
    }
}

fn instance_labels(
    instance: &Instance,
    organizer: &organize::Organizer,
    checked: bool,
    cx: &App,
) -> Div {
    let colors = palette(cx);

    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(SPACE_S1)
        .children(instance.labels().map(|label| {
            tag(label.to_owned(), None::<AnyElement>, checked, cx)
                .when(!checked, |tag| {
                    tag.bg(gpui_kit::transparent_black())
                        .text_color(colors.text_muted)
                })
                .border(STROKE_DIVIDER)
                .border_color(colors.border)
        }))
        .children(organizer.markers(instance.id).map(|(label, glyph)| {
            let group = glyph == IconName::Folder;

            tag(
                label.to_owned(),
                Some(control_glyph(glyph, SPACE_S3).with_size(SPACE_S3)),
                checked,
                cx,
            )
            .max_w_full()
            .when(group && !checked, |group| {
                group
                    .bg(gpui_kit::transparent_black())
                    .text_color(colors.text_muted)
            })
        }))
}
