use super::menu::Item;
use super::*;
use crate::design_system::{icon, list_scrollbar};
pub(super) use bamboo_ui_accounts::layout::minimum_pair_height;
use bamboo_ui_player::gallery::ThumbnailState;
use gpui_kit::{Div, WeakEntity, uniform_list};
use gpui_kit::{MouseButton, TouchPhase};

#[derive(Clone, Copy)]
struct Grid {
    columns: usize,
    width: f32,
    height: f32,
    skin_rows: usize,
    cape_rows: usize,
    short: bool,
}

impl Grid {
    fn placeholder(self, count: usize, cx: &App) -> Div {
        let fill = palette(cx).text_muted.opacity(0.10);

        row()
            .gap(ui_length(SPACE_S2))
            .h(ui_length(px(self.height + logical::SPACE_S2)))
            .children((0..count.min(self.columns)).map(|_| {
                column()
                    .w(ui_length(px(self.width)))
                    .h(ui_length(px(self.height)))
                    .items_center()
                    .justify_center()
                    .gap(ui_length(SPACE_S2))
                    .child(
                        div()
                            .w(ui_length(SPACE_S6))
                            .h(ui_length(px(self.image_height() * 0.8)))
                            .bg(fill),
                    )
                    .child(
                        div()
                            .w(ui_length(METRIC_PLACEHOLDER_VALUE))
                            .h(ui_length(METRIC_PLACEHOLDER_LINE))
                            .bg(fill),
                    )
            }))
    }

    fn horizontal(self) -> bool {
        self.short && self.height < MEASURE_WARDROBE_CELL_HEIGHT
    }

    fn image_height(self) -> f32 {
        if self.horizontal() {
            return (self.height - logical::SPACE_S2).min(self.width * 0.75);
        }

        self.height
            - if self.short {
                f32::from(TEXT_LABEL.line_height + TEXT_CAPTION.line_height + SPACE_S2)
            } else {
                logical::METRIC_ACCOUNT_ROW
            }
    }

    fn new(width: f32, height: f32) -> Self {
        let columns = ((width + logical::SPACE_S2)
            / (MEASURE_WARDROBE_CELL_MIN + logical::SPACE_S2))
            .floor()
            .clamp(1., 3.) as usize;
        let width = ((width + logical::SPACE_S2) / columns as f32 - logical::SPACE_S2)
            .floor()
            .max(1.);
        let short = height < BREAKPOINT_ACCOUNT_SHORT;
        let heading = if short { BUTTON_SMALL } else { BUTTON_MEDIUM };
        let gap = if short { SPACE_S1 } else { SPACE_S2 };
        let space = if short { SPACE_S2 } else { SPACE_S4 };
        let budget = height - f32::from((heading + gap) * 2. + space);
        let rows = (budget / MEASURE_WARDROBE_ROW).floor().clamp(2., 5.) as usize;
        // The outer wardrobe scrolls if even the minimum two rows do not fit.
        let min = if short {
            MEASURE_WARDROBE_CELL_SHORT
        } else {
            MEASURE_WARDROBE_CELL_HEIGHT
        };
        let height = (budget / rows as f32 - logical::SPACE_S2)
            .floor()
            .clamp(min, MEASURE_WARDROBE_CELL_MAX);

        Self {
            columns,
            width,
            height,
            skin_rows: rows.div_ceil(2),
            cape_rows: rows / 2,
            short,
        }
    }
}

#[derive(Clone, Copy)]
enum Library {
    Skins { equipped: Option<usize> },
    Capes,
}

// The equipped item lives in the player pane. The visible grid skips its slot.
fn skin_index(position: usize, equipped: Option<usize>) -> usize {
    position + usize::from(equipped.is_some_and(|index| index <= position))
}

impl Library {
    fn id(self) -> &'static str {
        match self {
            Self::Skins { .. } => "skin-grid",
            Self::Capes => "cape-grid",
        }
    }

    fn grid(
        self,
        grid: Grid,
        count: usize,
        scroll: &UniformListScrollHandle,
        gesture: &std::rc::Rc<std::cell::Cell<Option<Pixels>>>,
        cx: &Context<AppShell>,
    ) -> impl IntoElement + use<> {
        let owner = cx.weak_entity();
        let rows = count.div_ceil(grid.columns);
        let visible = rows.min(match self {
            Self::Skins { .. } => grid.skin_rows,
            Self::Capes => grid.cape_rows,
        });
        let list = uniform_list(self.id(), rows, move |range, window, cx| {
            let Some(shell) = owner.upgrade() else {
                return Vec::new();
            };

            let view = shell.read(cx);

            let Some(form) = view.accounts.appearance.as_ref() else {
                return Vec::new();
            };

            range
                .map(|row_index| {
                    let start = row_index * grid.columns;

                    div()
                        .flex()
                        .gap(ui_length(SPACE_S2))
                        .h(ui_length(px(grid.height + logical::SPACE_S2)))
                        .children((start..count.min(start + grid.columns)).map(|i| {
                            let tile = match self {
                                Self::Skins { .. } if i + 1 == count => {
                                    add_skin(grid, !form.can_import(true), owner.clone())
                                }
                                Self::Skins { equipped } => {
                                    let index = skin_index(i, equipped);
                                    view.skin_tile(grid, form, index, owner.clone(), window, cx)
                                }
                                Self::Capes if !form.online && i + 1 == count => {
                                    let owner = owner.clone();

                                    add_button(
                                        grid,
                                        tr!("导入披风"),
                                        "64×32 PNG",
                                        !form.can_import(false),
                                    )
                                    .on_click(move |_, window, cx| {
                                        let _ = owner
                                            .update(cx, |v, cx| v.choose_texture(None, window, cx));
                                    })
                                    .into_any_element()
                                }
                                Self::Capes => view.cape_tile(grid, form, i, owner.clone(), cx),
                            };

                            div()
                                .flex_none()
                                .w(ui_length(px(grid.width)))
                                .h(ui_length(px(grid.height)))
                                .child(tile)
                        }))
                })
                .collect::<Vec<_>>()
        })
        .size_full();

        div()
            .id(self.id())
            .w_full()
            .flex_shrink_0()
            .when(rows > visible, |pane| {
                // UniformList processes the delta before this wrapper. Choose the
                // owner from the last painted offset, then keep it through inertia.
                let handle = scroll.0.borrow().base_handle.clone();
                let offset = handle.offset().y;
                let gesture = gesture.clone();

                pane.on_scroll(move |event, window, cx| {
                    let delta = event.delta.pixel_delta(window.line_height()).y;
                    if event.touch_phase == TouchPhase::Started {
                        gesture.set(page_edge(offset, handle.max_offset().y, delta));
                    }

                    if let Some(edge) = gesture.get() {
                        // A reversal in the same page gesture must not drag both.
                        let mut pos = handle.offset();
                        pos.y = edge;
                        handle.set_offset(pos);
                    } else {
                        cx.stop_propagation();
                    }
                })
            })
            .child(
                list_scrollbar(list, scroll)
                    .w_full()
                    .h(ui_length(px(
                        (grid.height + logical::SPACE_S2) * visible as f32
                    ))),
            )
    }
}

fn page_edge(offset: Pixels, limit: Pixels, delta: Pixels) -> Option<Pixels> {
    if delta > Pixels::ZERO && offset >= Pixels::ZERO {
        Some(Pixels::ZERO)
    } else if delta < Pixels::ZERO && offset <= -limit {
        Some(-limit)
    } else {
        None
    }
}

fn more(item: Item, form: &Form, cx: &Context<AppShell>) -> AnyElement {
    let id = match item {
        Item::Skin(_) => "skin-more",
        Item::Cape(_) => "cape-more",
    };
    let trigger = Button::icon_only(id, tr!("素材操作"), IconName::Ellipsis)
        .size(ControlSize::Small)
        .padding(SPACE_S2, SPACE_S1)
        .min_width(BUTTON_SMALL)
        .variant(ButtonVariant::Secondary);
    item.menu(form, trigger, MouseButton::Left, cx.weak_entity(), cx)
}

fn jump(id: &'static str, count: usize, scroll: &UniformListScrollHandle) -> Button {
    let scroll = scroll.clone();
    let at_end = scroll.is_scrolled_to_end() == Some(true);

    Button::with_content(
        id,
        if at_end {
            tr!("跳到开头")
        } else {
            tr!("跳到末尾")
        },
        row()
            .gap(ui_length(SPACE_S1))
            .child(TEXT_CAPTION.apply(div().child(count.to_string())))
            .child(icon(if at_end {
                IconName::ChevronsUp
            } else {
                IconName::ChevronsDown
            })),
    )
    .size(ControlSize::Small)
    .padding(SPACE_S2, SPACE_S1)
    .on_click(move |_, window, _| {
        if at_end {
            scroll.scroll_to_item(0, gpui_kit::ScrollStrategy::Top);
        } else {
            scroll.scroll_to_bottom();
        }

        window.on_next_frame(|window, _| window.refresh());
        window.refresh();
    })
}

fn add_button(grid: Grid, label: &'static str, format: &'static str, locked: bool) -> Button {
    Button::with_content(
        "add-texture",
        label,
        column()
            .w_full()
            .items_center()
            .gap(ui_length(if grid.short { Pixels::ZERO } else { SPACE_S2 }))
            .child(icon(IconName::Plus))
            .child(TEXT_LABEL.apply(div().child(label)))
            .child(TEXT_CAPTION.apply(div().child(format))),
    )
    .tile()
    .full_width()
    .fill_height(px(grid.height))
    .padding(SPACE_S1, SPACE_S1)
    .state(ButtonState::disabled_if(locked))
    .variant(ButtonVariant::Tonal)
}

fn add_skin(grid: Grid, locked: bool, owner: WeakEntity<AppShell>) -> AnyElement {
    let button = add_button(grid, tr!("导入皮肤"), "PNG", locked).on_click(move |_, window, cx| {
        let _ = owner.update(cx, |view, cx| view.open_skin_import(window, cx));
    });
    button.into_any_element()
}

// Only a user selection starts the pulse. Rebuilding a virtualized row
// picks up the same clock rather than replaying the animation.
fn trial_lift(elapsed: Duration) -> f32 {
    let t = elapsed.as_secs_f32() / 0.24;
    if t >= 1. {
        return 0.;
    }

    let phase = 1. - (2. * t - 1.).abs();
    0.75 * logical::SPACE_S1 * crate::design_system::spring_phase(phase)
}

impl AppShell {
    fn skin_tile(
        &self,
        grid: Grid,
        form: &Form,
        index: usize,
        owner: WeakEntity<Self>,
        window: &mut Window,
        cx: &App,
    ) -> AnyElement {
        let tile = &form.tiles[index];
        let selected = form.pending == Some(index);
        let height = grid.image_height();
        let side = ui_length(px(height));
        let cache = form.thumbnails.read(cx);
        let thumbnail = cache.image(&tile.preview, owner.clone(), cx);
        let ready = cache.pixels(&tile.preview).is_some();
        let image = match thumbnail {
            ThumbnailState::Ready(frame) => div().size(side).child(img(frame).size_full()),
            ThumbnailState::Unavailable => div().size(side).child(icon(IconName::TriangleAlert)),
            ThumbnailState::Loading => div().size(side),
        };

        let image = if grid.horizontal() {
            // Crop the empty margins of the square thumbnail. The model
            // itself fits inside the center half at its default pose.
            div()
                .relative()
                .flex_none()
                .overflow_hidden()
                .h(side)
                .w(ui_length(px(height * 0.5)))
                .child(image.absolute().left(ui_length(px(-height * 0.25))))
        } else {
            image
        };
        let image = if selected
            && !cx.reduce_motion()
            && let Some(start) = form.tried_at
            && start.elapsed() < Duration::from_millis(240)
        {
            window.request_animation_frame();
            image
                .relative()
                .top(ui_length(px(-trial_lift(start.elapsed()))))
        } else {
            image
        };

        let caption = if selected {
            tr!("试穿中")
        } else {
            model_label(tile.preview.skin.model)
        };

        let item = Item::Skin(index);
        let click = owner.clone();
        let trigger = self
            .texture_button(grid, index, &tile.name, image, caption, selected, cx)
            .state(ButtonState::disabled_if(
                !ready || form.busy && !form.refreshing && form.saving_cape.is_none(),
            ))
            .on_click(move |_, _, cx| {
                let _ = click.update(cx, |view, cx| item.preview(view, cx));
            });

        item.menu(form, trigger, MouseButton::Right, owner, cx)
    }

    fn cape_tile(
        &self,
        grid: Grid,
        form: &Form,
        index: usize,
        owner: WeakEntity<Self>,
        cx: &App,
    ) -> AnyElement {
        let (id, name) = match &form.data {
            Some(Data::Online(w)) => (w.capes[index].id, &w.capes[index].alias),
            Some(Data::Offline(_)) => (form.local_capes[index].0, &form.local_capes[index].1),
            None => return div().into_any_element(),
        };
        form.request_local_cape(id, owner.clone(), cx);
        let h = grid.image_height();
        let image = div()
            .w_full()
            .h(ui_length(px(h)))
            .flex()
            .items_center()
            .justify_center();
        let image = if grid.horizontal() {
            image.flex_none().w(ui_length(px(h * 0.5)))
        } else {
            image
        };
        let image = match form.cape_previews.get(&id) {
            Some(Some(p)) => image.child(
                img(p.image.clone())
                    .w(ui_length(px(h * 0.5)))
                    .h(ui_length(px(h * 0.8))),
            ),
            Some(None) => image.child(
                TEXT_CAPTION
                    .apply(muted(tr!("暂时无法预览披风"), cx))
                    .whitespace_normal(),
            ),
            None => image.child(loading_spinner(ICON_MEDIUM, cx)),
        };

        let caption = if form.cape == Some(id) {
            tr!("已穿戴")
        } else if form.trying_cape == Some(id) {
            tr!("试穿中")
        } else {
            ""
        };

        let item = Item::Cape(id);
        let click = owner.clone();
        let trigger = self
            .texture_button(
                grid,
                index,
                name,
                image,
                caption,
                form.selected_cape() == Some(id),
                cx,
            )
            .state(ButtonState::disabled_if(form.busy && !form.refreshing))
            .on_click(move |_, _, cx| {
                let _ = click.update(cx, |view, cx| item.preview(view, cx));
            });

        item.menu(form, trigger, MouseButton::Right, owner, cx)
    }

    fn texture_button(
        &self,
        grid: Grid,
        index: usize,
        name: &str,
        image: Div,
        caption: &'static str,
        selected: bool,
        cx: &App,
    ) -> Button {
        let labels = column()
            .gap_0()
            .min_w_0()
            .child(TEXT_LABEL.apply(div().max_w_full().truncate().child(name.to_owned())))
            .children((!caption.is_empty()).then(|| {
                TEXT_CAPTION.apply(
                    muted(caption, cx)
                        .max_w_full()
                        .truncate()
                        .when(selected, |d| d.text_color(palette(cx).text)),
                )
            }));
        let content = if grid.horizontal() {
            row()
                .gap(ui_length(SPACE_S1))
                .items_center()
                .w_full()
                .child(image)
                .child(labels.flex_1())
        } else {
            column()
                .gap_0()
                .items_center()
                .w_full()
                .child(image)
                .child(labels.items_center().max_w_full())
        };

        Button::with_content(("texture", index), name.to_owned(), content)
            .tile()
            .full_width()
            .fill_height(px(grid.height))
            .padding(SPACE_S1, if grid.short { Pixels::ZERO } else { SPACE_S1 })
            .variant(ButtonVariant::Outline)
            .selected_on_panel(selected, self.appearance.workspace_surface(cx))
    }

    pub(super) fn libraries(
        &self,
        form: &Form,
        width: f32,
        height: f32,
        inline_hint: Option<&'static str>,
        cx: &Context<Self>,
    ) -> Div {
        let grid = Grid::new(width, height);
        form.columns.set(grid.columns);
        let panel = || {
            column()
                .flex_none()
                .gap(ui_length(if grid.short { SPACE_S1 } else { SPACE_S2 }))
        };
        let heading = |title: &'static str| {
            row()
                .justify_between()
                .flex_none()
                .h(ui_length(if grid.short {
                    BUTTON_SMALL
                } else {
                    BUTTON_MEDIUM
                }))
                .child(TEXT_SETTINGS_TITLE.apply_title(div().min_w_0().truncate().child(title)))
        };
        let waiting = form.loading_gallery;
        let equipped = form.equipped_skin();
        let count = form.tiles.len() - usize::from(equipped.is_some());
        let locked = form.write_locked();
        let skin = form.pending.or(equipped).map(Item::Skin);
        let skins = panel()
            .child(
                heading(tr!("皮肤库"))
                    .flex_nowrap()
                    .gap(ui_length(SPACE_S2))
                    .children(inline_hint.map(|hint| {
                        TEXT_CAPTION.apply(muted(hint, cx).flex_1().min_w_0().truncate())
                    }))
                    .child(
                        row()
                            .flex_none()
                            .gap(ui_length(SPACE_S1))
                            .children(
                                (!waiting && count + 1 > grid.columns * grid.skin_rows)
                                    .then(|| jump("skin-end", count, &form.skin_scroll)),
                            )
                            .children(
                                skin.filter(|item| item.local(form))
                                    .map(|item| more(item, form, cx)),
                            ),
                    ),
            )
            .when_else(
                waiting,
                |d| d.child(grid.placeholder(3, cx)),
                |d| {
                    d.child(Library::Skins { equipped }.grid(
                        grid,
                        count + 1,
                        &form.skin_scroll,
                        &form.skin_gesture,
                        cx,
                    ))
                },
            );
        let right = column()
            .gap(ui_length(if grid.short { SPACE_S2 } else { SPACE_S4 }))
            .w_full()
            .child(skins);
        let count = match &form.data {
            Some(Data::Online(w)) => w.capes.len(),
            Some(Data::Offline(_)) if !form.loading_local_capes => form.local_capes.len(),
            _ => {
                let content = if form.refreshing || form.loading_local_capes {
                    grid.placeholder(4, cx)
                } else {
                    muted(tr!("暂时无法预览披风"), cx)
                };
                return right.child(panel().child(heading(tr!("披风库"))).child(content));
            }
        };
        // A tried cape is saved together with the skin.
        let choice = form
            .saving_cape
            .or(form.selected_cape())
            .filter(|id| form.cape == Some(*id));
        let heading = heading(tr!("披风库")).child(
            row()
                .gap(ui_length(SPACE_S1))
                .children(
                    (count + usize::from(!form.online) > grid.columns * grid.cape_rows)
                        .then(|| jump("cape-end", count, &form.cape_scroll)),
                )
                .children(
                    form.selected_cape()
                        .filter(|id| Item::Cape(*id).local(form))
                        .map(|id| more(Item::Cape(id), form, cx)),
                )
                .children(choice.map(|id| {
                    Button::new("toggle-cape", tr!("隐藏披风"))
                        .loading_label(tr!("正在处理"))
                        .padding(SPACE_S2, SPACE_S1)
                        .size(ControlSize::Small)
                        .state(if form.saving_cape.is_some() {
                            ButtonState::Loading
                        } else {
                            ButtonState::disabled_if(locked)
                        })
                        .on_click(cx.listener(move |v, _, _, cx| v.toggle_cape(id, cx)))
                })),
        );
        let capes = panel().child(heading);

        right.child(if count == 0 && form.online {
            capes.child(muted(tr!("此账户暂无披风。"), cx))
        } else {
            capes.child(Library::Capes.grid(
                grid,
                count + usize::from(!form.online),
                &form.cape_scroll,
                &form.cape_gesture,
                cx,
            ))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_tiles_reserve_both_a_readable_figure_and_a_caption() {
        let grid = Grid::new(260., 182.);
        assert!(grid.horizontal());
        assert!(grid.image_height() >= logical::SPACE_S12);
        let text = grid.width - grid.image_height() * 0.5 - 3. * logical::SPACE_S1;
        assert!(text >= 3. * f32::from(TEXT_CAPTION.size));
    }

    #[test]
    fn only_the_thumbnail_lifts_for_a_quarter_second() {
        assert_eq!(trial_lift(Duration::ZERO), 0.);
        assert_eq!(trial_lift(Duration::from_millis(120)), 3.);
        assert_eq!(trial_lift(Duration::from_millis(240)), 0.);
        assert_eq!(trial_lift(Duration::from_secs(1)), 0.);
    }

    #[test]
    fn applying_a_skin_returns_the_previous_skin_to_the_same_visible_slot() {
        for old in 0..6 {
            for clicked in 0..5 {
                let mut tiles = [0, 1, 2, 3, 4, 5];
                let index = skin_index(clicked, Some(old));
                assert_ne!(index, old);
                tiles.swap(old, index);

                for position in 0..5 {
                    let expected = if position == clicked {
                        old
                    } else {
                        skin_index(position, Some(old))
                    };

                    assert_eq!(tiles[skin_index(position, Some(old))], expected);
                }
            }
        }

        assert_eq!(skin_index(0, None), 0);
    }

    #[test]
    fn both_rows_fit_at_the_header_breakpoint() {
        let height = minimum_pair_height();
        let grid = Grid::new(302., height);
        let used = 2. * (f32::from(BUTTON_SMALL + SPACE_S1) + grid.height + logical::SPACE_S2)
            + logical::SPACE_S2;

        assert_eq!(grid.height, MEASURE_WARDROBE_CELL_SHORT);
        assert!(used <= height);
    }

    #[test]
    fn phone_libraries_fit_three_tiles_and_keep_one_scroll_owner() {
        // The budget is the space between the shared wardrobe title and footer.
        for height in [160., 206., 232., 270.] {
            let grid = Grid::new(302., height);
            assert_eq!(grid.columns, 3);
            assert!(grid.width * 3. + 16. <= 302.);
            assert!(grid.image_height() >= 24.);
            assert_eq!((grid.skin_rows, grid.cape_rows), (1, 1));
        }

        assert_eq!(page_edge(px(0.), px(90.), px(-20.)), None);
        assert_eq!(page_edge(px(-10.), px(90.), px(20.)), None);
        assert_eq!(page_edge(px(0.), px(90.), px(20.)), Some(px(0.)));
        assert_eq!(page_edge(px(-90.), px(90.), px(-20.)), Some(px(-90.)));
    }

    #[test]
    fn both_libraries_fit_independently_of_item_count() {
        for width in [160., 240., 260., 302., 369., 370., 440.] {
            for height in [182., 244., 398., 480., 502., 620., 720., 844., 965., 1200.] {
                let grid = Grid::new(width, height);
                let used = (grid.width + 8.) * grid.columns as f32 - 8.;
                assert!(used <= width);
                assert!(width - used < grid.columns as f32);
                assert!((1..=3).contains(&grid.skin_rows));
                assert!((1..=2).contains(&grid.cape_rows));
                assert!((1..=3).contains(&grid.columns));
                assert!(grid.image_height() >= 24.);
                let total = (grid.skin_rows + grid.cape_rows) as f32 * (grid.height + 8.);
                if height >= 244. {
                    assert!(total + if grid.short { 80. } else { 108. } <= height);
                }
            }
        }
    }
}
