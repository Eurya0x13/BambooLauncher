mod actions;
mod curseforge_browser;
mod install;
mod modrinth_browser;
mod skeleton;
mod worlds;

use std::{
    cell::{Cell, RefCell},
    cmp::Reverse,
    rc::Rc,
    time::{Duration, Instant},
};

use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Div, Entity, FontWeight, InteractiveElement as _,
    IntoElement, ListAlignment, ListOffset, ListState, ParentElement as _, Pixels, Role,
    ScrollDelta, ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    div, list, px,
};

use crate::design_system::{
    Button, ButtonState, ButtonVariant, Choice, ControlSize, IconName, InputEvent, InputState,
    SelectEvent, SelectFieldState, icon, motion_progress, new_select, palette, search_field_on,
    select_field_on, state_feedback, tokens::*,
};
use crate::minecraft::{
    Loader, curseforge,
    modrinth::{ContentKind, ProjectType},
};

use super::{
    app_shell::{AppShell, Route},
    assets::{project_icon, resource_mark},
    catalog::ResourceKind,
    instances::DetailTab,
    model::{Instance, ItemId, Library, WorldSave},
    page_scaffold::{PageMotion, PageScaffold},
    widgets::{column, labels, muted, row},
};

#[derive(Clone, Copy)]
struct WheelSlide {
    from: Pixels,
    to: Pixels,
    started: Instant,
}

impl ResourceBrowser {
    fn searching(&self) -> bool {
        match self.source() {
            ResourceSource::Modrinth => self.remote.results.pending(),
            ResourceSource::CurseForge => self.curseforge.results.pending(),
        }
    }

    fn animate_wheel(&self, window: &Window, cx: &App) {
        let Some(slide) = self.wheel.get() else {
            return;
        };
        let list = &self.results_scroll;
        if list.is_scrollbar_dragging() {
            self.wheel.set(None);
            return;
        }
        let t = if cx.reduce_motion() {
            1.
        } else {
            motion_progress(slide.started, Instant::now(), MOTION_NORMAL)
        };
        let offset = slide.from + (slide.to - slide.from) * t;
        list.set_offset_from_scrollbar(gpui_kit::point(px(0.), -offset));
        if t < 1. {
            window.request_animation_frame();
        } else {
            self.wheel.set(None);
        }
    }
}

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
                    if view.resources.source() == ResourceSource::CurseForge {
                        view.resources.curseforge.offset = target;
                    } else {
                        view.resources.remote.offset = target;
                    }
                    view.resources
                        .results_scroll
                        .scroll_to(ListOffset::default());
                    view.refresh_resource_selection(SearchAction::Browse, window, cx);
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
}

fn resource_source_details<'a>(
    source: &str,
    authors: impl IntoIterator<Item = &'a str>,
    downloads: Option<u64>,
    cx: &App,
) -> Div {
    let authors = authors
        .into_iter()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .collect::<Vec<_>>()
        .join(tr!("、"));
    column()
        .gap(SPACE_S1)
        .child(TEXT_CAPTION.apply(muted(source.to_owned(), cx)))
        .children((!authors.is_empty() || downloads.is_some()).then(|| {
            row()
                .items_baseline()
                .flex_wrap()
                .gap_x(SPACE_S3)
                .gap_y(SPACE_S1)
                .children((!authors.is_empty()).then(|| {
                    TEXT_CAPTION.apply(
                        muted(tr_format!("作者 {authors}", authors = authors), cx)
                            .min_w_0()
                            .max_w_full(),
                    )
                }))
                .children(downloads.map(|count| {
                    TEXT_CAPTION.apply(
                        muted(tr_format!("下载 {} 次", group_digits(count)), cx)
                            .whitespace_nowrap(),
                    )
                }))
        }))
}

fn group_digits(count: u64) -> String {
    let mut formatted = count.to_string();
    let mut position = formatted.len();
    while position > 3 {
        position -= 3;
        formatted.insert(position, ',');
    }
    formatted
}

impl ResourceKind {
    fn modrinth(self) -> Option<ProjectType> {
        match self {
            Self::Pack => Some(ProjectType::Pack),
            Self::Mod => Some(ProjectType::Mod),
            _ => self.downloadable_content().map(ProjectType::Content),
        }
    }

    fn curseforge(self) -> curseforge::ProjectType {
        use curseforge::ProjectType as Kind;
        match self {
            Self::Pack => Kind::Pack,
            Self::Mod => Kind::Mod,
            Self::Texture => Kind::Content(ContentKind::ResourcePack),
            Self::Shader => Kind::Content(ContentKind::Shader),
            Self::Data => Kind::Content(ContentKind::DataPack),
            Self::World => Kind::World,
        }
    }
}

#[derive(Clone, Default, PartialEq, Eq)]
enum GameFilter {
    #[default]
    Follow,
    All,
    Exact(String),
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum LoaderFilter {
    #[default]
    Follow,
    All,
    Exact(Loader),
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum ResourceSource {
    #[default]
    Modrinth,
    CurseForge,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Sort {
    #[default]
    Relevance,
    Downloads,
    Newest,
    Updated,
}

impl Sort {
    const MODRINTH: [(Self, &'static str); 4] = [
        (Self::Relevance, "相关度"),
        (Self::Downloads, "下载量"),
        (Self::Newest, "最新发布"),
        (Self::Updated, "最近更新"),
    ];

    fn choices(values: &[(Self, &'static str)]) -> Vec<Choice<Self>> {
        values
            .iter()
            .map(|&(value, label)| Choice::localized(value, label))
            .collect()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SearchAction {
    Browse,
    Type,
    Retry,
}

const SEARCH_DEBOUNCE: Duration = Duration::from_millis(250);

#[derive(Clone, Copy)]
struct ResourceOrigin {
    instance: ItemId,
    return_route: Route,
    tab: DetailTab,
}

#[derive(Default)]
struct ResourceMenuItems {
    targets: RefCell<Vec<Choice<Option<ItemId>>>>,
    sources: RefCell<Vec<Choice<ResourceSource>>>,
    games: RefCell<Vec<Choice<GameFilter>>>,
    loaders: RefCell<Vec<Choice<LoaderFilter>>>,
    categories: RefCell<Vec<Choice<Option<&'static str>>>>,
    worlds: RefCell<Vec<Choice<Option<ItemId>>>>,
}

fn sync_menu<T: Clone + PartialEq + 'static>(
    state: &Entity<SelectFieldState<T>>,
    cached: &RefCell<Vec<Choice<T>>>,
    items: Vec<Choice<T>>,
    selection: Option<&T>,
    window: &mut Window,
    cx: &mut App,
) {
    let mut cache = cached.borrow_mut();
    if *cache == items {
        if let Some(value) = selection
            && state.read(cx).selected_value() != Some(value)
        {
            state.update(cx, |field, cx| field.set_selected_value(value, window, cx));
        }
        return;
    }
    cache.clone_from(&items);
    state.update(cx, |field, cx| {
        field.set_items(items, window, cx);
        if let Some(value) = selection {
            field.set_selected_value(value, window, cx);
        }
    });
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
enum Pane {
    #[default]
    Split,
    Results,
    Detail,
}

impl Pane {
    fn resize(self, narrow: bool) -> Self {
        match (self, narrow) {
            (_, false) => Self::Split,
            (Self::Split, true) => Self::Results,
            _ => self,
        }
    }
}

pub(super) struct ResourceBrowser {
    pane: Pane,
    kind: ResourceKind,
    menu_items: ResourceMenuItems,
    pub(super) filters_expanded: bool,
    origin: Option<ResourceOrigin>,
    query: Entity<InputState>,
    target: Entity<SelectFieldState<Option<ItemId>>>,
    source: Entity<SelectFieldState<ResourceSource>>,
    preferred_source: ResourceSource,
    game: Entity<SelectFieldState<GameFilter>>,
    loader: Entity<SelectFieldState<LoaderFilter>>,
    category: Entity<SelectFieldState<Option<&'static str>>>,
    sort: Entity<SelectFieldState<Sort>>,
    release: Entity<SelectFieldState<Option<String>>>,
    world: Entity<SelectFieldState<Option<ItemId>>>,
    remote: modrinth_browser::ModrinthBrowser,
    curseforge: curseforge_browser::CurseForgeBrowser,
    results_scroll: ListState,
    wheel: Rc<Cell<Option<WheelSlide>>>,
    inspector_scroll: ScrollHandle,
    results_shown: Option<Instant>,
    detail_changed: Option<Instant>,
}

impl ResourceBrowser {
    pub(super) fn new(window: &mut Window, cx: &mut Context<AppShell>) -> Self {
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
            if matches!(event, SelectEvent::Confirm(_))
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
        Self {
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
            remote: modrinth_browser::ModrinthBrowser::default(),
            curseforge: curseforge_browser::CurseForgeBrowser::new(window, cx),
            wheel: Default::default(),
            results_scroll: ListState::new(0, ListAlignment::Top, SPACE_S12).measure_all(),
            inspector_scroll: ScrollHandle::new(),
            results_shown: None,
            detail_changed: None,
        }
    }

    fn target_id(&self, cx: &App) -> Option<ItemId> {
        self.target.read(cx).selected_value().copied().flatten()
    }

    fn target<'a>(&self, library: &'a Library, cx: &App) -> Option<&'a Instance> {
        library.instance(self.target_id(cx)?)
    }

    fn world_id(&self, cx: &App) -> Option<ItemId> {
        self.world.read(cx).selected_value().copied().flatten()
    }

    fn selected_world<'a>(&self, instance: &'a Instance, cx: &App) -> Option<&'a WorldSave> {
        let id = self.world_id(cx)?;
        instance.worlds.iter().find(|world| world.id == id)
    }

    fn game_filter(&self, cx: &App) -> GameFilter {
        self.game
            .read(cx)
            .selected_value()
            .cloned()
            .unwrap_or_default()
    }

    fn loader_filter(&self, cx: &App) -> LoaderFilter {
        self.loader
            .read(cx)
            .selected_value()
            .copied()
            .unwrap_or_default()
    }

    pub(super) fn has_detail_origin(&self) -> bool {
        self.origin.is_some()
    }

    fn source(&self) -> ResourceSource {
        if self.kind == ResourceKind::World {
            return ResourceSource::CurseForge;
        }
        self.preferred_source
    }

    pub(super) fn clear_searches(&mut self, cx: &mut App) {
        self.remote.clear(cx);
        self.curseforge.clear_search();
        self.reset_result_rows(0);
    }

    pub(super) fn adapt_panes(&mut self, narrow: bool) {
        self.pane = self.pane.resize(narrow);
    }

    pub(super) fn showing_detail(&self) -> bool {
        self.pane == Pane::Detail
    }

    fn reset_result_rows(&mut self, count: usize) {
        if self.showing_detail() {
            self.pane = Pane::Results;
        }
        self.wheel.set(None);
        self.results_scroll.reset(count);
    }

    fn search_loader(&self, library: &Library, cx: &App) -> Option<Loader> {
        match self.kind {
            ResourceKind::Pack | ResourceKind::Mod => match self.loader_filter(cx) {
                LoaderFilter::Follow => self
                    .target(library, cx)
                    .filter(|instance| {
                        self.kind == ResourceKind::Mod && instance.loader != Loader::Vanilla
                    })
                    .map(|instance| instance.loader),
                LoaderFilter::Exact(loader) => Some(loader),
                LoaderFilter::All => None,
            },
            _ => None,
        }
    }

    fn search_game(&self, library: &Library, cx: &App) -> Option<String> {
        match self.game_filter(cx) {
            GameFilter::Follow if self.kind != ResourceKind::Pack => self
                .target(library, cx)
                .map(|instance| instance.version.clone()),
            GameFilter::Exact(game) => Some(game),
            _ => None,
        }
    }

    fn set_filters_default(&self, window: &mut Window, cx: &mut App) {
        self.query
            .update(cx, |field, cx| field.set_value("", window, cx));
        self.game.update(cx, |field, cx| {
            field.set_selected_value(&GameFilter::Follow, window, cx)
        });
        self.loader.update(cx, |field, cx| {
            field.set_selected_value(&LoaderFilter::Follow, window, cx)
        });
        self.category
            .update(cx, |field, cx| field.set_selected_value(&None, window, cx));
        self.curseforge.reset_category(window, cx);
        self.sort.update(cx, |field, cx| {
            field.set_selected_value(&Sort::Relevance, window, cx)
        });
    }

    pub(super) fn filters_active(&self, cx: &App) -> bool {
        let category_active = match self.source() {
            ResourceSource::Modrinth => self
                .category
                .read(cx)
                .selected_value()
                .is_some_and(Option::is_some),
            ResourceSource::CurseForge => self.curseforge.category_id(cx).is_some(),
        };
        !self.query.read(cx).value().is_empty()
            || category_active
            || self.game_filter(cx) != GameFilter::Follow
            || self.loader_filter(cx) != LoaderFilter::Follow
            || self
                .sort
                .read(cx)
                .selected_value()
                .is_some_and(|sort| *sort != Sort::Relevance)
    }

    fn refresh_targets(
        &self,
        library: &Library,
        requested: Option<ItemId>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let target = requested
            .or_else(|| self.target_id(cx))
            .filter(|&id| library.instance(id).is_some())
            .or(library.home)
            .or_else(|| library.instances.first().map(|instance| instance.id));
        let items = library
            .instances
            .iter()
            .map(|instance| {
                Choice::new(
                    Some(instance.id),
                    format!(
                        "{} - {} - {}",
                        instance.name,
                        instance.version,
                        instance.loader.label()
                    ),
                )
            })
            .collect();
        sync_menu(
            &self.target,
            &self.menu_items.targets,
            items,
            Some(&target),
            window,
            cx,
        );
    }

    fn refresh_worlds(
        &self,
        library: &Library,
        preferred: Option<ItemId>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let worlds = self
            .target(library, cx)
            .map(|target| target.worlds.as_slice())
            .unwrap_or_default();
        let world = preferred.filter(|id| worlds.iter().any(|world| world.id == *id));
        let items = std::iter::once(Choice::localized(None, "无（保存到实例）"))
            .chain(
                worlds
                    .iter()
                    .map(|world| Choice::new(Some(world.id), world.record.name.clone())),
            )
            .collect();
        sync_menu(
            &self.world,
            &self.menu_items.worlds,
            items,
            Some(&world),
            window,
            cx,
        );
    }

    pub(super) fn refresh_options(&self, library: &Library, window: &mut Window, cx: &mut App) {
        let mut sources = Vec::new();
        if self.kind.modrinth().is_some() {
            sources.push(Choice::new(ResourceSource::Modrinth, "Modrinth"));
        }
        sources.push(Choice::new(
            ResourceSource::CurseForge,
            self.curseforge.label(),
        ));
        let source = self.source();
        sync_menu(
            &self.source,
            &self.menu_items.sources,
            sources,
            Some(&source),
            window,
            cx,
        );
        if let Some(kind) = self.kind.modrinth() {
            let items = std::iter::once(Choice::localized(None, "全部分类"))
                .chain(
                    modrinth_browser::categories(kind)
                        .iter()
                        .map(|&(code, label)| Choice::localized(Some(code), label)),
                )
                .collect();
            sync_menu(
                &self.category,
                &self.menu_items.categories,
                items,
                None,
                window,
                cx,
            );
            if self.category.read(cx).selected_value().is_none() {
                self.category
                    .update(cx, |field, cx| field.set_selected_value(&None, window, cx));
            }
        }
        if source == ResourceSource::CurseForge {
            self.curseforge
                .refresh_categories(self.kind.curseforge(), window, cx);
        }
        let target = self
            .target(library, cx)
            .filter(|_| self.kind != ResourceKind::Pack);
        let target_loader = target.filter(|instance| {
            self.kind == ResourceKind::Mod && instance.loader != Loader::Vanilla
        });
        if matches!(self.kind, ResourceKind::Pack | ResourceKind::Mod) {
            let mut loaders = vec![Choice::new(
                LoaderFilter::Follow,
                target_loader.map_or_else(
                    || tr!("全部加载器").to_owned(),
                    |instance| tr_format!("跟随实例（{}）", instance.loader.label()),
                ),
            )];
            if target_loader.is_some() {
                loaders.push(Choice::localized(LoaderFilter::All, "全部加载器"));
            }
            loaders.extend(
                Loader::installable()
                    .filter(|loader| match loader {
                        Loader::Vanilla | Loader::OptiFine => false,
                        Loader::LiteLoader => {
                            self.kind == ResourceKind::Mod && source == ResourceSource::Modrinth
                        }
                        _ => true,
                    })
                    .map(|loader| Choice::new(LoaderFilter::Exact(loader), loader.label())),
            );
            sync_menu(
                &self.loader,
                &self.menu_items.loaders,
                loaders,
                None,
                window,
                cx,
            );
            if self.loader.read(cx).selected_value().is_none() {
                self.loader.update(cx, |field, cx| {
                    field.set_selected_value(&LoaderFilter::Follow, window, cx)
                });
            }
        }
        let mut game_choices = vec![Choice::new(
            GameFilter::Follow,
            target.map_or_else(
                || tr!("全部版本").to_owned(),
                |target| tr_format!("跟随实例（{}）", target.version),
            ),
        )];
        if target.is_some() {
            game_choices.push(Choice::localized(GameFilter::All, "全部版本"));
        }
        let mut games: Vec<_> = if source == ResourceSource::CurseForge {
            self.curseforge
                .games(self.kind.curseforge(), self.search_loader(library, cx))
                .collect()
        } else if self.kind == ResourceKind::Pack {
            self.remote
                .pack_game_options(self.search_loader(library, cx))
                .to_vec()
        } else {
            library
                .instances
                .iter()
                .map(|instance| instance.version.clone())
                .chain(self.remote.game_versions.names.iter().cloned())
                .collect()
        };
        games.sort_unstable_by(|a, b| b.cmp(a));
        games.dedup();
        games.sort_by_cached_key(|game| Reverse(version_order(game)));
        game_choices.extend(
            games
                .into_iter()
                .map(|game| Choice::new(GameFilter::Exact(game.clone()), game)),
        );
        sync_menu(
            &self.game,
            &self.menu_items.games,
            game_choices,
            None,
            window,
            cx,
        );
        if self.game.read(cx).selected_value().is_none() {
            self.game.update(cx, |field, cx| {
                field.set_selected_value(&GameFilter::Follow, window, cx)
            });
        }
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

fn version_order(version: &str) -> [u32; 3] {
    let mut result = [0; 3];
    for (index, segment) in version.split('.').take(3).enumerate() {
        result[index] = segment.parse().unwrap_or_default();
    }
    result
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
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PageScaffold {
        let field_surface = self.appearance.workspace_surface(cx);
        let state = &self.resources;
        if state.showing_detail() {
            let mut page =
                PageScaffold::new("resources-page", tr!("资源详情"), DESKTOP_MAIN_PADDING);
            let back = Button::back("resource-results-back", tr!("返回列表")).on_click(
                cx.listener(|view, _, _, cx| {
                    view.return_to_results(cx);
                }),
            );
            let _ = page.place_back(back, true);
            return page
                .fixed_body()
                .body(self.resource_inspector(workspace_width, cx));
        }

        let curseforge = state.source() == ResourceSource::CurseForge;
        let filter_width = RESOURCE_FILTER_MIN_COLUMN_WIDTH * 4. + SPACE_S4 * 3.;
        let available_width = workspace_width - DESKTOP_MAIN_PADDING * 2.;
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
        let back = state.origin.map(|origin| {
            Button::labeled_icon(
                "resource-back",
                if origin.tab == DetailTab::Mods {
                    tr!("返回模组管理")
                } else {
                    tr!("返回内容管理")
                },
                IconName::ArrowLeft,
            )
            .tile()
            .size(ControlSize::Small)
            .variant(ButtonVariant::Outline)
            .on_click(cx.listener(move |view, _, window, cx| {
                view.restore_detail(origin.instance, origin.return_route, origin.tab, window, cx)
            }))
        });
        let mut page = PageScaffold::new("resources-page", tr!("资源"), DESKTOP_MAIN_PADDING);
        if let Some(back) = back.and_then(|back| page.place_back(back, compact_header)) {
            page = page.leading(row().child(back));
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
        let (pager, body) = if curseforge {
            self.curseforge_results(compact, cx)
        } else {
            self.modrinth_results(compact, cx)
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
                    .right(DESKTOP_MAIN_PADDING)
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
        let title_width = px(112.) * self.appearance.ui_scale();
        let category_width =
            (workspace_width - 2. * DESKTOP_MAIN_PADDING - title_width).max(px(48.));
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
                line.child(TEXT_H3.apply(div().text_color(palette(cx).accent).child("01")))
                    .child(
                        TEXT_H3.apply(div().child(tr_format!("{label}列表", label = kind.label()))),
                    )
            })
            .child(TEXT_CAPTION.apply(muted(tr_format!("共 {total} 项", total = total), cx)))
    }

    fn resource_results_list(
        &self,
        id: &'static str,
        label: impl Into<SharedString>,
        pager: &ResourcePager,
        mut render_row: impl FnMut(usize, &mut Window, &mut App) -> AnyElement + 'static,
    ) -> Div {
        let scroll = &self.resources.results_scroll;
        let wheel = self.resources.wheel.clone();
        let list_state = scroll.clone();
        let kind = self.resources.kind;
        let total = pager.total;
        let paged = total > pager.page_size;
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
                    wheel.set(Some(WheelSlide {
                        from,
                        to,
                        started: Instant::now(),
                    }));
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
            .mr(-DESKTOP_MAIN_PADDING)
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
                            .pr(DESKTOP_MAIN_PADDING)
                            .pb(DESKTOP_MAIN_PADDING),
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
            .child(project.wrap(owner, &item, content, surface_opacity))
    }

    fn resource_inspector(&self, width: Pixels, cx: &Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let inspector = div()
            .id("resource-inspector")
            .role(Role::Complementary)
            .aria_label(tr!("资源详情"))
            .flex()
            .flex_col()
            .h_full()
            .flex_shrink_0()
            .when_else(
                self.resources.showing_detail(),
                |detail| detail.w_full(),
                |panel| {
                    panel
                        .w(width)
                        .when(!self.appearance.has_backdrop(), |inspector| {
                            inspector.bg(colors.surface)
                        })
                        .border_l(STROKE_DIVIDER)
                        .border_color(self.appearance.workspace_divider(cx))
                },
            );
        if self.resources.searching() {
            return inspector.overflow_hidden().child(
                column()
                    .p(DESKTOP_INSPECTOR_PADDING)
                    .child(self.detail_section("02", tr!("资源详情"), cx))
                    .child(skeleton::detail(cx)),
            );
        }
        match self.resources.source() {
            ResourceSource::Modrinth => self.modrinth_inspector(inspector, cx),
            ResourceSource::CurseForge => self.curseforge_inspector(inspector, cx),
        }
    }
}
