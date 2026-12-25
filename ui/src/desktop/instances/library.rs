use super::*;
use gpui_kit::FontWeight;

pub(super) use bamboo_ui_instances::rows::Grid;

impl AppShell {
    fn library_scopes(
        &self,
        updates: usize,
        grid: Grid,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let scale = self.appearance.ui_scale();
        let dense = grid.left < px(390.) * scale;
        let short = (grid.wide && grid.left < px(326.) * scale)
            || (grid.columns == 1 && grid.card < px(540.) * scale);
        let scopes = Self::scope_choices(updates, short).map(|(scope, label)| {
            let icon = match scope {
                Scope::All => IconName::Package,
                Scope::Favorites => IconName::Star,
                Scope::Updates => IconName::RefreshCw,
            };
            (scope, label.into(), icon)
        });

        crate::desktop::staging::category_tabs(
            &self.scope_marker,
            "instance-scope",
            scopes,
            self.instance_list.scope,
            super::super::home::palette(cx),
            if dense { [13., 4., 3.] } else { [15., 10., 6.] },
            window,
            cx,
            |scope, button| {
                button.on_click(cx.listener(move |view, _, _, cx| {
                    view.select_scope(scope, cx);
                }))
            },
        )
    }

    pub(super) fn library_header(
        &self,
        page: PageScaffold,
        grid: Grid,
        count: String,
        updates: usize,
        actions: Div,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PageScaffold {
        let span = grid.card * grid.columns as f32 + grid.gap * (grid.columns - 1) as f32;
        let filters = self.library_controls(span, window, cx).w(span);
        let scopes = self.library_scopes(updates, grid, window, cx);
        let count = muted(count, cx)
            .id("instance-result-count")
            .role(Role::Status);
        let (top, bottom) = if grid.wide {
            (px(crate::desktop::staging::TOP), SPACE_S3)
        } else if grid.short {
            (SPACE_MICRO, SPACE_S2)
        } else {
            (SPACE_S3, SPACE_S3)
        };
        let page = page
            .gutter(grid.padding)
            .title_companion(Some(count))
            .header_padding(top, bottom);
        if grid.wide {
            let search = div()
                .flex_1()
                .min_w_0()
                .child(self.instance_search(grid.card, window, cx));
            let actions = row()
                .w(span)
                .gap(grid.gap)
                .child(search)
                .child(actions.flex_none());
            let toolbar = row()
                .gap_0()
                .child(div().min_w_0().flex_1().child(scopes))
                .child(filters);
            page.actions(actions).toolbar(toolbar)
        } else {
            let top = row().gap(SPACE_S2).child(scopes).child(
                div()
                    .min_w_0()
                    .flex_1()
                    .child(self.instance_search(span * 0.5, window, cx)),
            );
            page.actions(actions)
                .toolbar(column().gap(SPACE_S2).child(top).child(filters))
        }
    }

    pub(super) fn library_grid(
        &self,
        items: &[(usize, &Instance)],
        grid: Grid,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let owner = cx.weak_entity();
        let scale = self.appearance.ui_scale();
        let counts =
            bamboo_ui_instances::rows::CardCounts::new(grid.card, scale, |s, font, weight| {
                let mut style = window.text_style();
                style.font_weight = weight;
                px(crate::desktop::staging::line_width(s, font, &style, window))
            });
        let rows = items.chunks(grid.columns).map(|chunk| {
            row()
                .flex_shrink_0()
                .gap(grid.gap)
                .h(grid.row)
                .children(chunk.iter().map(|(_, item)| {
                    div().w(grid.card).h_full().child(self.library_card(
                        item,
                        grid,
                        counts,
                        owner.clone(),
                        cx,
                    ))
                }))
        });
        let cards = column().gap(grid.row_gap).children(rows);
        // Keep the first row anchored when a search or filter changes the result count.
        let scroll = self.instance_list.grid_scroll.0.borrow();
        column().gap_0().pl(grid.left).flex_1().min_h_0().child(
            crate::design_system::scrollable("instance-page-cards", &scroll.base_handle, cards)
                .flex_1(),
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
        let first = current.saturating_sub(1).min(pages.saturating_sub(3));
        let summary = tr_format!(
            "第 {}–{} 个，共 {} 个",
            start + 1,
            (start + size).min(total),
            total
        );
        let controls = row()
            .gap(SPACE_S1)
            .child(self.library_step(false, current, pages, size, cx))
            .children((first..pages).take(3).map(|target| {
                let number = target + 1;
                let label = tr_format!("第 {number} 页", number = number);
                let active = target == current;
                let c = super::super::home::palette(cx);
                Button::animated(("instances-page", number), label, 160, move |f| {
                    row()
                        .justify_center()
                        .size(ui_length(BUTTON_MEDIUM))
                        .bg(c.surface_hover.opacity(f.hover))
                        .g2(Curve::Control)
                        .text_color(if active { c.accent } else { c.text })
                        .when(active, |el| el.font_weight(FontWeight::BOLD))
                        .child(number.to_string())
                })
                .focus_curve(Curve::Control)
                .selected_in_content(active)
                .on_click(
                    cx.listener(move |view, _, _, cx| view.turn_library_page(target * size, cx)),
                )
            }))
            .child(self.library_step(true, current, pages, size, cx));
        row()
            .justify_center()
            .flex_shrink_0()
            .gap(SPACE_S3)
            .h(ui_length(BUTTON_LARGE))
            .child(TEXT_CAPTION.apply(muted(summary, cx)))
            .child(controls)
    }

    fn library_step(
        &self,
        next: bool,
        current: usize,
        pages: usize,
        size: usize,
        cx: &Context<Self>,
    ) -> Button {
        let (id, title, icon, target) = if next {
            (
                "instances-next",
                tr!("下一页"),
                IconName::ChevronRight,
                current + 1,
            )
        } else {
            (
                "instances-prev",
                tr!("上一页"),
                IconName::ChevronLeft,
                current.saturating_sub(1),
            )
        };
        Button::icon_only(id, title, icon)
            .variant(ButtonVariant::Ghost)
            .state(ButtonState::disabled_if(
                target == current || target >= pages,
            ))
            .on_click(cx.listener(move |view, _, _, cx| view.turn_library_page(target * size, cx)))
    }

    fn turn_library_page(&mut self, anchor: usize, cx: &mut Context<Self>) {
        let previous = self.instance_list.page_anchor;
        if previous == anchor {
            return;
        }

        let offset = if anchor > previous {
            SPACE_S3
        } else {
            -SPACE_S3
        };
        self.page_motion = Some(PageMotion::slide_from(offset));
        self.instance_list.page_anchor = anchor;
        self.instance_list.reset_scroll();
        cx.notify();
    }
}
