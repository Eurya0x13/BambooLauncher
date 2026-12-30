//! Islands fill the page. One bar below them holds the selected instance.
use super::organize::Tags;
use super::*;
use crate::design_system::Spring;
use crate::desktop::home;
use bamboo_ui_widgets::pagination::Pagination;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Instant,
};

pub(super) use bamboo_ui_instances::rows::Grid;

/// Sample once per frame. The row of commands and every badge follow the
/// same reversible motion, without changing a single grid measurement.
#[derive(Clone, Copy)]
pub(super) struct SelectionMode {
    active: bool,
    pub(super) amount: f32,
}

impl SelectionMode {
    pub(super) fn frame(active: bool, window: &mut Window, cx: &mut App) -> Self {
        let now = Instant::now();
        let target = f32::from(active);
        let state = window.use_keyed_state("island-selection-mode", cx, |_, _| {
            Cell::new(Spring::rest(target, now))
        });
        let motion = state.read(cx);
        let next = if cx.reduce_motion() || !window.is_window_active() {
            Spring::rest(target, now)
        } else {
            motion.get().aim(target, now, MOTION_NORMAL)
        };
        motion.set(next);
        if next.moving(now) {
            window.request_animation_frame();
        }
        Self {
            active,
            amount: next.position(now).clamp(0., 1.),
        }
    }

    fn reveal(self, content: Div) -> Div {
        let amount = if self.active {
            self.amount
        } else {
            1. - self.amount
        };
        let distance = ui_length(SPACE_S2) * (1. - amount);
        content
            .relative()
            .top(if self.active { distance } else { -distance })
            .opacity(amount)
    }
}

impl AppShell {
    /// Selection uses the launch strip's footprint. On very short windows the
    /// toolbar already has an action slot, so the islands stay in place there too.
    pub(super) fn library_page(
        &self,
        grid: Grid,
        [start, results, updates]: [usize; 3],
        mode: SelectionMode,
        mut actions: Option<Div>,
        visible: &[(usize, &Instance)],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let scale = self.appearance.ui_scale();
        let compact = self.appearance.compact;
        let [top, bottom, gap] = Grid::frame(compact).map(|value| px(value) * scale);
        let batch = if grid.strip > 0. && mode.active {
            actions.take()
        } else {
            None
        };
        let alpha = self.relay.exposure(Route::Instances).scene;
        let toolbar = if compact {
            self.compact_library_toolbar(grid, updates, actions, window, cx)
                .opacity(alpha)
        } else {
            self.library_toolbar(grid, [results, updates], actions, window, cx)
        };
        let toolbar = if grid.strip == 0. {
            mode.reveal(toolbar)
        } else {
            toolbar
        };
        let sheet = if compact {
            let open = self.instance_list.filters_open;
            crate::desktop::staging::FilterSheet::frame("instance-filter-motion", open, window, cx)
                .map(|frame| self.instance_filter_sheet(frame, results, window, cx))
        } else {
            None
        };
        let strip = (grid.strip > 0.).then(|| {
            let content = if let Some(actions) = batch {
                let count = TEXT_H3
                    .apply(div())
                    .id("instance-result-count")
                    .role(Role::Status)
                    .text_color(home::palette(cx).text)
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(self.instance_count_label(cx));
                Some(row().w_full().child(count).child(actions.flex_none()))
            } else {
                self.library_preview().map(|item| {
                    self.instance_strip(item, grid.width - 2. * logical::SPACE_S4, window, cx)
                })
            };
            div()
                .flex_none()
                .w_full()
                .h(px(grid.strip * scale))
                .px(SPACE_S4 * scale)
                .flex()
                .items_center()
                .when_some(content, |strip, body| {
                    strip
                        .bg(home::palette(cx).paper())
                        .g2(Curve::Panel)
                        .child(mode.reveal(body))
                })
        });
        // A scope change or a reflow must not be mistaken for a page turn.
        let scope = self.instance_list.scope as usize;
        let size = grid.size;
        let page = Pagination::new(start / size, results.div_ceil(size));
        let control = grid.paged.then(|| {
            page.page_control("instances-page", window, cx, move |view, target, _, cx| {
                view.turn_library_page(target * size, cx);
            })
        });
        let current = start / size;
        let picked = self.instance_list.picked.filter(|_| grid.strip > 0.);
        let render = |index: usize, window: &Window, cx: &Context<Self>| {
            let range = grid.range(index * size, results);
            self.library_grid(
                &visible[range],
                picked,
                grid,
                mode,
                index == current,
                window,
                cx,
            )
        };
        let key = format!("library-page-{scope}-{size}");
        let cards = match &control {
            _ if visible.is_empty() => self.no_matches(cx).into_any_element(),
            Some(control) if !mode.active && self.overlay.is_none() => control
                .swipe_content(key, grid.width * scale, window, cx, render)
                .into_any_element(),
            Some(control) => control
                .content(key, render(current, window, cx))
                .into_any_element(),
            None => render(current, window, cx).into_any_element(),
        };
        let pager = control.map(|control| {
            let summary = tr_format!(
                "第 {}–{} 个，共 {} 个",
                start + 1,
                (start + size).min(results),
                results
            );
            row()
                .flex_none()
                .justify_center()
                .h(ui_length(METRIC_LIBRARY_PAGER))
                .child(control.summary(summary))
        });
        let results = div()
            .flex_1()
            .min_h_0()
            .mt(gap)
            .overflow_hidden()
            .child(cards);

        column()
            .relative()
            .size_full()
            .min_h_0()
            .gap_0()
            .pt(top)
            .pb(bottom)
            .child(toolbar.flex_none())
            .child(results.opacity(alpha))
            .children(pager.map(|pager| pager.opacity(alpha)))
            .children(strip.map(|strip| strip.mt(gap).opacity(alpha)))
            .children(sheet)
    }

    /// Start from the tags on record, not from the ones the button was drawn with.
    pub(super) fn edit_tags(
        &mut self,
        id: ItemId,
        change: impl FnOnce(&mut Tags),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.instance_busy(id) {
            return;
        }
        let Some(entry) = self.instance_list.organizer.entries.get(&id) else {
            return;
        };

        let mut tags = entry.tags.clone();
        change(&mut tags);
        if tags != entry.tags {
            self.write_instance_tags(id, tags, window, cx);
        }
    }

    pub(super) fn open_game_folder(&mut self, id: ItemId, cx: &mut Context<Self>) {
        let folder = self
            .library
            .instance(id)
            .and_then(Instance::content_directory)
            .map(|path| path.join("game"))
            .filter(|path| path.is_dir());

        match folder {
            Some(path) if management::COPY_PATH_ONLY => management::show_file(&path, self, cx),
            Some(path) => cx.open_with_system(&path),
            None => self.notify_error(tr!("目录不可用，请重新扫描。"), cx),
        }
    }

    fn library_grid(
        &self,
        items: &[(usize, &Instance)],
        current: Option<ItemId>,
        grid: Grid,
        mode: SelectionMode,
        active: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let scale = self.appearance.ui_scale();
        let gap = grid.gap * scale;
        let [width, height] = grid.card.map(|value| value * scale);
        let cells = Rc::new(RefCell::new(Vec::with_capacity(items.len())));
        // Snap cumulative edges, so the last island still ends on the toolbar's edge.
        let rows = items.chunks(grid.columns).map(|chunk| {
            let tiles = chunk.iter().enumerate().map(|(index, (_, item))| {
                let start = index as f32 * (width + gap);
                let left = window.pixel_snap(px(start));
                let right = window.pixel_snap(px(start + width));
                let size = gpui_kit::size(right - left, px(height));
                let selected = current == Some(item.id);
                let tile = self.library_tile(item, size, selected, mode, window, cx);

                div()
                    .absolute()
                    .top_0()
                    .left(left)
                    .w(size.width)
                    .h(size.height)
                    .when(active && item.directory.is_some(), |slot| {
                        slot.child(Self::selection_sensor(
                            item.id,
                            grid,
                            cells.clone(),
                            cx.weak_entity(),
                        ))
                    })
                    .child(tile)
            });

            div()
                .relative()
                .flex_none()
                .w_full()
                .h(px(height))
                .children(tiles)
        });
        let rows: Vec<_> = rows.collect();
        let cards = column()
            .id("instance-grid")
            .role(Role::List)
            .aria_label(tr!("实例列表"))
            .gap(px(gap))
            .children(rows);
        // Keep the same element ancestry on release so both pages retain their
        // decoded island textures. Only the committed page owns the live scroll.
        let scroll = if active {
            self.instance_list.grid_scroll.clone()
        } else {
            ScrollHandle::new()
        };
        div()
            .relative()
            .size_full()
            .min_h_0()
            .child(
                crate::design_system::scrollable("instance-page-cards", &scroll, cards).size_full(),
            )
            .when(!active, |page| {
                page.child(div().absolute().inset_0().id("incoming-page").occlude())
            })
    }

    fn turn_library_page(&mut self, anchor: usize, cx: &mut Context<Self>) {
        let previous = self.instance_list.page_anchor;
        if previous == anchor || self.instance_list.stroke.is_some() {
            return;
        }

        self.instance_list.page_anchor = anchor;
        self.instance_list.reset_scroll();
        cx.notify();
    }
}
