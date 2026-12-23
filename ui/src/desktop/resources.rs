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
    ScrollDelta, ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    div, list, px,
};

use crate::design_system::{
    Button, ButtonState, ButtonVariant, Choice, Continuous as _, ControlSize, Curve, IconName,
    InputEvent, InputState, SelectEvent, SelectFieldState, icon, new_select, palette,
    search_field_on, select_field_on, state_feedback, tokens::*,
};
use crate::minecraft::Loader;

use super::{
    app_shell::{AppShell, Route},
    assets::{project_icon, resource_mark},
    catalog::ResourceKind,
    instances::DetailTab,
    model::{Instance, ItemId, WorldSave},
    page_scaffold::{PANE_GAP, PageMotion, PageScaffold},
    widgets::{column, group_label, kind_icon, labels, muted, row},
};

struct ResourcePager {
    total: usize,
    offset: usize,
    page_size: usize,
    hint: Option<Div>,
}

impl ResourcePager {
    fn controls(&self, amount: f32, cx: &Context<AppShell>) -> Div {
        let offset = self.offset;
        let size = self.page_size;
        let button = |next: bool| {
            let (id, label) = if next {
                ("resource-next", tr!("下一页"))
            } else {
                ("resource-prev", tr!("上一页"))
            };
            let disabled = if next {
                offset + size >= self.total
            } else {
                offset == 0
            };
            let target = if next {
                offset + size
            } else {
                offset.saturating_sub(size)
            };
            Button::new(id, label)
                .variant(if next {
                    ButtonVariant::Primary
                } else {
                    ButtonVariant::Outline
                })
                .tile()
                .size(ControlSize::Small)
                .surface_opacity(1. - 0.16 * amount)
                .state(ButtonState::disabled_if(disabled))
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.turn_resource_page(target, window, cx);
                }))
        };
        row()
            .flex_shrink_0()
            .gap(SPACE_S2)
            .child(button(false))
            .child(
                TEXT_CAPTION.apply(
                    muted(
                        format!("{}/{}", offset / size + 1, self.total.div_ceil(size).max(1)),
                        cx,
                    )
                    .bg(palette(cx).surface_raised.opacity(0.56 * amount))
                    .whitespace_nowrap(),
                ),
            )
            .child(button(true))
    }
}

struct ResourceRow<'a> {
    id: &'a str,
    title: &'a str,
    summary: &'a str,
    source: &'a str,
    icon: Option<&'static str>,
    remote_icon: Option<&'a str>,
    labels: Vec<&'a str>,
    selected: bool,
    /// Present when the row stands in a scene panel.
    stage: Option<stage::RowState>,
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
        pane: Pane::Split,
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
        inspector_scroll: ScrollHandle::new(),
        results_shown: None,
        detail_changed: None,
        quick: false,
        shown_versions: VERSION_STEP,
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
    pub(super) fn return_to_results(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.resources.showing_detail() {
            return false;
        }

        self.resources.pane = Pane::Results;
        self.page_motion = Some(PageMotion::slide_from(-SPACE_S3));
        cx.notify();
        true
    }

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
        self.return_to_results(cx);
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
        self.return_to_results(cx);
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

    pub(super) fn resources_page(
        &self,
        workspace_width: Pixels,
        compact: bool,
        compact_header: bool,
        gutter: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PageScaffold {
        let field_surface = self.appearance.workspace_surface(cx);
        let state = &self.resources;
        if state.showing_detail() {
            let mut page = PageScaffold::new("resources-page", tr!("资源详情"), gutter);
            let back = Button::back("resource-results-back", tr!("列表")).on_click(cx.listener(
                |view, _, _, cx| {
                    view.return_to_results(cx);
                },
            ));
            page.place_back(back);
            return page
                .fixed_body()
                .body(self.resource_inspector(workspace_width, cx));
        }

        let curseforge = state.source() == ResourceSource::CurseForge;
        let filter_width = RESOURCE_FILTER_MIN_COLUMN_WIDTH * 4. + SPACE_S4 * 3.;
        let available_width = workspace_width - gutter * 2.;
        let columns = if available_width >= filter_width {
            4
        } else if available_width >= RESOURCE_FILTER_MIN_COLUMN_WIDTH * 2. + SPACE_S4 {
            2
        } else {
            1
        };
        let grid = || {
            div()
                .grid()
                .grid_cols(columns)
                .w_full()
                .gap(SPACE_S4)
                .items_end()
        };
        let show_filters = !compact || state.filters_expanded;
        let filters = show_filters.then(|| {
            grid()
                .child(div().min_w_0().child(select_field_on(
                    "resource-source",
                    tr!("下载源"),
                    tr!("全部来源"),
                    &state.source,
                    field_surface,
                    cx,
                )))
                .child(div().min_w_0().child(select_field_on(
                    "resource-game",
                    tr!("游戏版本"),
                    tr!("全部版本"),
                    &state.game,
                    field_surface,
                    cx,
                )))
                .child(div().min_w_0().child(if curseforge {
                    state
                        .curseforge
                        .category_field(field_surface, cx)
                        .into_any_element()
                } else {
                    select_field_on(
                        "resource-category",
                        tr!("分类"),
                        tr!("全部分类"),
                        &state.category,
                        field_surface,
                        cx,
                    )
                    .into_any_element()
                }))
                .child(div().min_w_0().child(select_field_on(
                    "resource-sort",
                    tr!("排序"),
                    tr!("相关度"),
                    &state.sort,
                    field_surface,
                    cx,
                )))
        });
        let labels = ResourceKind::ALL.map(ResourceKind::label);
        let active = ResourceKind::ALL
            .iter()
            .position(|kind| *kind == state.kind)
            .unwrap_or_default();
        let categories = crate::design_system::tabs(
            "resource-categories",
            &labels,
            active,
            self.appearance.workspace_surface_opacity(),
            cx.listener(|view, index: &usize, window, cx| {
                view.change_resource_kind(ResourceKind::ALL[*index], window, cx)
            }),
            cx,
        );
        let mut page = PageScaffold::new("resources-page", tr!("资源"), gutter);
        if let Some(origin) = state.origin {
            let parent = if origin.tab == DetailTab::Mods {
                tr!("模组管理")
            } else {
                tr!("内容管理")
            };
            page.place_back(Button::back("resource-back", parent).on_click(cx.listener(
                |view, _, window, cx| {
                    view.leave_resources_origin(window, cx);
                },
            )));
        }
        let half_span = columns.div_ceil(2);
        let mod_search = state.kind == ResourceKind::Mod;
        let search_span = if mod_search && columns == 2 {
            columns
        } else {
            half_span
        };
        let target_span = if mod_search { 1 } else { half_span };
        let toolbar = column()
            .gap(SPACE_S2)
            .pb(SPACE_S4)
            .child(
                grid()
                    .child(div().min_w_0().col_span(search_span).child(search_field_on(
                        "resource-query",
                        tr!("搜索"),
                        true,
                        &state.query,
                        field_surface,
                        cx,
                    )))
                    .children(
                        matches!(state.kind, ResourceKind::Pack | ResourceKind::Mod).then(|| {
                            div().min_w_0().col_span(target_span).child(select_field_on(
                                "resource-loader",
                                tr!("目标模组加载器"),
                                tr!("全部加载器"),
                                &state.loader,
                                field_surface,
                                cx,
                            ))
                        }),
                    )
                    .children((state.kind != ResourceKind::Pack).then(|| {
                        div().min_w_0().col_span(target_span).child(select_field_on(
                            "resource-target",
                            tr!("目标实例"),
                            tr!("无可选实例"),
                            &state.target,
                            field_surface,
                            cx,
                        ))
                    })),
            )
            .children((state.kind == ResourceKind::World).then(|| self.world_import_actions(cx)))
            .children(filters)
            .children(if curseforge || !show_filters {
                None
            } else {
                self.pack_game_feedback(&mut page, cx)
            });
        state.animate_wheel(window, cx);
        // Rows and their scrollbar end at this edge of the results pane.
        let edge = if state.pane == Pane::Split {
            PANE_GAP
        } else {
            gutter
        };
        let (pager, body) = if curseforge {
            self.curseforge_results(compact, edge, cx)
        } else {
            self.modrinth_results(compact, edge, cx)
        };
        let (header, body) = if let Some(pager) = pager {
            let total = pager.total;
            let count = Self::results_heading(state.kind, total, cx);
            if total > pager.page_size {
                // The count scrolls with the first result. The viewport never resizes.
                let distance = -state.results_scroll.scroll_px_offset_for_scrollbar().y;
                let amount = (distance / (BUTTON_SMALL + SPACE_S2)).clamp(0., 1.);
                let colors = palette(cx);
                let panel = div()
                    .absolute()
                    .top_0()
                    .right(ui_length(edge))
                    .p(SPACE_S1 * amount)
                    .border(STROKE_DIVIDER * amount)
                    .border_color(colors.border.opacity(0.7 * amount))
                    .bg(colors.surface_raised.opacity(0.50 * amount))
                    .child(pager.controls(amount, cx));
                let content = body.child(panel);
                (pager.hint, content)
            } else {
                (
                    Some(column().gap(SPACE_S1).child(count).children(pager.hint)),
                    body,
                )
            }
        } else {
            (None, body)
        };
        let title_width = if state.origin.is_some() {
            px(240.)
        } else {
            px(112.)
        } * self.appearance.ui_scale();
        let category_width = (workspace_width - 2. * gutter - title_width).max(px(48.));
        let category_strip = div()
            .id("resource-category-strip")
            .flex_shrink_0()
            .role(Role::Group)
            .aria_label(tr!("资源类型"))
            .when(compact_header || compact, |strip| {
                strip
                    .max_w(category_width)
                    .when(!cfg!(target_os = "android"), |strip| {
                        strip.overflow_x_scroll()
                    })
            })
            .child(categories);
        let page = page.actions(category_strip);
        let inspector_width = if compact {
            DESKTOP_INSPECTOR_WIDTH.min(workspace_width * COMPACT_RESOURCES_INSPECTOR_FRACTION)
        } else {
            DESKTOP_INSPECTOR_WIDTH
        };
        page.toolbar(toolbar)
            .separated()
            .body_header(header)
            .when(
                state.searching() || state.results_scroll.item_count() > 0,
                |page| page.fixed_body(),
            )
            .body(state_feedback(state.results_shown, body))
            .when(state.pane == Pane::Split, |page| {
                page.inspector(self.resource_inspector(inspector_width, cx))
            })
    }

    fn results_heading(kind: ResourceKind, total: usize, cx: &App) -> Div {
        row()
            .gap(SPACE_S2)
            .h(ui_length(BUTTON_SMALL))
            .when(!cfg!(target_os = "android"), |line| {
                line.child(group_label(
                    kind_icon(kind),
                    tr_format!("{label}列表", label = kind.label()),
                    cx,
                ))
            })
            .child(TEXT_CAPTION.apply(muted(tr_format!("共 {total} 项", total = total), cx)))
    }

    fn resource_results_list(
        &self,
        id: &'static str,
        label: impl Into<SharedString>,
        pager: &ResourcePager,
        edge: Pixels,
        mut render_row: impl FnMut(usize, &mut Window, &mut App) -> AnyElement + 'static,
    ) -> Div {
        let scroll = &self.resources.results_scroll;
        let wheel = self.resources.wheel.clone();
        let list_state = scroll.clone();
        let kind = self.resources.kind;
        let total = pager.total;
        // The scene panel counts its results in the footer.
        let paged = total > pager.page_size && !self.appearance.staged;
        let render_row = move |index, window: &mut Window, cx: &mut App| {
            let wheel = wheel.clone();
            let list_state = list_state.clone();
            column()
                .w_full()
                .gap_0()
                .children(
                    (paged && index == 0)
                        .then(|| Self::results_heading(kind, total, cx).mb(SPACE_S2)),
                )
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
            .mr(ui_length(-edge))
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
                            .pr(ui_length(edge))
                            .pb(SPACE_S6),
                    ),
            )
            .child(Scrollbar::vertical(scroll).id("resource-results-scrollbar"))
    }

    fn resource_row(
        mut item: ResourceRow<'_>,
        compact: bool,
        surface_opacity: f32,
        cx: &App,
        owner: gpui_kit::WeakEntity<AppShell>,
        project: actions::Project,
    ) -> gpui_kit::Stateful<Div> {
        if let Some(state) = item.stage.take() {
            return stage::result_row(item, state, cx, owner, project);
        }

        let colors = palette(cx);
        let content = row()
            .w_full()
            .child(resource_mark(
                item.remote_icon,
                item.icon,
                RESOURCE_RESULT_THUMBNAIL_SIZE,
                cx,
            ))
            .child(
                column()
                    .flex_1()
                    .gap(SPACE_S1)
                    .child(
                        row()
                            .flex_wrap()
                            .gap(SPACE_S2)
                            .child(
                                TEXT_BODY
                                    .apply(div().child(item.title.to_owned()))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .when(compact, |title| {
                                        title
                                            .max_w_full()
                                            .line_clamp(COMPACT_RESOURCES_LINES)
                                            .text_ellipsis()
                                    }),
                            )
                            .child(labels(std::mem::take(&mut item.labels), item.selected, cx)),
                    )
                    .child(
                        TEXT_CAPTION
                            .apply(muted(item.summary.to_owned(), cx))
                            .when(compact, |summary| {
                                summary.line_clamp(COMPACT_RESOURCES_LINES).text_ellipsis()
                            }),
                    ),
            )
            .child(TEXT_CAPTION.apply(muted(item.source.to_owned(), cx).flex_shrink_0()))
            .child(
                div()
                    .flex_shrink_0()
                    .text_color(colors.text_muted)
                    .child(icon(IconName::ChevronRight)),
            );
        div()
            .id(item.id.to_owned())
            .w_full()
            .role(Role::ListItem)
            .border_b(STROKE_DIVIDER)
            .border_color(colors.border)
            .child(project.wrap(owner, &item, content, surface_opacity, None))
    }

    fn resource_inspector(&self, width: Pixels, cx: &Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let inspector = div()
            .id("resource-inspector")
            .role(Role::Complementary)
            .aria_label(tr!("资源详情"))
            .flex()
            .flex_col()
            .when_else(
                self.resources.showing_detail(),
                |detail| detail.w_full().h_full().flex_shrink_0(),
                |panel| {
                    panel
                        .w(width)
                        .flex_1()
                        .min_h_0()
                        .bg(self.appearance.workspace_surface(cx))
                        .border(STROKE_DIVIDER)
                        .border_color(colors.border)
                        .g2(Curve::Panel)
                },
            );
        if self.resources.searching() {
            return inspector.overflow_hidden().child(
                column()
                    .p(DESKTOP_INSPECTOR_PADDING)
                    .child(self.detail_section(IconName::Info, tr!("资源详情"), cx))
                    .child(skeleton::detail(cx)),
            );
        }
        match self.resources.source() {
            ResourceSource::Modrinth => self.modrinth_inspector(inspector, cx),
            ResourceSource::CurseForge => self.curseforge_inspector(inspector, cx),
        }
    }
}
