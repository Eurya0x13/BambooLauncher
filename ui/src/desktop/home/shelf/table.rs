use super::*;
use crate::design_system::selection_amount;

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

impl AppShell {
    pub(super) fn home_table(
        &self,
        ids: Vec<ItemId>,
        chosen: Option<ItemId>,
        m: Layout,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let c = self.home.lighting.frame.colors;
        let grid = Columns::new(m);
        let s = grid.scale;
        let title = div().pl(SPACE_S16 * s).child(tr!("实例名称"));
        let headings = [
            tr!("游戏版本").into(),
            tr!("加载器").into(),
            tr!("上次游玩").into(),
            tr!("游戏时长").into(),
        ];
        let t = progress(Some(self.home.shelf), 0., 420., window, cx);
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
                        let selected = Some(id) == chosen;
                        let amount =
                            selection_amount(("line-selected", id).into(), selected, window, cx);
                        let world = landscape(item);
                        let dark = night(cx);
                        let level = view.home.lighting.frame.thumbnail;
                        let (last, duration) = view
                            .home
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
                                .child(miniature(id, world, dark, level, 1., y))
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
            .child(rows.track_scroll(&self.home.rows).flex_1().min_h_0())
    }
}
