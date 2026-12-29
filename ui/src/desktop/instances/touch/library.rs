use super::*;
use crate::desktop::staging::{
    FilterSheet, FilterText, TITLE_GAP, filter_sheet, filter_toggle, line_width,
    scrollable_tab_width,
};
use bamboo_ui_instances::library::TouchBar;
use bamboo_ui_widgets::action::primary::{ActionInk, LaunchSize, SplitButton};
use gpui_kit::ClickEvent;

impl AppShell {
    /// Measure the translated labels before choosing one or two toolbar rows.
    pub(in crate::desktop::instances) fn touch_bar(
        &self,
        width: f32,
        updates: usize,
        window: &Window,
    ) -> TouchBar {
        let create = self.create_size(window);
        let tabs = Self::scope_choices(updates)
            .iter()
            .map(|(_, label)| scrollable_tab_width(label, window))
            .sum();
        let icons = (BUTTON_MEDIUM + SPACE_S2) * 2.;
        let actions = (create.main + create.side) / create.scale + f32::from(icons);

        let title = self.stage_title.width(Route::Instances.title(), window);
        TouchBar::new(width, title + f32::from(TITLE_GAP), tabs, actions)
    }

    fn create_size(&self, window: &Window) -> LaunchSize {
        let scale = self.appearance.ui_scale();
        let mut style = window.text_style();
        style.font_weight = FontWeight::SEMIBOLD;
        let width = line_width(tr!("新建实例"), TEXT_ACTION.size * scale, &style, window);
        LaunchSize::toolbar((width / scale).ceil(), scale)
    }

    /// Create fills the button. The arrow holds the ways to import.
    fn new_instance_split(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let split = SplitButton {
            size: self.create_size(window),
            colors,
            ink: ActionInk::new(colors),
        };
        let focus = self.instance_list.create_focus.clone();
        let create = cx.listener(|view, _, window, cx| view.open_create(window, cx));
        let trigger = move |open| {
            split
                .button("new-instance", tr!("新建实例"), Some(IconName::Plus), open)
                .track_focus(&focus)
                .on_click(create)
        };
        row().flex_none().child(bamboo_ui_widgets::menu::dropdown(
            "instance-import-menu",
            trigger,
            tr!("导入").to_owned(),
            self.instance_import_entries(cx),
        ))
    }

    /// Scopes and actions share one row. The search takes the place of the scopes.
    pub(in crate::desktop::instances) fn compact_library_toolbar(
        &self,
        grid: Grid,
        updates: usize,
        actions: Option<Div>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        use bamboo_ui_instances::toolbar::CompactToolbar;
        let list = &self.instance_list;
        let metrics = self.touch_bar(grid.width, updates, window);
        let toolbar = if let Some(selection) = actions {
            CompactToolbar::Selection(selection)
        } else if list.search_open || !list.query.read(cx).value().is_empty() {
            // A query stays visible for as long as it hides instances.
            let (search_width, create) = metrics.search();
            let width = px(search_width) * self.appearance.ui_scale();
            CompactToolbar::Search {
                field: self.instance_search(width, window, cx),
                create: create.then(|| self.new_instance_split(window, cx)),
            }
        } else {
            CompactToolbar::Browse {
                filters: self.instance_filter_toggle(cx),
                create: self.new_instance_split(window, cx),
            }
        };

        let (title, _) = self.stage_title.slot(
            Route::Instances.title(),
            self.route == Route::Instances,
            window,
            cx,
        );
        toolbar.render(
            metrics.stacked,
            title.mr(ui_length(TITLE_GAP - SPACE_S2)),
            || {
                self.scope_strip(updates, metrics.scope_width, window, cx)
                    .flex_1()
            },
            bamboo_ui_widgets::Dispatch::new(cx, Self::toolbar_action),
        )
    }

    /// Hiding the field also clears it, so no query filters the cards out of sight.
    pub(in crate::desktop::instances) fn close_instance_search(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let list = &mut self.instance_list;
        let filled = !list.query.read(cx).value().is_empty();
        if !std::mem::take(&mut list.search_open) && !filled {
            return false;
        }

        if filled {
            list.query
                .update(cx, |query, cx| query.set_value("", window, cx));
            self.instance_filter_changed(cx);
        }
        self.page_focus.focus(window, cx);
        cx.notify();
        true
    }

    fn instance_filter_toggle(&self, cx: &Context<Self>) -> Div {
        let open = self.instance_list.filters_open;
        let count = self.instance_list.filter_count(cx);
        let toggle = cx.listener(move |view, _: &ClickEvent, window, cx| {
            // The panel covers the field, so the keyboard has nothing left to type into.
            view.page_focus.focus(window, cx);
            view.instance_list.filters_open = !open;
            cx.notify();
        });

        filter_toggle("instance-filters", open, count, cx, toggle).flex_none()
    }

    /// Group, version, loader and order. Every choice applies at once.
    pub(in crate::desktop::instances) fn instance_filter_sheet(
        &self,
        frame: FilterSheet,
        results: usize,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let count = self.instance_list.filter_count(cx);
        let reset = cx.listener(|view, _: &ClickEvent, window, cx| {
            view.instance_list.clear_filters(window, cx);
            view.instance_filter_changed(cx);
        });
        let close = cx.listener(|view, _: &ClickEvent, window, cx| {
            view.close_instance_filters(window, cx);
        });
        let text = FilterText {
            title: tr!("筛选与排序"),
            finish: if results == 1 {
                tr!("查看 1 个实例").into()
            } else {
                tr_format!("查看 {} 个实例", results).into()
            },
        };

        filter_sheet(
            frame,
            text,
            self.instance_filter_chips(true, cx),
            count > 0,
            reset,
            close,
            window,
            cx,
        )
    }
}
