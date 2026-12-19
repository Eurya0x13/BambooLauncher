use super::*;
use crate::design_system::{control_glyph, tag};
use gpui_kit::component::{Sizable as _, scroll::Scrollbar};
use gpui_kit::{
    AnyElement, FontWeight, ListAlignment, ListOffset, ListState, Pixels, WeakEntity, canvas, list,
};

// Share the same column widths with the fixed header, including in multi-select.
#[derive(Clone, Copy)]
pub(super) struct Columns {
    pub version: Pixels,
    pub loader: Pixels,
    pub status: Pixels,
}

impl Columns {
    pub fn for_width(width: Pixels) -> Self {
        Self {
            version: (width * 0.125).max(px(72.)).min(px(112.)),
            loader: (width * 0.14).max(px(80.)).min(px(112.)),
            status: (width * 0.15).max(px(88.)).min(px(144.)),
        }
    }
}

pub(super) struct Rows {
    scroll: ListState,
    // Keep the library index for O(1) lookup and verify identity after library updates.
    order: Vec<(usize, ItemId)>,
    height_hint: Pixels,
}

impl Default for Rows {
    fn default() -> Self {
        Self {
            scroll: ListState::new(0, ListAlignment::Top, SPACE_S12),
            order: Vec::new(),
            height_hint: Pixels::ZERO,
        }
    }
}

impl Rows {
    pub(super) fn reset_scroll(&self) {
        self.scroll.scroll_to(ListOffset::default());
    }

    fn sync(
        &mut self,
        visible: &[(usize, &Instance)],
        focus: &HashMap<ItemId, FocusHandle>,
        height: Pixels,
    ) -> bool {
        let order = visible.iter().map(|(index, item)| (*index, item.id));
        if self.height_hint == height && self.order.iter().copied().eq(order.clone()) {
            return false;
        }

        let top = self.scroll.logical_scroll_top();
        let anchor = self.order.get(top.item_ix).map(|&(_, id)| id);
        self.order.clear();
        self.order.extend(order);
        self.height_hint = height;
        self.scroll.splice_focusable(
            0..self.scroll.item_count(),
            self.order.iter().map(|(_, id)| focus.get(id).cloned()),
        );
        let restored = anchor
            .filter(|_| top != ListOffset::default())
            .and_then(|id| self.order.iter().position(|&(_, item)| item == id))
            .map(|item_ix| ListOffset { item_ix, ..top });
        self.scroll.scroll_to(restored.unwrap_or_default());
        true
    }

    pub(super) fn render(
        &mut self,
        visible: &[(usize, &Instance)],
        focus: &HashMap<ItemId, FocusHandle>,
        columns: Columns,
        compact: bool,
        scale: f32,
        cx: &Context<AppShell>,
    ) -> gpui_kit::Stateful<Div> {
        // Estimate one line of tags. GPUI replaces the hint with measured heights
        // as rows enter view, including wrapped names and groups.
        let height = (TEXT_BODY.line_height + TEXT_CAPTION.line_height + SPACE_S2) * scale
            + STROKE_CONTROL * 2.
            + STROKE_DIVIDER * 3.
            + if compact { Pixels::ZERO } else { SPACE_S3 };

        let changed = self.sync(visible, focus, height);
        let scroll = self.scroll.clone();
        let previous_width = scroll.viewport_bounds().size.width;
        let owner = cx.weak_entity();
        let rows = list(self.scroll.clone(), move |index, _, cx| {
            let Some(shell) = owner.upgrade() else {
                return div().into_any_element();
            };

            let view = shell.read(cx);
            let order = &view.instance_list.rows.order;

            let Some(&(slot, id)) = order.get(index) else {
                return div().into_any_element();
            };

            let Some(instance) = view.library.instances.get(slot).filter(|i| i.id == id) else {
                return div().into_any_element();
            };

            view.instance_row(index, instance, columns, owner.clone(), cx)
        });

        div()
            .id("instance-list")
            .role(Role::List)
            .aria_label(tr!("实例列表"))
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            // Keep focus outlines inside the clip and the scrollbar in the page gutter.
            .mx(-DESKTOP_MAIN_PADDING)
            .child(
                rows.flex_1()
                    .min_h_0()
                    .px(DESKTOP_MAIN_PADDING)
                    .pb(DESKTOP_MAIN_PADDING),
            )
            // GPUI 0.3.14 drops height hints on first layout and width changes.
            // Restore them after list prepaint, before the scrollbar reads its extent.
            .child(
                canvas(
                    move |_, _, _| {
                        if changed || scroll.viewport_bounds().size.width != previous_width {
                            scroll.with_uniform_item_height(height);
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute(),
            )
            .child(Scrollbar::vertical(&self.scroll).id("instance-list-scrollbar"))
    }
}

impl AppShell {
    fn instance_row(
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

#[cfg(test)]
#[path = "../../../../test/ui/desktop/instance_rows.rs"]
mod tests;
