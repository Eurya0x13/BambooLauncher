//! The search, resource kinds and filter controls stay put while results scroll.
use super::*;
use crate::desktop::widgets::menu;

const KINDS: [ResourceKind; 6] = [
    ResourceKind::Mod,
    ResourceKind::Pack,
    ResourceKind::Texture,
    ResourceKind::Shader,
    ResourceKind::Data,
    ResourceKind::World,
];

impl ResourcesView {
    pub(super) fn resource_categories(
        &self,
        width: f32,
        height: f32,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<gpui_kit::Stateful<Div>> {
        // Keep a row and its actions visible above the software keyboard.
        if height < BREAKPOINT_LANDSCAPE_HEIGHT {
            return None;
        }

        let items = KINDS.map(|kind| {
            let label = if kind == ResourceKind::World {
                tr!("世界")
            } else {
                kind.label()
            };
            (kind, label.into())
        });
        let tabs = segmented_tabs(
            "resource-kind",
            items,
            self.resources.kind,
            width,
            window,
            cx,
            cx.listener(|view, kind, window, cx| {
                view.change_resource_kind(*kind, window, cx);
            }),
        )?;

        Some(
            tabs.id("resource-category-strip")
                .role(Role::Group)
                .aria_label(tr!("资源类型")),
        )
    }

    pub(super) fn resource_search(
        &self,
        width: f32,
        menu_only: bool,
        docked: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let state = &self.resources;
        let kind = state.kind;
        let back = self.resource_back(cx);
        let categories = menu_only.then(|| {
            menu::icon_choices(
                "compact-resource-kind",
                tr!("资源类型"),
                kind_icon(kind),
                KINDS.map(|kind| Choice::new(kind, kind.label())),
                kind,
                cx.listener(|view, kind, window, cx| view.change_resource_kind(*kind, window, cx)),
            )
        });
        let show_filter = !docked;
        let filter = show_filter.then(|| {
            crate::desktop::staging::filter_toggle(
                "resource-filters",
                state.filters_expanded,
                state.filter_count(cx),
                cx,
                cx.listener(|view, _: &gpui_kit::ClickEvent, window, cx| {
                    view.resources.filters_expanded = !view.resources.filters_expanded;
                    // Escape belongs to the sheet, even after the query was focused.
                    view.page_focus.focus(window, cx);
                    cx.notify();
                }),
            )
        });
        let import = (docked && kind == ResourceKind::World).then(|| {
            div()
                .w(ui_length(METRIC_RESOURCE_TARGET))
                .child(self.world_import_menu(cx))
        });
        let slot = f32::from(BUTTON_MEDIUM + SPACE_S2);
        let buttons = [menu_only, show_filter, back.is_some()];
        let occupied = buttons.into_iter().filter(|shown| *shown).count() as f32 * slot;
        let query = width
            - occupied
            - if import.is_some() {
                logical::METRIC_RESOURCE_TARGET + logical::SPACE_S2
            } else {
                0.
            };
        let label = if query < BREAKPOINT_RESOURCE_SEARCH_FULL {
            tr!("搜索")
        } else {
            tr!("在集市里找找")
        };
        let search = ToolbarSearch::new("resource-query", tr!("搜索"), &state.query)
            .placeholder(label, window, cx)
            .render(docked)
            .min_w_0()
            .flex_1();

        row()
            .gap(ui_length(SPACE_S2))
            .children(back)
            .children(categories)
            .child(search)
            .children(import)
            .children(filter)
    }

    pub(super) fn resource_filter_bar(
        &self,
        width: f32,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let state = &self.resources;
        let place = FilterPlacement::ToolbarRow;
        let fields = self.resource_filters(place, cx);
        // Measure the default labels, not the selected category. Long selections
        // may elide, but changing a filter must not move the adjacent menus.
        let source = fields.source.map(|field| {
            let width = state
                .menu_items
                .sources
                .borrow()
                .iter()
                .map(|choice| place.width(&choice.text(), window))
                .fold(place.width(self.resource_source_label(), window), f32::max);
            (field, width)
        });
        let version = (fields.game, place.width(tr!("全部版本"), window));
        let category = (fields.category, place.width(tr!("分类"), window));
        let order = (
            fields.order,
            place.width(tr!(Sort::Relevance.label()), window),
        );

        let loader = fields.loader.map(|loader| {
            let preferred = state
                .menu_items
                .loaders
                .borrow()
                .iter()
                .filter_map(|choice| match choice.value {
                    LoaderFilter::Exact(value) => Some(place.width(value.label(), window)),
                    _ => None,
                })
                .fold(place.width(tr!("加载器"), window), f32::max);
            (loader, preferred)
        });

        match (source, loader) {
            (Some(source), Some(loader)) => {
                filter_row(width, [source, version, loader, category, order])
            }
            (Some(source), None) => filter_row(width, [source, version, category, order]),
            (None, Some(loader)) => filter_row(width, [version, loader, category, order]),
            (None, None) => filter_row(width, [version, category, order]),
        }
    }
}

fn filter_row<const N: usize>(width: f32, fields: [(Div, f32); N]) -> Div {
    let usable = width - logical::SPACE_S2 * (N - 1) as f32;
    let widths = FilterPlacement::slots(fields.each_ref().map(|field| field.1), usable);
    let slots = fields
        .into_iter()
        .zip(widths)
        .map(|((field, _), width)| div().min_w_0().w(units(width)).child(field));

    row().w_full().gap(ui_length(SPACE_S2)).children(slots)
}
