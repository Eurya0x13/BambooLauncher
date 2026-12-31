mod actions;
mod curseforge_browser;
mod events;
mod install;
mod modrinth_browser;
mod stage;
mod view;
use bamboo_ui_resources::*;
use events::{Install, ResourcesEvent};
pub(super) use view::ResourcesView;
mod worlds;

use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Div, Entity, FontWeight, InteractiveElement as _,
    IntoElement, ListAlignment, ListOffset, ListState, ParentElement as _, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, list, px,
};

use crate::design_system::{
    Button, ButtonState, ButtonVariant, Choice, Curve, IconName, InputEvent, InputState,
    SelectEvent, SelectFieldState, elastic_list, new_select, palette, state_feedback, tokens::*,
};
use crate::minecraft::Loader;

use super::{
    app_shell::{AppShell, Route},
    assets::{project_icon, resource_mark},
    catalog::ResourceKind,
    instances::DetailTab,
    model::{Instance, ItemId, WorldSave},
    widgets::{column, kind_icon, muted, row},
};

struct ResourcePager {
    total: usize,
    page_size: usize,
    hint: Option<Div>,
}

struct ResourceRow<'a> {
    id: &'a str,
    title: &'a str,
    summary: &'a str,
    source: &'a str,
    icon: Option<&'static str>,
    remote_icon: Option<&'a str>,
}

// Providers trim the query. Editing only its outer whitespace must not reset
// the page, pending request or scroll position.
fn search_edit(previous: Option<&str>, input: &str) -> Option<SearchAction> {
    let query = input.trim();
    if previous == Some(query) {
        None
    } else if query.is_empty() {
        Some(SearchAction::Browse)
    } else {
        Some(SearchAction::Type)
    }
}

fn new_browser(window: &mut Window, cx: &mut Context<ResourcesView>) -> ResourceBrowser {
    let query = cx.new(|cx| {
        let placeholder =
            crate::design_system::localized_placeholder("搜索名称或关键词", window, cx);
        InputState::new(window, cx).placeholder(placeholder)
    });
    cx.subscribe_in(&query, window, |view, field, event, window, cx| {
        if matches!(event, InputEvent::Change) && view.active {
            let browser = &view.resources;
            let previous = match browser.source() {
                ResourceSource::Modrinth => {
                    browser.remote.key.as_ref().map(|key| key.query.as_str())
                }
                ResourceSource::CurseForge => browser
                    .curseforge
                    .key
                    .as_ref()
                    .map(|key| key.query.as_str()),
            };

            if let Some(action) = search_edit(previous, &field.read(cx).value()) {
                view.refresh_resource_results(action, window, cx);
            }
        }
    })
    .detach();
    let target = new_select(Vec::new(), None, window, cx);
    cx.subscribe(&target, |view, _, event: &SelectEvent<_>, cx| {
        if view.active && matches!(event, SelectEvent::Confirm(_)) {
            // Two targets can have the same search key. The pending install
            // still belongs to the previous one.
            view.dismiss_detail();
            cx.emit(ResourcesEvent::TargetChanged);
        }
    })
    .detach();
    let source = new_select(
        vec![Choice::new(ResourceSource::Modrinth, "Modrinth")],
        ResourceSource::Modrinth,
        window,
        cx,
    );
    cx.subscribe_in(&source, window, |view, source, event, window, cx| {
        if view.active
            && matches!(event, SelectEvent::Confirm(_))
            && view.resources.kind != ResourceKind::World
        {
            view.resources.preferred_source = source
                .read(cx)
                .selected_value()
                .copied()
                .unwrap_or_default();
            view.resources.clear_searches(cx);
            view.resources.refresh_options(&view.library, window, cx);
            view.refresh_resource_results(SearchAction::Browse, window, cx);
        }
    })
    .detach();
    let game = resource_filter(GameFilter::Follow, window, cx);
    let loader = new_select(Vec::new(), LoaderFilter::Follow, window, cx);
    cx.subscribe_in(&loader, window, |view, _, event, window, cx| {
        if view.active && matches!(event, SelectEvent::Confirm(_)) {
            view.resources.refresh_options(&view.library, window, cx);
            view.refresh_resource_results(SearchAction::Browse, window, cx);
        }
    })
    .detach();
    let category = resource_filter(None, window, cx);
    let sort = new_select(Sort::choices(), Sort::Relevance, window, cx);
    watch_results(&sort, window, cx);
    let world = new_select(Vec::new(), None, window, cx);
    cx.subscribe(&world, |view, _, event: &SelectEvent<_>, cx| {
        if view.active && matches!(event, SelectEvent::Confirm(_)) {
            cx.notify();
        }
    })
    .detach();
    let category_field = new_select(vec![Choice::localized(None, "全部分类")], None, window, cx);
    watch_results(&category_field, window, cx);

    ResourceBrowser {
        kind: ResourceKind::Pack,
        menu_items: ResourceMenuItems::default(),
        filters_expanded: false,
        origin: None,
        query,
        target,
        source,
        preferred_source: ResourceSource::Modrinth,
        game,
        loader,
        category,
        sort,
        world,
        remote: ModrinthBrowser::default(),
        curseforge: CurseForgeBrowser::new(category_field),
        wheel: Default::default(),
        offset: 0,
        pending_page: None,
        results_scroll: ListState::new(0, ListAlignment::Top, SPACE_S12).measure_all(),
        results_shown: None,
        release: None,
    }
}

fn resource_filter<T: Clone + PartialEq + 'static>(
    initial: T,
    window: &mut Window,
    cx: &mut Context<ResourcesView>,
) -> Entity<SelectFieldState<T>> {
    let field = new_select(Vec::new(), initial, window, cx);
    watch_results(&field, window, cx);
    field
}

fn watch_results<T: Clone + PartialEq + 'static>(
    field: &Entity<SelectFieldState<T>>,
    window: &mut Window,
    cx: &mut Context<ResourcesView>,
) {
    cx.subscribe_in(field, window, |view, _, event, window, cx| {
        if view.active && matches!(event, SelectEvent::Confirm(_)) {
            view.refresh_resource_results(SearchAction::Browse, window, cx);
        }
    })
    .detach();
}

impl ResourcesView {
    fn refresh_resource_results(
        &mut self,
        action: SearchAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.resources.offset = match action {
            SearchAction::Page { offset } => offset,
            _ => 0,
        };
        self.dismiss_detail();
        self.resources.wheel.reset();
        self.resources
            .results_scroll
            .scroll_to(ListOffset::default());
        self.refresh_resource_selection(action, window, cx);
    }

    fn refresh_resource_selection(
        &mut self,
        action: SearchAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !matches!(action, SearchAction::Page { .. }) {
            self.resources.pending_page = None;
        }
        if self.resources.source() == ResourceSource::CurseForge {
            self.refresh_curseforge_search(action, window, cx);
        } else {
            self.refresh_modrinth_search(action, window, cx);
        }
    }

    fn sync_pack_game_options(
        &mut self,
        source: ResourceSource,
        loader: Option<Loader>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active
            && self.resources.kind == ResourceKind::Pack
            && self.resources.source() == source
            && self.resources.search_loader(&self.library, cx) == loader
        {
            let previous = self.resources.game_filter(cx);
            self.resources.refresh_options(&self.library, window, cx);
            if self.resources.game_filter(cx) != previous {
                self.refresh_resource_results(SearchAction::Browse, window, cx);
            }
        }
        cx.notify();
    }

    fn change_resource_kind(
        &mut self,
        kind: ResourceKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.resources.kind == kind {
            return;
        }
        self.resources.filters_expanded = false;
        self.resources.clear_searches(cx);
        let market_changes =
            self.resources.kind == ResourceKind::Pack || kind == ResourceKind::Pack;
        self.resources.kind = kind;
        if market_changes {
            cx.emit(ResourcesEvent::LandscapeChanged);
        }
        self.resources.set_filters_default(window, cx);
        self.resources.refresh_options(&self.library, window, cx);
        self.refresh_resource_results(SearchAction::Browse, window, cx);
    }

    fn resource_results_list(
        &self,
        id: &'static str,
        label: impl Into<SharedString>,
        mut render_row: impl FnMut(usize, &mut Window, &mut App) -> AnyElement + 'static,
    ) -> Div {
        let scroll = &self.resources.results_scroll;
        let scrollbar = Scrollbar::vertical(scroll).id("resource-results-scrollbar");
        let scrollbar_wheel = self.resources.wheel.clone();
        let scrollbar = super::staging::scrollbar_lane(scrollbar, self.scale)
            .capture_any_mouse_down(move |event, _, _| {
                if event.button == gpui_kit::MouseButton::Left {
                    scrollbar_wheel.reset();
                }
            });

        let render_row = move |index, window: &mut Window, cx: &mut App| {
            column()
                .w_full()
                .gap_0()
                .child(render_row(index, window, cx))
                .into_any_element()
        };
        let rows = list(scroll.clone(), render_row).flex_1().min_h_0();

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .relative()
            .child(
                div()
                    .id(id)
                    .role(Role::List)
                    .aria_label(label)
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .child(elastic_list(scroll, rows, self.resources.wheel.clone())),
            )
            .child(scrollbar)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_effective_query_changes_restart_results() {
        assert!(search_edit(Some("fabric"), " fabric  ").is_none());
        assert!(search_edit(Some(""), "　").is_none());
        assert!(search_edit(Some("fabric"), "fab ric") == Some(SearchAction::Type));
        assert!(search_edit(Some("fabric"), " ") == Some(SearchAction::Browse));
        assert!(search_edit(None, "fabric") == Some(SearchAction::Type));
    }
}
