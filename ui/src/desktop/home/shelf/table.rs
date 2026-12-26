use super::*;
use crate::design_system::{InputState, motion_zone, selection_amount};
use crate::desktop::widgets::input;
use bamboo_ui_launch::history::playtime::Stats;
use gpui_kit::component::input::Input;

/// Allocated only when the tablet toolbar first appears. Keep edits across rotations,
/// but never let an off-screen field filter the cards or consume keyboard shortcuts.
pub(in crate::desktop::home) struct Tablet {
    active: bool,
    query: Entity<InputState>,
    list: bool,
    views: Option<Spring>,
    rows: gpui_kit::UniformListScrollHandle,
    row_focus: std::cell::Cell<Option<(ItemId, usize)>>,
    stats: std::collections::HashMap<ItemId, (String, String)>,
    stats_task: Option<gpui_kit::Task<()>>,
}

impl Tablet {
    fn new(window: &mut Window, cx: &mut Context<AppShell>) -> Self {
        let query = input("搜索最近游玩", window, cx, |view, _| {
            if let Some(tablet) = &mut view.home.tablet {
                tablet.rows.scroll_to_item(0, gpui_kit::ScrollStrategy::Top);
                tablet.row_focus.set(None);
            }
            view.home.scroll.set_offset(Default::default());
            view.home.selection = Default::default();
            view.home.pan = None;
            view.home.shelf = Instant::now();
        });

        Self {
            active: false,
            query,
            list: false,
            views: None,
            rows: gpui_kit::UniformListScrollHandle::new(),
            row_focus: Default::default(),
            stats: Default::default(),
            stats_task: None,
        }
    }

    pub(in crate::desktop::home) fn reset_rows(&mut self) {
        self.row_focus.set(None);
        self.stats_task = None;
    }

    pub(super) fn show_list(&self, m: Layout) -> bool {
        self.active && self.list && !m.stacked
    }
}

impl Home {
    pub(in crate::desktop::home) fn recent_search(&self) -> Option<&Entity<InputState>> {
        self.tablet.as_ref().filter(|t| t.active).map(|t| &t.query)
    }
}

impl AppShell {
    pub(in crate::desktop::home) fn sync_tablet(
        &mut self,
        m: Layout,
        visible: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let toolbar = visible && !m.pocket && m.shelf > 0.;
        if toolbar && self.home.tablet.is_none() {
            self.home.tablet = Some(Box::new(Tablet::new(window, cx)));
        }
        let Some(tablet) = &mut self.home.tablet else {
            return;
        };

        let active = toolbar && !self.library.instances.is_empty();
        if tablet.active != active {
            tablet.active = active;
            if !active && tablet.query.focus_handle(cx).is_focused(window) {
                self.page_focus.focus(window, cx);
            }
            // Android publishes back availability before laying out the shelf.
            if !tablet.query.read(cx).value().is_empty() {
                cx.notify();
            }
        }
        if !tablet.show_list(m) {
            tablet.reset_rows();
            return;
        }

        self.home.grid_size = None;
        if tablet.stats_task.is_none() {
            self.load_shelf_stats(cx);
        }
    }

    pub(super) fn empty_recent(&self, row: Div, message: &'static str, cx: &Context<Self>) -> Div {
        let Some(query) = self.home.recent_search() else {
            return row.child(message);
        };
        if query.read(cx).value().trim().is_empty() {
            return row.child(message).child(
                Button::labeled_icon("recent-all", tr!("查看全部实例"), IconName::LayoutGrid)
                    .variant(ButtonVariant::Ghost)
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.clear_instance_filters(window, cx);
                        view.navigate(Route::Instances, window, cx);
                    })),
            );
        }

        row.child(tr!("没有匹配的实例")).child(
            Button::new("home-clear", tr!("清除搜索"))
                .variant(ButtonVariant::Ghost)
                .on_click(cx.listener(|view, _, window, cx| {
                    if let Some(query) = view.home.recent_search() {
                        query.update(cx, |q, cx| q.set_value("", window, cx));
                    }
                })),
        )
    }

    fn change_shelf(&mut self, list: bool, cx: &mut Context<Self>) {
        let Some(tablet) = &mut self.home.tablet else {
            return;
        };
        if list == tablet.list {
            return;
        }
        let now = Instant::now();
        let current = tablet
            .views
            .unwrap_or(Spring::rest(f32::from(tablet.list), now));
        tablet.views = Some(current.aim(f32::from(list), now, Duration::from_millis(360)));
        self.home.pan = None;
        tablet.list = list;
        self.home.selection = Default::default();
        self.home.shelf = Instant::now();
        tablet.reset_rows();
        cx.notify();
    }

    fn load_shelf_stats(&mut self, cx: &mut Context<Self>) {
        // Search filters the same recent rows. Read each row once per visit to the table.
        let paths = self
            .recent_instances()
            .into_iter()
            .filter_map(|item| item.directory.clone().map(|dir| (item.id, dir)))
            .collect::<Vec<_>>();

        let task = cx.background_executor().spawn(async move {
            paths
                .into_iter()
                .filter_map(|(id, path)| Some((id, Stats::read(&path).ok()?.summary()?)))
                .collect::<std::collections::HashMap<_, _>>()
        });
        let Some(tablet) = &mut self.home.tablet else {
            return;
        };
        tablet.stats_task = Some(cx.spawn(async move |view, cx| {
            let data = task.await;
            let _ = view.update(cx, |view, cx| {
                if let Some(tablet) = &mut view.home.tablet {
                    tablet.stats = data;
                    cx.notify();
                }
            });
        }));
    }
}

impl Tablet {
    fn shelf_search(
        &self,
        view: &AppShell,
        m: Layout,
        window: &mut Window,
        cx: &mut Context<AppShell>,
    ) -> Div {
        let c = view.home.lighting.frame.colors;
        let dark = c.canvas.l < 0.5;
        let (f, sensor) = motion_zone("library-search", 250, window, cx);
        let focused = self.query.focus_handle(cx).is_focused(window);
        let open = focused || !self.query.read(cx).value().is_empty();
        let rest_bg = c.surface_raised.blend(c.surface_hover.opacity(f.hover));
        let bg = if open {
            if dark {
                c.surface.blend(c.surface_raised.opacity(0.45))
            } else {
                c.surface
            }
        } else {
            rest_bg
        };
        let input = Input::new(&self.query)
            .id("home-search")
            .accessibility_id("home-search")
            .aria_label(tr!("搜索最近游玩"))
            .appearance(false)
            .prefix(
                div()
                    .text_color(if open { c.accent } else { c.text_muted })
                    .child(effects::glyph(IconName::Search, 16., 0., 1.)),
            )
            .cleanable(true)
            .rounded_none()
            .h(BUTTON_MEDIUM)
            .px(SPACE_TIGHT)
            .w_full()
            .text_color(c.text)
            .text_size(TEXT_BODY.size * m.scale)
            .border_0();

        div()
            .relative()
            .w(METRIC_RECENT_SWITCHER * m.scale)
            .min_w_0()
            .child(div().absolute().inset_0().bg(bg).g2(Curve::Control))
            .child(input)
            .child(sensor)
            .when(open, |el| {
                el.child(
                    div()
                        .absolute()
                        .inset_0()
                        .border(px(2.))
                        .border_color(c.accent)
                        .g2_stroke(Curve::Control, px(2.)),
                )
            })
    }

    pub(super) fn header(
        &self,
        view: &AppShell,
        m: Layout,
        count: usize,
        window: &mut Window,
        cx: &mut Context<AppShell>,
    ) -> Div {
        let c = view.home.lighting.frame.colors;
        let narrow = m.inner() < 690. * m.scale;
        let has_instances = !view.library.instances.is_empty();
        let title = row()
            .gap(if narrow { SPACE_TIGHT } else { SPACE_S3 })
            .text_size(
                (if narrow {
                    TEXT_CARD_TITLE.size
                } else {
                    TEXT_H2.size
                }) * m.scale,
            )
            .line_height(TEXT_H2.line_height * m.scale)
            .font_weight(FontWeight::SEMIBOLD)
            .child(tr!("最近游玩"))
            .child(
                div()
                    .relative()
                    .top(px(if narrow { 1.5 } else { 2.5 } * m.scale))
                    .font_family("Google Sans Code")
                    .font_weight(FontWeight::MEDIUM)
                    .text_size(
                        (if narrow {
                            TEXT_CAPTION.size
                        } else {
                            TEXT_BODY.size
                        }) * m.scale,
                    )
                    .text_color(c.text_muted)
                    .child(format!("{count:02}")),
            );
        let mut position = f32::from(self.list);
        let mut engage = 1.;
        let now = Instant::now();
        if let Some(slide) = self.views
            && !cx.reduce_motion()
            && slide.moving(now)
        {
            window.request_animation_frame();
            position = slide.position(now);
            engage = effects::spring(slide.elapsed(now).as_secs_f32() / 0.35);
        }
        let views = row()
            .relative()
            .gap_0()
            .p(SPACE_MICRO)
            .border_1()
            .border_color(c.border)
            .bg(c.surface_hover.opacity(0.55))
            .g2(Curve::Control)
            .child(
                div()
                    .absolute()
                    .left(px(2. + position * 35.))
                    .top(px(2.))
                    .w(METRIC_SHORTCUT_WIDTH)
                    .h(BUTTON_SMALL)
                    .bg(c.surface_raised)
                    .g2(Curve::Chip)
                    .rounded(RADIUS_SM)
                    .shadow(vec![
                        shadow(c.shadow.opacity(0.17), 2., 4., 0.),
                        shadow(c.border.opacity(0.7), 0., 0., 1.),
                    ]),
            )
            .children(
                [
                    ("home-grid", tr!("网格"), IconName::LayoutGrid, false),
                    ("home-list", tr!("列表"), IconName::List, true),
                ]
                .map(|(key, label, glyph, list)| {
                    let active = list == self.list;
                    Button::animated(key, label, 300, move |f| {
                        let pop = if active { 1. - engage } else { 0. };
                        let t = if active { 1. } else { f.hover };
                        let scale = f.icon_scale() - pop * 0.15;
                        row()
                            .justify_center()
                            .w(METRIC_SHORTCUT_WIDTH)
                            .h(BUTTON_SMALL)
                            .relative()
                            .top(px(pop + f.icon_depth))
                            .text_color(c.text_muted.blend(c.accent.opacity(t)))
                            .child(effects::glyph(glyph, 17., 0., scale))
                    })
                    .selected_in_content(active)
                    .layout_scale(0.84)
                    .on_click(cx.listener(move |view, _, _, cx| view.change_shelf(list, cx)))
                }),
            );
        let add = view
            .new_instance_button("home-new-instance", ButtonVariant::Outline, cx)
            .padding(SPACE_S4, SPACE_TIGHT)
            .track_focus(&view.home_create_focus);
        row()
            .h(px(m.desktop_tools))
            .flex_none()
            .w_full()
            .gap(SPACE_S3)
            .when(!narrow, |el| {
                el.child(
                    Button::with_content("home-all-instances", tr!("全部实例"), title)
                        .padding(SPACE_S0, SPACE_S0)
                        .tile()
                        .variant(ButtonVariant::Ghost)
                        .on_click(cx.listener(|view, _, window, cx| {
                            view.navigate(Route::Instances, window, cx)
                        })),
                )
            })
            .child(div().flex_1())
            .when(has_instances, |el| {
                el.child(self.shelf_search(view, m, window, cx))
                    .when(!narrow, |el| el.child(views).child(divider(20., c.border)))
                    .when(m.inner() > 444. * m.scale, |el| {
                        el.child(view.import_home(cx))
                    })
                    .child(add)
            })
    }
}

#[derive(Clone, Copy)]
struct Columns {
    scale: f32,
    unit: f32,
    recent: bool,
    total: bool,
}

impl Columns {
    fn new(m: Layout) -> Self {
        let width = m.inner() / m.scale;
        let recent = width >= 680.;
        let total = width >= 960.;
        let tracks = 4. + 1.2 * f32::from(recent) + f32::from(total);
        let gaps = 3. + f32::from(recent) + f32::from(total);
        let unit = (width - 64. - 12. * gaps) / tracks;

        Self {
            scale: m.scale,
            unit,
            recent,
            total,
        }
    }

    fn line(&self, name: Div, fields: [String; 4], last: Div) -> Div {
        let s = self.scale;
        let [version, loader, stamp, duration] = fields;
        let text = |value, span| {
            div()
                .flex_none()
                .w(px(span * self.unit * s))
                .truncate()
                .child(value)
        };

        row()
            .w_full()
            .gap(SPACE_S3 * s)
            .px(SPACE_S4 * s)
            .child(name.flex_1().min_w_0().truncate())
            .child(text(version, 1.))
            .child(text(loader, 1.))
            .when(self.recent, |el| el.child(text(stamp, 1.2)))
            .when(self.total, |el| el.child(text(duration, 1.)))
            .child(last.w(METRIC_TASK_ACTION * s).flex_none())
    }
}

impl Tablet {
    pub(super) fn rows(
        &self,
        view: &AppShell,
        ids: Vec<ItemId>,
        selected: Option<usize>,
        m: Layout,
        window: &Window,
        cx: &Context<AppShell>,
    ) -> Div {
        let c = view.home.lighting.frame.colors;
        // Repainting the scene must not override a manual scroll.
        let focus = selected.map(|i| (ids[i], i));
        if self.row_focus.replace(focus) != focus
            && let Some((_, index)) = focus
        {
            self.rows
                .scroll_to_item(index, gpui_kit::ScrollStrategy::Nearest);
        }

        let grid = Columns::new(m);
        let s = grid.scale;
        let title = div().pl(SPACE_S16 * s).child(tr!("实例名称"));
        let headings = [
            tr!("游戏版本").into(),
            tr!("加载器").into(),
            tr!("上次游玩").into(),
            tr!("游戏时长").into(),
        ];
        let t = progress(Some(view.home.shelf), 0., 420., window, cx);
        let head = grid
            .line(title, headings, div())
            .h(BUTTON_MEDIUM * s)
            .flex_none()
            .text_size(TEXT_LABEL.size * s)
            .text_color(c.text_muted)
            .border_b_1()
            .border_color(c.border);
        let rows = gpui_kit::uniform_list(
            "home-rows",
            ids.len(),
            cx.processor(move |view, range: std::ops::Range<usize>, window, cx| {
                range
                    .filter_map(|index| {
                        let id = ids[index];
                        let item = view.library.instance(id)?;
                        let selected = Some(index) == selected;
                        let amount =
                            selection_amount(("line-selected", id).into(), selected, window, cx);
                        let world = landscape(item);
                        let dark = night(cx);
                        let level = view.home.lighting.frame.thumbnail;
                        let (last, duration) = view
                            .home
                            .tablet
                            .as_ref()?
                            .stats
                            .get(&id)
                            .cloned()
                            .unwrap_or_else(|| ("—".into(), "—".into()));
                        let fields = [
                            item.version.clone(),
                            item.loader.label().into(),
                            last,
                            duration,
                        ];
                        let name = div()
                            .pl(SPACE_S16 * s)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(TEXT_ACTION.size * s)
                            .text_color(c.text.blend(c.accent.opacity(amount)))
                            .child(item.name.clone());
                        let more = div().child(view.home_more(item, cx));
                        let badge =
                            crate::desktop::instance_icons::landscape_badge(item, px(20. * s), cx);
                        let title = item.name.clone();
                        let button = Button::animated(("home-line", id), title, 380, move |f| {
                            let underlay = c.surface_hover.opacity(f.tint);
                            let fill = underlay.blend(c.surface_selected.opacity(amount));
                            let y = s * (-2. * f.hover * (1. - f.depth) + f.depth);
                            let art = div()
                                .absolute()
                                .left(px(14. * s))
                                .top(px(10. * s))
                                .w(METRIC_TASK_NAME * s)
                                .h(METRIC_PANEL_ROW * s)
                                .child(miniature(id, world, dark, level, None, y))
                                .children(badge);

                            grid.line(name, fields, more)
                                .relative()
                                .h(METRIC_TASK_ROW * s)
                                .text_size(TEXT_BODY.size * s)
                                .text_color(c.text)
                                .bg(fill.blend(c.accent.opacity(0.08 * f.depth)))
                                .border_b_1()
                                .border_color(c.border)
                                .child(art)
                                .child(
                                    div()
                                        .absolute()
                                        .left_0()
                                        .h_full()
                                        .w(STROKE_SELECTION * s)
                                        .bg(c.accent.opacity(amount)),
                                )
                        })
                        .full_width()
                        .selected_in_content(selected)
                        .on_click(cx.listener(
                            move |view, _, window, cx| {
                                view.choose_home_tile(id, window, cx);
                            },
                        ));

                        Some(div().w_full().child(view.home_context(id, button, cx)))
                    })
                    .collect::<Vec<_>>()
            }),
        );

        lift(t)
            .w_full()
            .h(px(m.shelf - 2.))
            .border_t_1()
            .border_color(c.text)
            .flex()
            .flex_col()
            .child(head)
            .child(rows.track_scroll(&self.rows).flex_1().min_h_0())
    }
}
