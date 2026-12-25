use super::*;

pub(super) fn preview_button(
    id: ItemId,
    compact: bool,
    c: Palette,
    cx: &Context<AppShell>,
) -> Button {
    Button::animated("fact-view", tr!("沉浸预览"), 280, move |f| {
        row()
            .relative()
            .top(px(f.depth))
            .text_color(c.accent)
            .text_size(if compact {
                TEXT_CAPTION.size
            } else {
                TEXT_LABEL.size
            })
            .h(BUTTON_MEDIUM)
            .gap(SPACE_S2)
            .child(tr!("沉浸预览"))
            .child(effects::glyph(
                IconName::Maximize,
                14.,
                0.,
                1. + 0.1 * f.hover,
            ))
    })
    .on_click(cx.listener(move |view, _, window, cx| {
        view.dismiss_composer(window, cx);
        view.select_home_instance(id, cx);
        view.expand_home(true, window, cx);
    }))
}

impl AppShell {
    pub(in crate::desktop) fn inspect_home(
        &mut self,
        id: ItemId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.home.composer.is_some() || self.route != Route::Home {
            return;
        }
        let Some(item) = self.library.instance(id) else {
            return;
        };

        let focus = cx.focus_handle();
        focus.focus(window, cx);
        self.home.composer = Some(Composer {
            content: Content::Inspect(id),
            world: landscape(item),
            previous: None,
            opened: Instant::now(),
            focus,
        });
        self.home_stats(Some(id), cx);
        cx.notify();
    }

    pub(super) fn inspection(
        &self,
        sheet: &Composer,
        id: ItemId,
        compact: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let Some(item) = self.library.instance(id) else {
            return div().child(tr!("实例不存在"));
        };
        let c = palette(cx);
        let (last, duration) = self
            .home
            .stats
            .get(&id)
            .cloned()
            .unwrap_or_else(|| ("—".into(), "—".into()));
        let fields = [
            (tr!("游戏版本"), format!("Minecraft {}", item.version)),
            (tr!("加载器"), item.loader.label().to_string()),
            (tr!("上次游玩"), last),
            (tr!("累计时长"), duration),
        ];

        let title = row()
            .w_full()
            .gap(SPACE_COMPACT)
            .mb(if compact { SPACE_MICRO } else { SPACE_S2 })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(if compact {
                        TEXT_H2.size
                    } else {
                        TEXT_DISPLAY.size
                    })
                    .line_height(if compact {
                        TEXT_H2.line_height
                    } else {
                        TEXT_H1.line_height
                    })
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(item.name.clone()),
            )
            .child(self.instance_status(item, cx));

        let body = column()
            .id("fact-fields")
            .gap_0()
            .min_h_0()
            .flex_1()
            .overflow_y_scroll()
            .child(sheet.reveal(0, window, cx).child(title))
            .children(fields.into_iter().enumerate().map(|(i, (label, data))| {
                let line = row()
                    .w_full()
                    .gap(SPACE_S3)
                    .h(if compact {
                        BUTTON_SMALL
                    } else {
                        METRIC_QUICK_ROW
                    })
                    .border_b_1()
                    .border_color(c.border)
                    .text_color(c.text_muted)
                    .child(label)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_right()
                            .text_color(c.text)
                            .font_weight(FontWeight::MEDIUM)
                            .child(data),
                    );

                sheet.reveal(i + 1, window, cx).child(line)
            }));

        let manage = bare("fact-manage", tr!("实例管理"), compact, c).on_click(cx.listener(
            move |view, _, window, cx| {
                view.dismiss_composer(window, cx);
                view.open_detail(id, window, cx);
            },
        ));
        let edit = Button::animated("fact-edit", tr!("编辑实例"), 260, move |f| {
            row()
                .h(if compact {
                    BUTTON_MEDIUM
                } else {
                    METRIC_SECTION_HEADER
                })
                .gap(if compact { SPACE_S1 } else { SPACE_S2 })
                .px(if compact { SPACE_S2 } else { SPACE_S4 })
                .relative()
                .top(px(f.depth))
                .border_1()
                .text_color(c.text.blend(c.accent.opacity(f.tint)))
                .border_color(c.border_control.blend(c.accent.opacity(f.tint)))
                .child(effects::glyph(
                    IconName::Pencil,
                    18.,
                    0.,
                    1. - f.depth * 0.12,
                ))
                .child(tr!("编辑实例"))
        })
        .on_click(cx.listener(move |view, _, window, cx| {
            view.dismiss_composer(window, cx);
            view.compose_home(Some(id), window, cx);
        }));
        let launch = if self.launch_blocked(id) {
            self.launch_button("inspect-busy", id, cx)
        } else {
            effects::action(
                "inspect-launch",
                tr!("启动游戏"),
                IconName::Play,
                compact,
                item.content_directory().is_some(),
                cx,
            )
            .on_click(cx.listener(move |view, _, window, cx| {
                view.dismiss_composer(window, cx);
                view.launch_from(id, Route::Home, None, window, cx);
            }))
        };

        let actions = row()
            .w_full()
            .flex_none()
            .gap(if compact { SPACE_S1 } else { SPACE_S2 })
            .child(manage)
            .child(div().flex_1())
            .child(edit)
            .child(launch);

        column()
            .flex_1()
            .min_h_0()
            .gap(if compact { SPACE_TIGHT } else { SPACE_COMPACT })
            .child(body)
            .child(sheet.reveal(5, window, cx).child(actions))
    }
}
