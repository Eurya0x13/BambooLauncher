use super::menu::Item;
use super::*;
use crate::design_system::{icon, list_scrollbar};
use gpui_kit::{Animation, AnimationExt as _, Div, WeakEntity, uniform_list};
use gpui_kit::{MouseButton, TouchPhase};
use std::sync::{Once, OnceLock};

// Only the two bundled projections outlive the page.
#[derive(Default)]
pub(super) struct Thumbnail {
    started: Once,
    image: OnceLock<Arc<gpui_kit::RenderImage>>,
}

impl Preview {
    fn thumbnail(
        &self,
        owner: WeakEntity<AppShell>,
        cx: &App,
    ) -> Option<Arc<gpui_kit::RenderImage>> {
        self.thumbnail.started.call_once(|| {
            let cache = Arc::downgrade(&self.thumbnail);
            let atlas = self.atlas.clone();
            let model = self.skin.model;
            let task = cx.background_executor().spawn(async move {
                let frame = model::thumbnail(&atlas, model);
                Arc::new(gpui_kit::RenderImage::new(vec![image::Frame::new(frame)]))
            });

            cx.spawn(async move |cx| {
                let image = task.await;
                if let Some(cache) = cache.upgrade() {
                    let _ = cache.image.set(image);
                    let _ = owner.update(cx, |_, cx| cx.notify());
                }
            })
            .detach();
        });
        self.thumbnail.image.get().cloned()
    }
}

#[derive(Clone, Copy)]
struct Grid {
    columns: usize,
    width: f32,
    height: f32,
    skin_rows: usize,
    cape_rows: usize,
    compact: bool,
    short: bool,
}

impl Grid {
    fn placeholder(self, count: usize, cx: &App) -> Div {
        let fill = palette(cx).text_muted.opacity(0.10);

        row()
            .gap(ui_length(SPACE_S2))
            .h(ui_length(px(self.height + 8.)))
            .children((0..count.min(self.columns)).map(|_| {
                column()
                    .w(ui_length(px(self.width)))
                    .h(ui_length(px(self.height)))
                    .items_center()
                    .justify_center()
                    .gap(ui_length(SPACE_S2))
                    .child(
                        div()
                            .w(ui_length(px(24.)))
                            .h(ui_length(px(self.image_height() * 0.8)))
                            .bg(fill),
                    )
                    .child(div().w(ui_length(px(48.))).h(ui_length(px(8.))).bg(fill))
            }))
    }

    fn image_height(self) -> f32 {
        self.height - if self.short { 44. } else { 56. }
    }

    fn new(width: f32, height: f32) -> Self {
        // Leave room for both headings, page chrome, padding and the scroll thumb.
        let compact = height < 620. || width < 370.;
        let short = height < 440.;
        let space = width - if compact { 30. } else { 46. };

        let columns = ((space + 8.) / if short { 94. } else { 112. })
            .floor()
            .clamp(1., 8.) as usize;
        let width = (((space + 8.) / columns as f32) - 8.)
            .floor()
            .clamp(if short { 86. } else { 92. }, 148.);

        let budget = height
            - if short {
                182.
            } else if compact {
                264.
            } else {
                344.
            };

        let rows = (budget / 140.).floor().clamp(2., 5.) as usize;
        let height = (budget / rows as f32 - 8.).floor().clamp(
            if short { 68. } else { 100. },
            if short { 100. } else { 152. },
        );

        Self {
            columns,
            width,
            height,
            skin_rows: rows.div_ceil(2),
            cape_rows: rows / 2,
            compact,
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
        let list = uniform_list(self.id(), rows, move |range, _, cx| {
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
                        .h(ui_length(px(grid.height + 8.)))
                        .children((start..count.min(start + grid.columns)).map(|i| {
                            let tile =
                                match self {
                                    Self::Skins { .. } if i + 1 == count => {
                                        add_skin(grid, !form.can_import(true), owner.clone(), cx)
                                    }
                                    Self::Skins { equipped } => {
                                        let index = skin_index(i, equipped);
                                        view.skin_tile(grid, form, index, owner.clone(), cx)
                                    }
                                    Self::Capes if !form.online && i + 1 == count => {
                                        let owner = owner.clone();

                                        add_frame(grid, cx)
                                            .child(
                                                add_button(
                                                    grid,
                                                    tr!("导入披风"),
                                                    "64×32 PNG",
                                                    !form.can_import(false),
                                                )
                                                .on_click(move |_, window, cx| {
                                                    let _ = owner.update(cx, |v, cx| {
                                                        v.choose_texture(None, window, cx)
                                                    });
                                                }),
                                            )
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
            .when(cfg!(target_os = "android") && rows > visible, |pane| {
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
                    .h(ui_length(px((grid.height + 8.) * visible as f32))),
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
    let trigger = Button::with_content(id, tr!("素材操作"), icon(IconName::Ellipsis))
        .size(ControlSize::Small)
        .padding(SPACE_S2, SPACE_S1)
        .min_width(BUTTON_SMALL)
        .variant(ButtonVariant::Ghost);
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
            .gap(SPACE_S1)
            .child(TEXT_CAPTION.apply(div().child(count.to_string())))
            .child(icon(if at_end {
                IconName::ChevronsUp
            } else {
                IconName::ChevronsDown
            })),
    )
    .size(ControlSize::Small)
    .tile()
    .padding(SPACE_S1, SPACE_S1)
    .variant(ButtonVariant::Ghost)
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

fn add_frame(grid: Grid, cx: &App) -> Div {
    div()
        .w_full()
        .h(ui_length(px(grid.height)))
        .border_1()
        .border_dashed()
        .border_color(palette(cx).border_control)
}

fn add_button(grid: Grid, label: &'static str, format: &'static str, locked: bool) -> Button {
    Button::with_content(
        "add-texture",
        label,
        column()
            .w_full()
            .items_center()
            .gap(if grid.short { Pixels::ZERO } else { SPACE_S2 })
            .child(icon(IconName::Plus))
            .child(TEXT_LABEL.apply(div().child(label)))
            .child(TEXT_CAPTION.apply(div().child(format))),
    )
    .tile()
    .full_width()
    .fill_height(px(grid.height - 2.))
    .padding(SPACE_S1, SPACE_S1)
    .state(ButtonState::disabled_if(locked))
    .variant(ButtonVariant::Ghost)
}

fn add_skin(grid: Grid, locked: bool, owner: WeakEntity<AppShell>, cx: &App) -> AnyElement {
    let colors = palette(cx);
    let button = add_button(grid, tr!("导入皮肤"), "PNG", locked);

    if locked {
        return add_frame(grid, cx).child(button).into_any_element();
    }

    add_frame(grid, cx)
        .child(
            gpui_kit::base::Popover::new("choose-arm-type")
                .anchor(gpui_kit::Anchor::TopRight)
                .offset(SPACE_S1)
                .trigger_with(move |_, _, _| button.into_any_element())
                .content(move |_, _, cx| {
                    let popup = cx.weak_entity();

                    column()
                        .w(ui_length(px(224.)))
                        .p(SPACE_S2)
                        .gap(SPACE_S2)
                        .bg(colors.surface)
                        .border(STROKE_CONTROL)
                        .border_color(colors.border_control)
                        .child(
                            TEXT_CAPTION.apply(
                                div()
                                    .text_color(colors.text_muted)
                                    .whitespace_normal()
                                    .child(tr!("选择 PNG 皮肤，64×32 仅支持粗手臂。")),
                            ),
                        )
                        .child(row().gap(SPACE_S2).children(
                            [Model::Classic, Model::Slim].into_iter().enumerate().map(
                                |(i, model)| {
                                    let popup = popup.clone();
                                    let owner = owner.clone();

                                    div().flex_1().child(
                                        Button::new(("choose-skin", i), model_label(model))
                                            .tile()
                                            .full_width()
                                            .variant(ButtonVariant::Outline)
                                            .on_click(move |_, window, cx| {
                                                let _ = popup.update(cx, |state, cx| {
                                                    state.dismiss(window, cx)
                                                });
                                                let _ = owner.update(cx, |view, cx| {
                                                    view.choose_texture(Some(model), window, cx)
                                                });
                                            }),
                                    )
                                },
                            ),
                        ))
                        .into_any_element()
                }),
        )
        .into_any_element()
}

impl AppShell {
    fn skin_tile(
        &self,
        grid: Grid,
        form: &Form,
        index: usize,
        owner: WeakEntity<Self>,
        cx: &App,
    ) -> AnyElement {
        let tile = &form.tiles[index];
        let selected = form.pending == Some(index);
        let side = ui_length(px(grid.image_height()));
        let image = div().size(side).children(
            tile.preview
                .thumbnail(owner.clone(), cx)
                .map(|t| img(t).size_full()),
        );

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
                form.busy && !form.refreshing && form.saving_cape.is_none(),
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
        let h = grid.image_height();
        let image = div()
            .w_full()
            .h(ui_length(px(h)))
            .flex()
            .items_center()
            .justify_center();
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
            " "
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
        let image = if selected && !cx.reduce_motion() {
            image
                .with_animation(
                    ("texture-lift", index),
                    Animation::new(MOTION_NORMAL),
                    |image, t| {
                        image
                            .relative()
                            .bottom(SPACE_S1 * 0.75 * (std::f32::consts::PI * t).sin().powi(2))
                    },
                )
                .into_any_element()
        } else {
            image.into_any_element()
        };

        let content = column()
            .gap_0()
            .items_center()
            .w_full()
            .child(image)
            .child(TEXT_LABEL.apply(div().max_w_full().truncate().child(name.to_owned())))
            .child(
                TEXT_CAPTION
                    .apply(muted(caption, cx).when(selected, |d| d.text_color(palette(cx).accent))),
            );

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
        stacked: bool,
        cx: &Context<Self>,
    ) -> Div {
        let grid = Grid::new(width, height);
        form.columns.set(grid.columns);
        let panel = || {
            self.workspace_panel(cx)
                .when(grid.compact, |d| d.p(SPACE_S2).pb(SPACE_S1).gap(SPACE_S1))
                .when(grid.short, |d| d.pt(SPACE_S1).pb_0())
        };
        let heading = |number, title| {
            self.detail_section(number, title, cx)
                .when(grid.short, |h| {
                    h.min_h(BUTTON_SMALL + SPACE_S1).pb(SPACE_S1)
                })
        };
        let waiting = form.gallery_pending();
        let equipped = form.equipped_skin();
        let count = form.tiles.len() - usize::from(equipped.is_some());
        let locked = form.write_locked();
        let skin = form.pending.or(equipped).map(Item::Skin);
        let skins = panel()
            .child(
                heading("02", tr!("皮肤库")).flex_nowrap().child(
                    row()
                        .min_w_0()
                        .gap(SPACE_S1)
                        .child(
                            TEXT_LABEL.apply(div().min_w_0().truncate().child(form.name.clone())),
                        )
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
            .gap(if grid.short { SPACE_S2 } else { SPACE_S4 })
            .when_else(stacked, |d| d.w_full(), |d| d.flex_1())
            .child(skins);
        let count = match &form.data {
            Some(Data::Online(w)) => w.capes.len(),
            Some(Data::Offline(_)) if !form.loading_local_capes => form.local_capes.len(),
            _ => {
                return right.child(panel().child(heading("03", tr!("披风库"))).children(
                    (form.refreshing || form.loading_local_capes).then(|| grid.placeholder(4, cx)),
                ));
            }
        };
        let choice = form.saving_cape.or(form.selected_cape());
        let heading = heading("03", tr!("披风库")).child(
            row()
                .gap(SPACE_S1)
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
                    Button::new(
                        "toggle-cape",
                        if form.cape == Some(id) {
                            tr!("隐藏披风")
                        } else {
                            tr!("穿戴披风")
                        },
                    )
                    .variant(ButtonVariant::Outline)
                    .tile()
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
    fn phone_libraries_fit_three_tiles_and_keep_one_scroll_owner() {
        for height in [336., 360., 390., 420.] {
            let grid = Grid::new(324., height);
            assert_eq!(grid.columns, 3);
            assert!(grid.width * 3. + 16. <= 294.);
            assert!(grid.image_height() >= 24.);
            assert!(2. * (grid.height + 8.) + 182. <= height);
        }

        assert_eq!(page_edge(px(0.), px(90.), px(-20.)), None);
        assert_eq!(page_edge(px(-10.), px(90.), px(20.)), None);
        assert_eq!(page_edge(px(0.), px(90.), px(20.)), Some(px(0.)));
        assert_eq!(page_edge(px(-90.), px(90.), px(-20.)), Some(px(-90.)));
    }

    #[test]
    fn both_libraries_fit_independently_of_item_count() {
        for width in [240., 310., 369., 370., 548., 720., 1600.] {
            for height in [480., 502., 540., 619., 620., 720., 844., 965., 1200.] {
                let grid = Grid::new(width, height);
                let gutters = if grid.compact { 30. } else { 46. };

                assert!((92. ..=148.).contains(&grid.width));
                assert!((100. ..=152.).contains(&grid.height));
                assert!((grid.width + 8.) * grid.columns as f32 - 8. <= width - gutters);
                assert!((1..=3).contains(&grid.skin_rows));
                assert!((1..=2).contains(&grid.cape_rows));
                let used = (grid.skin_rows + grid.cape_rows) as f32 * (grid.height + 8.);
                assert!(used <= height - if grid.compact { 264. } else { 344. });
            }
        }
    }
}
