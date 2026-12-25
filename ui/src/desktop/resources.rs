mod actions;
mod curseforge_browser;
mod install;
mod modrinth_browser;
mod stage;
pub(super) use bamboo_ui_resources::ResourceBrowser;
use bamboo_ui_resources::*;
mod worlds;

use std::time::Instant;

use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Div, Entity, FontWeight, InteractiveElement as _,
    IntoElement, ListAlignment, ListOffset, ListState, ParentElement as _, Pixels, Role,
    ScrollDelta, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, list, px,
};

use crate::design_system::{
    Button, ButtonState, ButtonVariant, Choice, ControlSize, Curve, IconName, InputEvent,
    InputState, SelectEvent, SelectFieldState, new_select, palette, search_field_on,
    select_field_on, state_feedback, tokens::*,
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
    offset: usize,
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
    selected: bool,
}

pub(super) fn new_browser(window: &mut Window, cx: &mut Context<AppShell>) -> ResourceBrowser {
    let query = cx.new(|cx| {
        let placeholder =
            crate::design_system::localized_placeholder("搜索名称或关键词", window, cx);
        InputState::new(window, cx).placeholder(placeholder)
    });
    cx.subscribe_in(&query, window, |view, field, event, window, cx| {
        if matches!(event, InputEvent::Change) && view.route == Route::Resources {
            let action = if field.read(cx).value().trim().is_empty() {
                SearchAction::Browse
            } else {
                SearchAction::Type
            };
            view.refresh_resource_results(action, window, cx);
        }
    })
    .detach();
    let target = new_select(Vec::new(), None, window, cx);
    cx.subscribe_in(&target, window, |view, _, event, window, cx| {
        if matches!(event, SelectEvent::Confirm(_)) {
            view.resources.refresh_options(&view.library, window, cx);
            view.resources
                .refresh_worlds(&view.library, None, window, cx);
            view.refresh_resource_results(SearchAction::Browse, window, cx);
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
        if matches!(event, SelectEvent::Confirm(_)) && view.resources.kind != ResourceKind::World {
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
        if matches!(event, SelectEvent::Confirm(_)) {
            view.resources.refresh_options(&view.library, window, cx);
            view.refresh_resource_results(SearchAction::Browse, window, cx);
        }
    })
    .detach();
    let category = resource_filter(None, window, cx);
    let sort = new_select(Sort::choices(&Sort::MODRINTH), Sort::Relevance, window, cx);
    watch_results(&sort, window, cx);
    let release = new_select(Vec::new(), None, window, cx);
    cx.subscribe(&release, |_, _, _: &SelectEvent<_>, cx| cx.notify())
        .detach();
    let world = new_select(Vec::new(), None, window, cx);
    cx.subscribe(&world, |_, _, _: &SelectEvent<_>, cx| cx.notify())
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
        release,
        world,
        remote: ModrinthBrowser::default(),
        curseforge: CurseForgeBrowser::new(category_field),
        wheel: Default::default(),
        results_scroll: ListState::new(0, ListAlignment::Top, SPACE_S12).measure_all(),
        results_shown: None,
        quick: false,
        picker: VersionPicker::default(),
    }
}

fn resource_filter<T: Clone + PartialEq + 'static>(
    initial: T,
    window: &mut Window,
    cx: &mut Context<AppShell>,
) -> Entity<SelectFieldState<T>> {
    let field = new_select(Vec::new(), initial, window, cx);
    watch_results(&field, window, cx);
    field
}

fn watch_results<T: Clone + PartialEq + 'static>(
    field: &Entity<SelectFieldState<T>>,
    window: &mut Window,
    cx: &mut Context<AppShell>,
) {
    cx.subscribe_in(field, window, |view, _, event, window, cx| {
        if matches!(event, SelectEvent::Confirm(_)) {
            view.refresh_resource_results(SearchAction::Browse, window, cx);
        }
    })
    .detach();
}

impl AppShell {
    pub(super) fn leave_resources_origin(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(origin) = self.resources.origin else {
            return false;
        };
        self.restore_detail(origin.instance, origin.return_route, origin.tab, window, cx);
        true
    }

    pub(super) fn open_resources(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.resources.filters_expanded = false;
        self.resources.origin = None;
        self.navigate(Route::Resources, window, cx);
        self.sync_resources(window, cx);
    }

    pub(super) fn browse_resources(
        &mut self,
        kind: ResourceKind,
        target: Option<ItemId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.resources.filters_expanded = false;
        self.resources.origin = match (self.route, target) {
            (Route::Detail(instance), Some(_)) => Some(ResourceOrigin {
                instance,
                return_route: self.detail.origin,
                tab: if kind == ResourceKind::Mod {
                    DetailTab::Mods
                } else {
                    DetailTab::Content
                },
            }),
            _ => None,
        };
        let world = if kind == ResourceKind::Data {
            self.selected_content_world(cx)
        } else {
            None
        };
        self.resources
            .refresh_targets(&self.library, target, window, cx);
        if self.resources.kind != kind {
            self.resources.clear_searches(cx);
        }
        self.resources.kind = kind;
        self.resources
            .refresh_worlds(&self.library, world, window, cx);
        self.resources.set_filters_default(window, cx);
        self.resources.refresh_options(&self.library, window, cx);
        self.navigate(Route::Resources, window, cx);
        self.refresh_resource_results(SearchAction::Browse, window, cx);
    }

    pub(super) fn sync_resources(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let world = self.resources.world_id(cx);
        self.resources
            .refresh_targets(&self.library, None, window, cx);
        self.resources.refresh_options(&self.library, window, cx);
        self.resources
            .refresh_worlds(&self.library, world, window, cx);
        self.refresh_resource_selection(SearchAction::Browse, window, cx);
    }

    fn refresh_resource_results(
        &mut self,
        action: SearchAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.resources.remote.offset = 0;
        self.resources.curseforge.offset = 0;
        self.resources
            .results_scroll
            .scroll_to(ListOffset::default());
        self.refresh_resource_selection(action, window, cx);
    }

    fn turn_resource_page(&mut self, offset: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.resources.source() == ResourceSource::CurseForge {
            self.resources.curseforge.offset = offset;
        } else {
            self.resources.remote.offset = offset;
        }

        self.resources
            .results_scroll
            .scroll_to(ListOffset::default());
        self.refresh_resource_selection(SearchAction::Browse, window, cx);
    }

    fn refresh_resource_selection(
        &mut self,
        action: SearchAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
        if self.route == Route::Resources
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
        self.resources.kind = kind;
        self.resources.set_filters_default(window, cx);
        self.resources.refresh_options(&self.library, window, cx);
        self.refresh_resource_results(SearchAction::Browse, window, cx);
    }

    pub(super) fn clear_resource_filters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
        let wheel = self.resources.wheel.clone();
        let list_state = scroll.clone();
        let gutter = px(stage::TRACK);
        let scrollbar = Scrollbar::vertical(scroll).id("resource-results-scrollbar");
        let scrollbar_wheel = wheel.clone();
        let scrollbar = super::staging::scrollbar_lane(scrollbar, self.appearance.ui_scale())
            .capture_any_mouse_down(move |event, _, _| {
                if event.button == gpui_kit::MouseButton::Left {
                    scrollbar_wheel.set(None);
                }
            });

        let render_row = move |index, window: &mut Window, cx: &mut App| {
            let wheel = wheel.clone();
            let list_state = list_state.clone();
            column()
                .w_full()
                .gap_0()
                .child(render_row(index, window, cx))
                .on_scroll(move |event, window, cx| {
                    // Touch and trackpad deltas already include platform momentum.
                    if !matches!(event.delta, ScrollDelta::Lines(_)) || cx.reduce_motion() {
                        wheel.set(None);
                        return;
                    }
                    let delta = -event.delta.pixel_delta(px(20.)).y;
                    if delta == px(0.) {
                        return;
                    }
                    let from = -list_state.scroll_px_offset_for_scrollbar().y;
                    let base = wheel
                        .get()
                        .filter(|slide| (slide.to > from) == (delta > px(0.)))
                        .map_or(from, |slide| slide.to);
                    let to = (base + delta)
                        .clamp(px(0.), list_state.max_offset_for_scrollbar().y.max(px(0.)));
                    wheel.set(Some(WheelSlide::new(wheel.get(), from, to, Instant::now())));
                    window.refresh();
                    cx.stop_propagation();
                })
                .into_any_element()
        };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .relative()
            // Leave the shared page gutter between the rows and the scrollbar.
            .mr(ui_length(-px(stage::LIST_PAD)))
            .child(
                div()
                    .id(id)
                    .role(Role::List)
                    .aria_label(label)
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .child(
                        list(scroll.clone(), render_row)
                            .flex_1()
                            .min_h_0()
                            .pr(ui_length(gutter)),
                    ),
            )
            .child(scrollbar)
    }
}
