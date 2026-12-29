//! Search, scopes and filters of the instance library on both platforms.
use super::*;
use crate::desktop::staging::choose;
use crate::desktop::staging::{TITLE_GAP, ToolbarSearch, choice_chips};
use crate::desktop::widgets::menu;
use gpui_kit::AnyElement;
use gpui_kit::{KeyDownEvent, Pixels, base::GlobalState};

impl AppShell {
    pub(in crate::desktop) fn open_instance_search(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.instance_list.filters_open = false;
        self.instance_list.search_open = true;
        self.instance_list.query.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    pub(in crate::desktop) fn instance_keys(
        &mut self,
        e: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mods = e.keystroke.modifiers;
        if self.route != Route::Instances
            || self.instance_list.multi_select
            || self.home.composer.is_some()
            || self.overlay.is_some()
            || GlobalState::is_in_deferred_context(cx)
            || mods.control
            || mods.alt
            || mods.platform
            || e.keystroke.key != "/"
            || self.library.instances.is_empty()
        {
            return;
        }

        let query = self.instance_list.query.focus_handle(cx);
        if !query.is_focused(window) {
            self.open_instance_search(window, cx);
            cx.stop_propagation();
        }
    }

    pub(super) fn instance_search(&self, width: Pixels, window: &mut Window, cx: &mut App) -> Div {
        let query = &self.instance_list.query;
        let compact = width < METRIC_TOOLBAR_FULL_HINT * self.appearance.ui_scale();
        let placeholder = if compact {
            tr!("搜索")
        } else {
            tr!("搜索实例")
        };
        ToolbarSearch::new("instance-query", tr!("搜索实例"), query)
            .placeholder(placeholder, window, cx)
            .render(false)
            .w_full()
    }

    pub(super) fn select_scope(&mut self, scope: Scope, cx: &mut Context<Self>) {
        if self.instance_list.scope == scope {
            return;
        }

        // Only the results turn. The title, selection and launch controls stay put.
        self.instance_list.scope = scope;
        self.instance_filter_changed(cx);
    }

    pub(super) fn scope_choices(updates: usize) -> [(Scope, String); 3] {
        let all = tr!("全部");
        let updates_label = tr!("可更新");
        let updates = if updates > 0 {
            format!("{updates_label} {updates}")
        } else {
            updates_label.to_owned()
        };

        [
            (Scope::All, all.to_owned()),
            (Scope::Favorites, tr!("已收藏").to_owned()),
            (Scope::Updates, updates),
        ]
    }

    pub(super) fn scope_strip(
        &self,
        updates: usize,
        width: f32,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let scopes = Self::scope_choices(updates).map(|(scope, label)| (scope, label.into()));
        let tabs = self.scope_tabs.render(
            "instance-scope",
            scopes,
            self.instance_list.scope,
            width,
            window,
            cx,
            cx.listener(|view, scope, _, cx| view.select_scope(*scope, cx)),
        );

        let scroll = div()
            .id("instance-scopes")
            .role(Role::TabList)
            .aria_label(tr!("实例管理"))
            .overflow_x_scroll()
            .track_scroll(self.scope_tabs.handle())
            .on_scroll(cx.listener(|view, _, _, _| view.scope_tabs.stop()))
            .child(tabs);
        div().min_w_0().child(scroll)
    }

    /// Only the narrow sheet includes sorting. All groups wrap to the panel width.
    pub(super) fn instance_filter_chips(&self, include_order: bool, cx: &App) -> Div {
        let list = &self.instance_list;
        let groups = &list.organizer;
        let compact = self.appearance.compact;
        let all = Some(tr!("全部"));

        column()
            .w_full()
            .gap(ui_length(if compact { SPACE_S2 } else { SPACE_S4 }))
            .child(choice_chips(
                "instance-group-filter",
                tr!("实例分组"),
                all,
                &groups.groups,
                &groups.filter,
                compact,
                cx,
            ))
            .child(choice_chips(
                "instance-version-filter",
                tr!("游戏版本"),
                all,
                &list.choices.versions,
                &list.version,
                compact,
                cx,
            ))
            .child(choice_chips(
                "instance-loader-filter",
                tr!("Mod 加载器"),
                all,
                &list.choices.loaders,
                &list.loader,
                compact,
                cx,
            ))
            .children(include_order.then(|| {
                choice_chips(
                    "instance-order",
                    tr!("排序"),
                    None,
                    &list.choices.orders,
                    &list.order,
                    compact,
                    cx,
                )
            }))
    }

    /// The page name and scopes on the left, search and actions on the right. A narrow page
    /// gives the search its own row.
    pub(super) fn library_toolbar(
        &self,
        grid: Grid,
        [results, updates]: [usize; 2],
        selection: Option<Div>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let scale = self.appearance.ui_scale();
        let unit = |value: Pixels| value * scale;
        let line = || {
            row()
                .w_full()
                .h(unit(TOOLBAR_FIELD_HEIGHT))
                .gap(unit(SPACE_S2))
        };
        let alpha = self.relay.exposure(Route::Instances).scene;
        let title = self
            .stage_title
            .slot(
                Route::Instances.title(),
                self.route == Route::Instances,
                window,
                cx,
            )
            .0
            .mr(unit(TITLE_GAP - SPACE_S2));
        let scopes = self.scope_strip(updates, grid.width, window, cx);
        let count = (self.instance_list.multi_select && grid.strip == 0.).then(|| {
            TEXT_BODY
                .apply(muted(self.instance_count_label(cx), cx))
                .flex_none()
                .id("instance-result-count")
                .role(Role::Status)
        });

        let selecting = selection.is_some();
        let square = || div().flex_none().size(unit(TOOLBAR_FIELD_HEIGHT));
        let tools = match selection {
            Some(actions) => row().flex_none().child(actions),
            None => {
                let import = menu::icon_dropdown(
                    "instance-import",
                    tr!("导入"),
                    IconName::Download,
                    self.instance_import_entries(cx),
                );
                let create = self
                    .new_instance_button("new-instance", ButtonVariant::Primary, cx)
                    .track_focus(&self.instance_list.create_focus);

                row()
                    .flex_none()
                    .gap(unit(SPACE_S2))
                    .child(square().child(self.filter_popover(results, cx)))
                    .child(square().child(self.order_menu(cx)))
                    .child(square().child(import))
                    .child(create)
            }
        };
        let tools = tools.opacity(alpha);
        let search = (!selecting).then(|| {
            div()
                .flex_1()
                .min_w_0()
                .opacity(alpha)
                .max_w(unit(METRIC_TOOLBAR_SEARCH))
                .ml_auto()
                .child(self.instance_search(unit(METRIC_TOOLBAR_SEARCH), window, cx))
        });
        let head = line()
            .h(unit(BUTTON_LARGE))
            .child(title)
            .child(scopes.opacity(alpha))
            .children(count.map(|count| count.opacity(alpha)));

        if grid.stacked_toolbar {
            return column()
                .w_full()
                .gap(unit(px(grid.gap)))
                .child(head)
                .child(line().children(search).child(tools.ml_auto()));
        }

        head.when(selecting, |line| line.child(div().flex_1()))
            .children(search)
            .child(tools)
    }

    fn order_menu(&self, cx: &App) -> AnyElement {
        let field = self.instance_list.order.clone();
        let orders = self.instance_list.choices.orders.clone();
        let current = field.read(cx).selected_value().copied().unwrap_or_default();
        menu::icon_choices(
            "instance-order",
            tr!("排序"),
            IconName::SlidersHorizontal,
            orders,
            current,
            move |order, window, cx| choose(&field, order, window, cx),
        )
    }

    /// Version and loader share one popover. Every choice applies at once.
    fn filter_popover(&self, results: usize, cx: &Context<Self>) -> AnyElement {
        let list = &self.instance_list;
        let count = list.facet_count(cx);
        let colors = palette(cx);
        let owner = cx.weak_entity();
        let reset = owner.clone();

        menu::icon_popover(
            "instance-filters",
            tr!("筛选"),
            IconName::Funnel,
            METRIC_FILTER_POPOVER,
            move |open| {
                crate::desktop::staging::filter_button(
                    "instance-filters",
                    open,
                    count,
                    colors,
                    |button| button,
                )
            },
            move |cx| {
                let c = palette(cx);
                let Some(shell) = owner.upgrade() else {
                    return column();
                };
                let view = shell.read(cx);
                let fields = view.instance_filter_chips(false, cx).p(ui_length(SPACE_S4));
                let clear = Button::new("reset-filters", tr!("清除筛选"))
                    .variant(ButtonVariant::AccentGhost)
                    .state(ButtonState::disabled_if(count == 0))
                    .on_click(move |_, window, cx| {
                        let _ = reset.update(cx, |view, cx| {
                            view.instance_list.clear_facets(window, cx);
                            view.instance_filter_changed(cx);
                        });
                    });

                let result_count = if results == 1 {
                    tr!("1 个实例").to_owned()
                } else {
                    tr_format!("{} 个实例", results)
                };
                let summary = muted(result_count, cx);
                let footer = row()
                    .flex_none()
                    .justify_between()
                    .px(ui_length(SPACE_S4))
                    .py(ui_length(SPACE_S2))
                    .border_t(STROKE_DIVIDER)
                    .border_color(c.divider())
                    .child(summary)
                    .child(clear);

                let scroll = div()
                    .id("instance-filter-fields")
                    .min_h_0()
                    .child(fields)
                    .map(crate::design_system::elastic_viewport);
                column().gap_0().child(scroll).child(footer)
            },
        )
    }
}
