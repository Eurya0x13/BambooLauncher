use super::*;
use crate::desktop::staging::choice_chips;

/// Include the Modrinth mod categories plus "All". Larger catalogs stay in a picker.
const MAX_INLINE_CHOICES: usize = 20;

fn group(title: &'static str, field: Div, cx: &App) -> Div {
    column()
        .w_full()
        .flex_none()
        .gap(ui_length(SPACE_S1))
        .child(
            TEXT_LABEL
                .apply(div())
                .text_color(palette(cx).text_muted)
                .child(title),
        )
        .child(field.w_full())
}

impl ResourcesView {
    pub(super) fn resource_target_menu(
        &self,
        face: impl FnOnce(bool, usize) -> Button + 'static,
        cx: &Context<Self>,
    ) -> Div {
        let state = &self.resources;
        let current = state.target_id(cx);
        let options = state.menu_items.targets.borrow().clone();

        filter_menu_with(
            "resource-target",
            tr!("目标实例"),
            move |open, index| face(open, index).state(ButtonState::disabled_if(current.is_none())),
            options,
            current,
            &state.target,
            Presentation::FitLabels,
        )
    }

    fn version_menu(&self, place: FilterPlacement, cx: &Context<Self>) -> Div {
        let state = &self.resources;
        let version = state.game_filter(cx);
        let games = state.menu_items.games.borrow().clone();
        let (id, chip, label) = if matches!(place, FilterPlacement::Sheet) {
            let label = games
                .iter()
                .find(|item| item.value == version)
                .map(Choice::text)
                .unwrap_or_else(|| tr!("全部版本").into());
            ("sheet-game", "sheet-game-chip", label)
        } else {
            let label = state
                .search_game(&self.library, cx)
                .unwrap_or_else(|| tr!("全部版本").to_owned());
            ("resource-game", "resource-game-chip", label.into())
        };

        filter_menu_with(
            id,
            tr!("游戏版本"),
            place.face(chip, label, version != GameFilter::Follow, false, cx),
            games,
            version,
            &state.game,
            Presentation::Versions(|filter| match filter {
                GameFilter::Exact(version) => Some(version.as_str()),
                _ => None,
            }),
        )
    }

    pub(super) fn resource_source_label(&self) -> &'static str {
        if self.resources.source() == ResourceSource::CurseForge {
            self.resources.curseforge.label()
        } else {
            "Modrinth"
        }
    }

    pub(super) fn resource_filters(&self, place: FilterPlacement, cx: &Context<Self>) -> Filters {
        let state = &self.resources;
        let sort = state.sort.read(cx).selected_value().copied();
        let sort = sort.unwrap_or_default();
        let sources = state.menu_items.sources.borrow().clone();
        let source = (sources.len() > 1).then(|| {
            filter_menu(
                "resource-source",
                tr!("下载源"),
                place.face(
                    "resource-source-chip",
                    self.resource_source_label(),
                    false,
                    false,
                    cx,
                ),
                sources,
                state.source(),
                &state.source,
            )
        });
        let game = self.version_menu(place, cx);
        let loader = matches!(state.kind, ResourceKind::Pack | ResourceKind::Mod).then(|| {
            let label = state
                .search_loader(&self.library, cx)
                .map_or_else(|| tr!("加载器"), |loader| loader.label());
            let current = state.loader_filter(cx);
            let active = current != LoaderFilter::Follow;
            filter_menu(
                "resource-loader",
                tr!("加载器"),
                place.face("resource-loader-chip", label, active, false, cx),
                state.menu_items.loaders.borrow().clone(),
                current,
                &state.loader,
            )
        });
        let category = self.resource_category(place, cx).unwrap_or_else(div);
        let sorted = sort != Sort::Relevance;
        let order = filter_menu(
            "resource-sort",
            tr!("排序"),
            place.face("resource-sort-chip", tr!(sort.label()), sorted, sorted, cx),
            Sort::choices(),
            sort,
            &state.sort,
        );

        let order = clearable_filter(
            "clear-resource-sort",
            format!("{} · {}", tr!("清除筛选"), tr!("排序")),
            order,
            sorted,
            &state.sort,
            Sort::Relevance,
            &self.page_focus,
            cx,
        );

        Filters {
            source,
            game,
            loader,
            category,
            order,
        }
    }

    fn sheet_fields(&self, cx: &Context<Self>) -> Div {
        let state = &self.resources;
        let items = &state.menu_items;
        let compact = self.compact;
        let mut body = column()
            .w_full()
            .gap(ui_length(if compact { SPACE_S2 } else { SPACE_S4 }));
        if state.kind != ResourceKind::Pack && !self.staged {
            let face = sheet_face(
                "resource-target-chip",
                state.target_label(&self.library, cx),
                false,
                false,
                cx,
            );
            body = body.child(group(
                tr!("目标实例"),
                self.resource_target_menu(face, cx),
                cx,
            ));
        }
        if items.sources.borrow().len() > 1 {
            body = body.child(choice_chips(
                "resource-sources",
                tr!("下载源"),
                None,
                &items.sources.borrow(),
                &state.source,
                compact,
                cx,
            ));
        }
        let game = self.version_menu(FilterPlacement::Sheet, cx);
        body = body.child(group(tr!("游戏版本"), game, cx));
        if matches!(state.kind, ResourceKind::Pack | ResourceKind::Mod) {
            body = body.child(choice_chips(
                "resource-loaders",
                tr!("加载器"),
                None,
                &items.loaders.borrow(),
                &state.loader,
                compact,
                cx,
            ));
        }
        let category = self.resource_category(FilterPlacement::Sheet, cx);
        body = body
            .child(choice_chips(
                "resource-sorts",
                tr!("排序"),
                None,
                &Sort::choices(),
                &state.sort,
                compact,
                cx,
            ))
            .children(category);
        if state.kind == ResourceKind::World {
            body = body.child(self.world_import_menu(cx));
        }
        body
    }

    pub(super) fn resource_filter_sheet(
        &self,
        frame: FilterSheet,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        use crate::desktop::staging::{FilterText, filter_sheet};
        let state = &self.resources;
        let text = FilterText {
            title: tr!("筛选"),
            finish: tr!("完成").into(),
        };

        filter_sheet(
            frame,
            text,
            self.sheet_fields(cx),
            state.filter_count(cx) > 0,
            cx.listener(|view, _: &gpui_kit::ClickEvent, window, cx| {
                // Reset the choices counted by the badge. The search is outside this sheet.
                view.resources.set_filter_choices_default(window, cx);
                view.resources.refresh_options(&view.library, window, cx);
                view.refresh_resource_results(SearchAction::Browse, window, cx);
            }),
            cx.listener(|view, _: &gpui_kit::ClickEvent, window, cx| {
                view.resources.filters_expanded = false;
                view.page_focus.focus(window, cx);
                cx.notify();
            }),
            window,
            cx,
        )
    }

    fn resource_category(&self, place: FilterPlacement, cx: &Context<Self>) -> Option<Div> {
        let state = &self.resources;
        if state.source() == ResourceSource::CurseForge {
            let kind = bamboo_ui_resources::curseforge_browser::project_type(state.kind);
            let options = state.curseforge.choices(kind);
            self.category_menu(
                options,
                &state.curseforge.category,
                |choice| Some(categories::curseforge(choice)),
                place,
                cx,
            )
        } else {
            let options = state.menu_items.categories.borrow().clone();
            self.category_menu(
                options,
                &state.category,
                |choice| Some(categories::modrinth(choice)),
                place,
                cx,
            )
        }
    }

    fn category_menu<T: Clone + PartialEq + 'static>(
        &self,
        options: impl AsRef<[Choice<Option<T>>]> + 'static,
        field: &Entity<SelectFieldState<Option<T>>>,
        icon: fn(&Choice<Option<T>>) -> Option<Mark>,
        place: FilterPlacement,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let sheet = matches!(place, FilterPlacement::Sheet);
        if sheet && options.as_ref().len() <= MAX_INLINE_CHOICES {
            return (options.as_ref().len() > 1).then(|| {
                choice_chips(
                    "resource-categories",
                    tr!("分类"),
                    Some(tr!("全部")),
                    options.as_ref(),
                    field,
                    self.compact,
                    cx,
                )
            });
        }
        let current = field.read(cx).selected_value().cloned().flatten();
        let label = options
            .as_ref()
            .iter()
            .find(|item| item.value == current && current.is_some())
            .map_or_else(
                || {
                    if sheet {
                        tr!("全部分类")
                    } else {
                        tr!("分类")
                    }
                    .into()
                },
                Choice::text,
            );
        let active = current.is_some();

        let menu = filter_menu_with(
            "resource-category",
            tr!("分类"),
            place.face("resource-category-chip", label, active, active, cx),
            options,
            current,
            field,
            Presentation::Icons(icon),
        );
        let menu = clearable_filter(
            "clear-resource-category",
            format!("{} · {}", tr!("清除筛选"), tr!("分类")),
            menu,
            active,
            field,
            None,
            &self.page_focus,
            cx,
        );
        Some(if sheet {
            group(tr!("分类"), menu, cx)
        } else {
            menu.w_full()
        })
    }

    pub(super) fn resource_pages(
        &self,
        pager: &ResourcePager,
        short: bool,
        cx: &Context<Self>,
    ) -> Div {
        let size = pager.page_size;
        let last = pager.total.div_ceil(size).max(1);
        let page = Pagination::new(self.resources.offset / size, last);
        let controls = page.simple(
            "resource-page",
            false,
            cx,
            move |view, index, window, cx| {
                if !view.active || view.resources.searching() {
                    return;
                }
                let action = SearchAction::Page {
                    offset: index * size,
                };
                view.refresh_resource_results(action, window, cx);
                if view.resources.searching() {
                    view.resources.pending_page = Some(page);
                }
            },
        );

        page_slot(short, controls.gap(ui_length(SPACE_S3)))
    }
}

pub(super) fn page_slot(short: bool, controls: Div) -> Div {
    row()
        .flex_shrink_0()
        .justify_center()
        .h(ui_length(if short {
            BUTTON_MEDIUM
        } else {
            METRIC_RESOURCE_FOOTER
        }))
        .child(controls)
}
