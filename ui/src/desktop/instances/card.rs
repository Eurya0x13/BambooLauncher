//! The library shows the islands of the home shelf with selection, state and a full menu.
use super::*;
use crate::desktop::home::{IslandTile, landscape};
use bamboo_ui_home::recent::Card;
use bamboo_ui_widgets::card::Ink;
use gpui_kit::{AnyElement, Pixels, Size, WeakEntity};

impl AppShell {
    /// The page and its handlers share one measurement of the grid.
    pub(super) fn library_measure(&self, window: &Window, updates: usize) -> Grid {
        let (_, _, width, height) = crate::desktop::app_shell::safe_viewport(window);
        let scale = self.appearance.ui_scale();
        let compact = self.appearance.compact;
        let header = bamboo_ui_home::layout::Layout::new(width, height, scale).header;
        // Switching the controls must not repaginate or resize the selected islands.
        let strip = self.instance_list.multi_select || self.instance_export.is_none();

        Grid::measure(
            [width / scale, (height - header) / scale],
            compact,
            self.appearance.compact_instances(),
            strip,
            self.instance_list.result_count,
            |width| self.touch_bar(width, updates, window).stacked,
        )
    }

    pub(super) fn library_tile(
        &self,
        item: &Instance,
        size: Size<Pixels>,
        selected: bool,
        mode: library::SelectionMode,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let id = item.id;
        let owner = cx.weak_entity();
        let scale = self.appearance.ui_scale();
        let compact = self.appearance.compact;
        let list = &self.instance_list;
        let multi = list.multi_select;
        let card = Card::gallery(size.width.into(), size.height.into(), scale, compact);
        let entry = list.organizer.entries.get(&id);
        let state = self
            .game_launch
            .status(id)
            .or_else(|| self.instance_install_state(id));

        let label = if multi {
            tr_format!("选择实例 {}", item.name)
        } else {
            item.name.clone()
        };
        let more = (!multi && !compact).then(|| {
            self.instance_actions(
                item,
                super::menu::Trigger::Overflow(BUTTON_SMALL),
                owner.clone(),
            )
        });
        let face = IslandTile {
            // The grid owns the gesture. Keep the artwork and its thumbnail cache mounted.
            id: ("open-instance", id).into(),
            label: label.into(),
            world: landscape(item),
            card,
            selected,
            checked: (multi || mode.amount > 0.)
                .then(|| (list.selected.contains(&id), mode.amount)),
            starred: entry.is_some_and(|entry| entry.tags.favorite),
            state,
            more,
        };
        let updates = item.available_mod_updates();

        div()
            .id(("instance-tile", id))
            .role(Role::ListItem)
            .relative()
            .flex_none()
            .w(size.width)
            .h(size.height)
            .child(self.card_trigger(
                item,
                self.island_tile(item, face, window, cx),
                owner.clone(),
            ))
            .when(updates > 0, |tile| {
                tile.child(
                    div()
                        .absolute()
                        .top_0()
                        .right_0()
                        .child(self.tile_update(item, updates, owner, cx)),
                )
            })
            .into_any_element()
    }

    fn tile_update(
        &self,
        item: &Instance,
        count: usize,
        owner: WeakEntity<Self>,
        cx: &App,
    ) -> AnyElement {
        let id = item.id;
        let ink = Ink::new(None, crate::desktop::home::night(cx), palette(cx));
        let link = ink.link(
            IconName::ArrowUp,
            count.to_string(),
            self.appearance.ui_scale(),
        );
        if self.instance_list.multi_select {
            return link.passive();
        }

        let full = if count == 1 {
            tr!("1 项更新").to_owned()
        } else {
            tr_format!("{} 项更新", count)
        };
        let button = link
            .button(("instance-updates", id), format!("{} - {full}", item.name))
            .on_click(move |_, window, cx| {
                let _ = owner.update(cx, |view, cx| {
                    view.show_detail(id, Route::Instances, DetailTab::Mods, window, cx);
                    view.show_available_updates(cx);
                });
            });

        div()
            .flex_none()
            .block_mouse_except_scroll()
            .child(button)
            .into_any_element()
    }
}
