use super::*;

impl AppShell {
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
            .gap(px(10.))
            .mb(px(if compact { 2. } else { 9. }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(if compact { 21. } else { 28. }))
                    .line_height(px(if compact { 26. } else { 34. }))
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
                    .gap(px(12.))
                    .h(px(if compact { 34. } else { 47. }))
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
                .h(px(if compact { 36. } else { 40. }))
                .gap(px(if compact { 5. } else { 9. }))
                .px(px(if compact { 8. } else { 15. }))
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
            .gap(px(if compact { 5. } else { 9. }))
            .child(manage)
            .child(div().flex_1())
            .child(edit)
            .child(launch);

        column()
            .flex_1()
            .min_h_0()
            .gap(px(if compact { 6. } else { 10. }))
            .child(body)
            .child(sheet.reveal(5, window, cx).child(actions))
    }
}
