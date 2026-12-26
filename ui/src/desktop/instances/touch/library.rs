use super::*;
use crate::desktop::{
    home::night,
    staging::{filter_sheet, filter_toggle, line_width, touch_tabs_width},
};
use bamboo_ui_home::thumbnail::Thumbnail;

impl AppShell {
    /// The page and the live island share these measurements, taken from the translated labels.
    pub(in crate::desktop::instances) fn mobile_library_metrics(&self, window: &Window) -> Library {
        let (_, _, width, height) = viewport(window);
        let scale = self.appearance.ui_scale();
        let bar = Layout::new(width.max(1.), height.max(1.), scale, true);
        // Count every group, so choosing one never moves the island.
        let updates = self
            .library
            .instances
            .iter()
            .filter(|item| item.has_mod_updates())
            .count();
        let mut style = window.text_style();
        style.font_weight = FontWeight::MEDIUM;
        let measure = |text: &str| {
            let width = line_width(text, TEXT_ACTION.size * scale, &style, window);
            (width / scale).ceil()
        };
        let tabs =
            touch_tabs_width(Self::scope_choices(updates, true).map(|(_, label)| measure(&label)));
        // Each labeled button has two paddings, an icon and a gap before its text.
        let labels = measure(tr!("导入")) + measure(tr!("新建实例"));
        let button = BUTTON_DESKTOP_PADDING * 2. + ICON_INLINE + SPACE_S2;
        let gaps = SPACE_S1 + SPACE_S2;
        let filter = SPACE_S2 + BUTTON_MEDIUM + SPACE_S1;
        let actions = labels + f32::from(button * 2. + gaps + filter);
        Library::new(
            width / scale,
            (height - bar.header) / scale,
            self.bar_names_page(),
            tabs,
            actions,
        )
    }

    fn library_scopes(&self, updates: usize, cx: &Context<Self>) -> impl IntoElement + use<> {
        crate::desktop::staging::touch_tabs(
            "instance-scopes",
            tr!("实例管理"),
            Self::scope_choices(updates, true),
            self.instance_list.scope,
            cx,
            |scope, button| {
                button.on_click(cx.listener(move |view, _, _, cx| {
                    view.select_scope(scope, cx);
                }))
            },
        )
        .min_w_0()
        .w_full()
    }

    #[allow(clippy::too_many_arguments)]
    pub(in crate::desktop::instances) fn mobile_library_header(
        &self,
        page: PageScaffold,
        metrics: Library,
        count: String,
        updates: usize,
        actions: Div,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PageScaffold {
        let scale = self.appearance.ui_scale();
        let body = metrics.side + metrics.content;
        let tabs = metrics.tabs.unwrap_or_default();
        let heading = if metrics.inline_heading {
            MEASURE_TOUCH_INLINE_HEADING
        } else {
            0.
        };
        let reserved = heading + tabs + metrics.actions;
        let search = self.instance_search(px(body - reserved) * scale, window, cx);
        let scopes = metrics.tabs.map(|width| {
            div()
                .flex_none()
                .w(ui_length(px(width)))
                .pr(ui_length(px(Library::GUTTER)))
                .child(self.library_scopes(updates, cx))
        });
        let primary = row()
            .w_full()
            .gap_0()
            .when(metrics.inline_heading, |bar| {
                bar.child(
                    TEXT_ACTION
                        .apply(div())
                        .id("instance-list-heading")
                        .role(Role::Heading)
                        .aria_level(1)
                        .w(ui_length(px(heading)))
                        .flex_none()
                        .truncate()
                        .child(format!("{} {count}", Route::Instances.title())),
                )
            })
            .children(scopes)
            .child(div().flex_1().min_w_0().child(search))
            .child(
                self.instance_filter_toggle(cx)
                    .flex_none()
                    .ml(ui_length(SPACE_S2))
                    .mr(ui_length(SPACE_S1)),
            )
            .child(actions.flex_none());

        let toolbar = div()
            .id("instance-actions-row")
            .w_full()
            .overflow_x_scroll()
            .child(primary.min_w(ui_length(px(reserved + Library::SEARCH))));
        let page = page.gutter(px(metrics.padding));
        if self.bar_names_page() || metrics.inline_heading {
            return page
                .headerless()
                .body_header(Some(div().pt(ui_length(SPACE_S1)).child(toolbar)));
        }

        page.large_title(metrics.side > 0.)
            .header_padding(SPACE_TIGHT, SPACE_S1)
            .title_companion(Some(
                muted(count, cx)
                    .id("instance-result-count")
                    .role(Role::Status)
                    .min_w_0()
                    .truncate()
                    .text_size(ui_length(TEXT_CAPTION.size)),
            ))
            .toolbar(toolbar)
    }

    fn instance_filter_toggle(&self, cx: &Context<Self>) -> Div {
        let open = self.instance_list.filters_open;
        let count = self.instance_list.filter_count(cx);
        let toggle = cx.listener(move |view, _: &gpui_kit::ClickEvent, _, cx| {
            view.instance_list.filters_open = !open;
            cx.notify();
        });

        filter_toggle("instance-filters", open, count, cx, toggle)
    }

    /// Four menus over the visible results. Every choice applies at once.
    fn instance_filter_sheet(&self, cx: &Context<Self>) -> Div {
        let count = self.instance_list.filter_count(cx);
        let reset = cx.listener(|view, _: &gpui_kit::ClickEvent, window, cx| {
            view.instance_list.clear_filters(window, cx);
            view.instance_filter_changed(cx);
        });
        let close = cx.listener(|view, _: &gpui_kit::ClickEvent, window, cx| {
            view.close_instance_filters(window, cx);
        });

        filter_sheet(self.instance_filter_fields(cx), count > 0, reset, close, cx)
    }

    pub(in crate::desktop::instances) fn mobile_library_body(
        &self,
        metrics: Library,
        updates: usize,
        body: impl IntoElement,
        cx: &Context<Self>,
    ) -> Div {
        let sheet = self
            .instance_list
            .filters_open
            .then(|| self.instance_filter_sheet(cx));

        self.mobile_library_content(metrics, updates, body, cx)
            .relative()
            .children(sheet)
    }

    fn mobile_library_content(
        &self,
        metrics: Library,
        updates: usize,
        body: impl IntoElement,
        cx: &Context<Self>,
    ) -> Div {
        let scopes = metrics
            .tabs
            .is_none()
            .then(|| self.library_scopes(updates, cx));
        let content = column().flex_1().min_w_0().min_h_0().gap_0().child(body);

        if metrics.side == 0. {
            return column()
                .min_h_0()
                .flex_1()
                .gap(SPACE_S1)
                .children(scopes)
                .child(content);
        }

        let preview = !self.appearance.staged;
        let side = column()
            .flex_shrink_0()
            .h_full()
            .w(ui_length(px(metrics.side)))
            .pr(SPACE_S2)
            .gap_0()
            .children(scopes)
            .when(preview, |side| {
                side.child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .relative()
                        .child(rows::grid_floor(night(cx)))
                        .child(Thumbnail {
                            id: "instance-library-landscape".into(),
                            world: self.home_world(),
                            night: night(cx),
                            card_shadow: true,
                            scale: 1.,
                            shift: 0.,
                        }),
                )
            });

        div()
            .flex()
            .flex_1()
            .min_h_0()
            .child(side)
            .child(content.pt(ui_length(SPACE_S2)))
    }
}
