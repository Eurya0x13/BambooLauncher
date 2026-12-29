//! Islands fill the page. One bar below them holds the selected instance.
use super::organize::{Filter, Tags};
use super::rows::Section;
use super::*;
use crate::design_system::{
    Spring,
    content::{crossfade, text::blur_text_in_place},
};
use crate::desktop::home::{self, LaunchSize};
use crate::desktop::widgets::menu;
use bamboo_ui_badges::InstanceMark;
use bamboo_ui_widgets::pagination::{PageStyle, Pagination};
use gpui_kit::{AnyElement, FontWeight};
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
        cards: AnyElement,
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
        let pager = grid
            .paged
            .then(|| self.library_pager(start, results, grid, cx));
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
                self.library_preview()
                    .map(|item| self.library_strip(item, grid, window, cx))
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
        let page = Pagination::new(start / grid.size, results.div_ceil(grid.size));
        let cards = page.content(
            format!("library-page-{scope}-{}", grid.size),
            div().size_full().min_h_0().child(cards),
        );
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

    /// One bar names the selected instance and holds its shortcuts and launch button.
    fn library_strip(
        &self,
        item: &Instance,
        grid: Grid,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let colors = home::palette(cx);
        let scale = self.appearance.ui_scale();
        let compact = self.appearance.compact;
        let id = item.id;
        let size = LaunchSize::standard(compact, scale);
        // Reserve the full reach of a pressed launch button on either side of its face.
        let gap = SPACE_S4 * scale;
        let room = grid.width * scale - size.main - size.side - f32::from(gap * 3.);
        let spare = room - MEASURE_ISLAND_MIN * scale;
        let edges = f32::from(gap * 2. + STROKE_DIVIDER);
        let shortcuts = self.library_shortcuts(item, spare - edges, window, cx);
        let used = shortcuts.as_ref().map_or(0., |(_, width)| edges + width);
        let show_icon = spare - used >= f32::from((BUTTON_SMALL + SPACE_S3) * scale);
        let identity = self.library_identity(item, show_icon, window, cx);
        let details = Button::with_content("selected-details", tr!("实例详情"), identity)
            .fixed_action()
            .variant(ButtonVariant::Ghost)
            .padding(SPACE_S2, SPACE_S0)
            .full_width()
            .on_click(cx.listener(move |view, _, window, cx| {
                view.open_detail(id, window, cx);
            }));

        row()
            .w_full()
            .gap(gap)
            .child(div().flex_1().min_w_0().child(details))
            .when_some(shortcuts, |row, (shortcuts, _)| {
                row.child(shortcuts).child(
                    div()
                        .flex_none()
                        .w(STROKE_DIVIDER)
                        .h(SPACE_S6 * scale)
                        .bg(colors.divider()),
                )
            })
            .child(self.launch_control(size, id, cx))
    }

    fn library_identity(
        &self,
        item: &Instance,
        show_icon: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Div {
        let colors = home::palette(cx);
        let scale = self.appearance.ui_scale();
        let id = item.id;
        let entry = self.instance_list.organizer.entries.get(&id);
        let played = Self::library_played(entry.and_then(|entry| entry.played));
        let state = self
            .game_launch
            .status(id)
            .or_else(|| self.instance_install_state(id));
        let summary = format!("{} · {} · {played}", item.version, item.loader.label());
        let detail = TEXT_LABEL
            .apply(row())
            .gap(SPACE_S2 * scale)
            .whitespace_nowrap()
            .text_color(colors.text_muted)
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .child(blur_text_in_place("strip-summary", summary)),
            )
            .children(state.map(|(label, tone)| status(label, tone, cx).flex_none()));
        let name = row()
            .gap(SPACE_S1 * scale)
            .min_w_0()
            .text_color(colors.text)
            .child(
                TEXT_H3
                    .apply(div())
                    .id("selected-instance")
                    .role(Role::Heading)
                    .aria_level(2)
                    .min_w_0()
                    .truncate()
                    .child(blur_text_in_place("strip-name", item.name.clone())),
            )
            .child(
                div()
                    .flex_none()
                    .text_color(colors.text_muted)
                    .child(crate::design_system::inline_icon(IconName::ArrowUpRight)),
            );
        let label = column()
            .flex_1()
            .min_w_0()
            .gap_0()
            .child(name)
            .child(detail);
        let icon = show_icon.then(|| {
            let size = BUTTON_SMALL * scale;
            let mark = InstanceMark::resolve(item, &item.icon);
            crossfade("strip-icon", mark.clone(), mark, window, cx)
                .render(|source, _| {
                    div()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(source.render(size, cx))
                })
                .size(size)
                .flex_none()
        });
        row()
            .w_full()
            .min_w_0()
            .gap(SPACE_S3 * scale)
            .children(icon)
            .child(label)
    }

    fn library_shortcuts(
        &self,
        item: &Instance,
        available: f32,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<(Div, f32)> {
        let id = item.id;
        let scale = self.appearance.ui_scale();
        let path = if management::COPY_PATH_ONLY {
            tr!("复制路径")
        } else {
            tr!("文件夹")
        };
        let labels = [tr!("模组"), tr!("世界存档"), path, tr!("收藏"), tr!("分组")];
        let target = CONTROL_TOUCH_MIN_TARGET * scale;
        let gap = SPACE_S1 * scale;
        let gaps = gap * (labels.len() - 1) as f32;
        let icons = f32::from(target * labels.len() as f32 + gaps);
        if icons > available {
            return None;
        }

        let mut style = window.text_style();
        style.font_weight = FontWeight::MEDIUM;
        let measure = |label: &str| {
            let size = TEXT_ACTION.size * scale;
            let text = crate::desktop::staging::line_width(label, size, &style, window);
            let edges = (ICON_INLINE + SPACE_S2 * 3. + STROKE_CONTROL * 2.) * scale;
            f32::from((px(text.ceil()) + edges).max(target))
        };
        let full = labels.into_iter().map(measure).sum::<f32>() + f32::from(gaps);
        let labeled = full <= available;
        let organizer = &self.instance_list.organizer;
        let starred = organizer
            .entries
            .get(&id)
            .is_some_and(|entry| entry.tags.favorite);
        // The tag writer serializes saves. Briefly disabling the star would flash gray.
        let busy = self.instance_busy(id);
        let cell = |id: &'static str, label: &'static str, icon| {
            let button = if labeled {
                Button::labeled_icon(id, label, icon).padding(SPACE_S2, SPACE_S1)
            } else {
                Button::icon_only(id, label, icon)
            };
            button
                .fixed_action()
                .variant(ButtonVariant::Ghost)
                .min_width(CONTROL_TOUCH_MIN_TARGET)
                .fill_height(CONTROL_TOUCH_MIN_TARGET)
        };
        let section = |name, label, icon, section| {
            cell(name, label, icon).on_click(cx.listener(move |view, _, window, cx| {
                view.open_library_section(id, section, window, cx);
            }))
        };

        let mods = section("selected-mods", labels[0], IconName::Puzzle, Section::Mods);
        let saves = section("selected-saves", labels[1], IconName::Globe, Section::Saves);
        let folder = cell("selected-folder", path, management::path_icon())
            .on_click(cx.listener(move |view, _, _, cx| view.open_game_folder(id, cx)));
        let favorite = cell(
            "selected-favorite",
            labels[3],
            bamboo_ui_widgets::action::favorite_icon(starred),
        )
        .selected_in_content(starred)
        .state(ButtonState::disabled_if(busy))
        .on_click(cx.listener(move |view, _, window, cx| {
            view.edit_tags(id, |tags| tags.favorite = !tags.favorite, window, cx);
        }));
        let group = cell("selected-group", labels[4], IconName::Layers)
            .state(ButtonState::disabled_if(busy || organizer.saving.is_some()));
        let cells = [
            mods.into_any_element(),
            saves.into_any_element(),
            folder.into_any_element(),
            favorite.into_any_element(),
            self.group_picker(id, group, cx),
        ];

        let width = if labeled { full } else { icons };
        Some((row().flex_none().gap(gap).children(cells), width))
    }

    /// Existing groups apply at once. A new name needs the form of the detail page.
    fn group_picker(&self, id: ItemId, trigger: Button, cx: &Context<Self>) -> AnyElement {
        let organizer = &self.instance_list.organizer;
        let current = organizer
            .entries
            .get(&id)
            .map(|entry| entry.tags.group.clone())
            .unwrap_or_default();
        let groups = organizer
            .groups
            .iter()
            .filter_map(|choice| match &choice.value {
                Filter::Group(name) => Some(Choice::new(Some(name.clone()), name.clone())),
                _ => None,
            });
        let choices: Vec<_> = std::iter::once(Choice::new(Some(String::new()), tr!("未分组")))
            .chain(groups)
            .chain([Choice::new(None, tr!("自定义分组"))])
            .collect();

        menu::attach_choices_with(
            "selected-group-menu",
            move |_| trigger,
            tr!("分组"),
            choices,
            Some(current),
            menu::Presentation::Icons(|choice| {
                choice
                    .value
                    .is_none()
                    .then_some(menu::Mark::Glyph(IconName::Pencil))
            }),
            cx.listener(move |view, name: &Option<String>, window, cx| {
                if let Some(name) = name {
                    let group = name.clone();
                    let change = move |tags: &mut Tags| tags.group = group;
                    view.edit_tags(id, change, window, cx);
                } else {
                    view.show_detail(id, Route::Instances, DetailTab::Tools, window, cx);
                    view.open_tool(id, tools::Tool::Organize, window, cx);
                }
            }),
        )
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

    pub(super) fn library_grid(
        &self,
        items: &[(usize, &Instance)],
        current: Option<ItemId>,
        grid: Grid,
        mode: SelectionMode,
        window: &mut Window,
        cx: &mut Context<Self>,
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
                    .when(item.directory.is_some(), |slot| {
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
        // A short page scrolls its single row instead of cutting off the names.
        let scroll = &self.instance_list.grid_scroll;

        div().size_full().min_h_0().child(
            crate::design_system::scrollable("instance-page-cards", scroll, cards).size_full(),
        )
    }

    pub(super) fn library_pager(
        &self,
        start: usize,
        total: usize,
        grid: Grid,
        cx: &Context<Self>,
    ) -> Div {
        let size = grid.size;
        let current = start / size;
        let pages = total.div_ceil(size);
        let summary = tr_format!(
            "第 {}–{} 个，共 {} 个",
            start + 1,
            (start + size).min(total),
            total
        );
        let controls = Pagination::new(current, pages).numbered(
            ["instances-prev", "instances-page", "instances-next"],
            if self.appearance.compact {
                PageStyle::Filled
            } else {
                PageStyle::Plain
            },
            cx,
            move |view, target, _, cx| view.turn_library_page(target * size, cx),
        );

        row()
            .justify_center()
            .flex_shrink_0()
            .gap(ui_length(SPACE_S3))
            .h(ui_length(METRIC_LIBRARY_PAGER))
            .when(!self.appearance.compact, |row| {
                row.child(TEXT_CAPTION.apply(muted(summary, cx)))
            })
            .child(row().gap(ui_length(SPACE_S1)).children(controls))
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
