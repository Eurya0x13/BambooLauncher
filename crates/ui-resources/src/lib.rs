#[macro_use]
extern crate bamboo_i18n;

pub mod curseforge_browser;
pub mod modrinth_browser;
pub mod skeleton;

pub use curseforge_browser::CurseForgeBrowser;
pub use modrinth_browser::ModrinthBrowser;

use bamboo_design::design_system;
use bamboo_design::design_system::{
    Choice, InputState, SelectFieldState, Spring, palette, tokens::*,
};
use bamboo_instance::Loader;
use bamboo_ui_model::{
    DetailTab, Route,
    catalog::ResourceKind,
    model::{Instance, ItemId, Library, WorldSave},
};
use bamboo_ui_widgets::{column, row};
use gpui_kit::{App, Entity, ListState, Pixels, Window, px};
use std::{
    cell::{Cell, RefCell},
    cmp::Reverse,
    rc::Rc,
    time::{Duration, Instant},
};

#[derive(Clone, Copy)]
pub struct WheelSlide {
    position: Spring,
    pub to: Pixels,
}

impl WheelSlide {
    pub fn new(previous: Option<Self>, from: Pixels, to: Pixels, now: Instant) -> Self {
        let position =
            previous.map_or_else(|| Spring::rest(from.into(), now), |slide| slide.position);

        Self {
            position: position.aim(to.into(), now, MOTION_NORMAL),
            to,
        }
    }
}

impl ResourceBrowser {
    pub fn searching(&self) -> bool {
        match self.source() {
            ResourceSource::Modrinth => self.remote.results.pending(),
            ResourceSource::CurseForge => self.curseforge.results.pending(),
        }
    }

    pub fn animate_wheel(&self, window: &Window, cx: &App) {
        let Some(slide) = self.wheel.get() else {
            return;
        };
        let list = &self.results_scroll;
        if list.is_scrollbar_dragging() {
            self.wheel.set(None);
            return;
        }
        let now = Instant::now();
        let moving = !cx.reduce_motion() && slide.position.moving(now);
        let offset = if moving {
            px(slide.position.position(now))
        } else {
            slide.to
        };

        list.set_offset_from_scrollbar(gpui_kit::point(px(0.), -offset));
        if moving {
            window.request_animation_frame();
        } else {
            self.wheel.set(None);
        }
    }
}

pub fn group_digits(count: u64) -> String {
    let mut formatted = count.to_string();
    let mut position = formatted.len();
    while position > 3 {
        position -= 3;
        formatted.insert(position, ',');
    }
    formatted
}

#[derive(Clone, Default, PartialEq, Eq)]
pub enum GameFilter {
    #[default]
    Follow,
    All,
    Exact(String),
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum LoaderFilter {
    #[default]
    Follow,
    All,
    Exact(Loader),
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum ResourceSource {
    #[default]
    Modrinth,
    CurseForge,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Sort {
    #[default]
    Relevance,
    Downloads,
    Newest,
    Updated,
}

impl Sort {
    pub const MODRINTH: [(Self, &'static str); 4] = [
        (Self::Relevance, "相关度"),
        (Self::Downloads, "下载量"),
        (Self::Newest, "最新发布"),
        (Self::Updated, "最近更新"),
    ];

    pub fn label(self) -> &'static str {
        Self::MODRINTH
            .iter()
            .find(|(sort, _)| *sort == self)
            .map_or("相关度", |(_, label)| label)
    }

    pub fn choices(values: &[(Self, &'static str)]) -> Vec<Choice<Self>> {
        values
            .iter()
            .map(|&(value, label)| Choice::localized(value, label))
            .collect()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SearchAction {
    Browse,
    Type,
    Retry,
}

pub const SEARCH_DEBOUNCE: Duration = Duration::from_millis(250);

/// Browsing game groups leaves the selected release unchanged.
pub struct VersionPicker {
    pub expanded: bool,
    pub release: Option<String>,
    pub game: Option<String>,
    pub games_scroll: gpui_kit::UniformListScrollHandle,
    pub files_scroll: gpui_kit::UniformListScrollHandle,
}

impl Default for VersionPicker {
    fn default() -> Self {
        Self {
            expanded: false,
            release: None,
            game: None,
            games_scroll: gpui_kit::UniformListScrollHandle::new(),
            files_scroll: gpui_kit::UniformListScrollHandle::new(),
        }
    }
}

#[derive(Clone, Copy)]
pub struct ResourceOrigin {
    pub instance: ItemId,
    pub return_route: Route,
    pub tab: DetailTab,
}

#[derive(Default)]
pub struct ResourceMenuItems {
    pub targets: RefCell<Rc<[Choice<Option<ItemId>>]>>,
    pub sources: RefCell<Rc<[Choice<ResourceSource>]>>,
    pub games: RefCell<Rc<[Choice<GameFilter>]>>,
    pub loaders: RefCell<Rc<[Choice<LoaderFilter>]>>,
    pub categories: RefCell<Rc<[Choice<Option<&'static str>>]>>,
    pub worlds: RefCell<Rc<[Choice<Option<ItemId>>]>>,
}

pub fn sync_menu<T: Clone + PartialEq + 'static>(
    state: &Entity<SelectFieldState<T>>,
    cached: &RefCell<Rc<[Choice<T>]>>,
    items: Vec<Choice<T>>,
    selection: Option<&T>,
    window: &mut Window,
    cx: &mut App,
) {
    let mut cache = cached.borrow_mut();
    if cache.as_ref() == items {
        if let Some(value) = selection
            && state.read(cx).selected_value() != Some(value)
        {
            state.update(cx, |field, cx| field.set_selected_value(value, window, cx));
        }
        return;
    }
    *cache = Rc::from(items.as_slice());
    state.update(cx, |field, cx| {
        field.set_items(items, window, cx);
        if let Some(value) = selection {
            field.set_selected_value(value, window, cx);
        }
    });
}

pub struct ResourceBrowser {
    pub kind: ResourceKind,
    pub menu_items: ResourceMenuItems,
    pub filters_expanded: bool,
    pub origin: Option<ResourceOrigin>,
    pub query: Entity<InputState>,
    pub target: Entity<SelectFieldState<Option<ItemId>>>,
    pub source: Entity<SelectFieldState<ResourceSource>>,
    pub preferred_source: ResourceSource,
    pub game: Entity<SelectFieldState<GameFilter>>,
    pub loader: Entity<SelectFieldState<LoaderFilter>>,
    pub category: Entity<SelectFieldState<Option<&'static str>>>,
    pub sort: Entity<SelectFieldState<Sort>>,
    pub world: Entity<SelectFieldState<Option<ItemId>>>,
    pub remote: modrinth_browser::ModrinthBrowser,
    pub curseforge: curseforge_browser::CurseForgeBrowser,
    pub results_scroll: ListState,
    pub wheel: Rc<Cell<Option<WheelSlide>>>,
    pub results_shown: Option<Instant>,
    /// A row asked to install before its versions were known.
    pub quick: bool,
    pub picker: VersionPicker,
}

impl ResourceBrowser {
    pub fn target_id(&self, cx: &App) -> Option<ItemId> {
        self.target.read(cx).selected_value().copied().flatten()
    }

    pub fn target<'a>(&self, library: &'a Library, cx: &App) -> Option<&'a Instance> {
        library.instance(self.target_id(cx)?)
    }

    pub fn world_id(&self, cx: &App) -> Option<ItemId> {
        self.world.read(cx).selected_value().copied().flatten()
    }

    pub fn selected_world<'a>(&self, instance: &'a Instance, cx: &App) -> Option<&'a WorldSave> {
        let id = self.world_id(cx)?;
        instance.worlds.iter().find(|world| world.id == id)
    }

    pub fn game_filter(&self, cx: &App) -> GameFilter {
        self.game
            .read(cx)
            .selected_value()
            .cloned()
            .unwrap_or_default()
    }

    pub fn loader_filter(&self, cx: &App) -> LoaderFilter {
        self.loader
            .read(cx)
            .selected_value()
            .copied()
            .unwrap_or_default()
    }

    pub fn has_detail_origin(&self) -> bool {
        self.origin.is_some()
    }

    pub fn source(&self) -> ResourceSource {
        if self.kind == ResourceKind::World {
            return ResourceSource::CurseForge;
        }
        self.preferred_source
    }

    pub fn clear_searches(&mut self, cx: &mut App) {
        self.remote.clear(cx);
        self.curseforge.clear_search();
        self.reset_result_rows(0);
    }

    pub fn reset_result_rows(&mut self, count: usize) {
        self.wheel.set(None);
        self.results_scroll.reset(count);
    }

    pub fn search_loader(&self, library: &Library, cx: &App) -> Option<Loader> {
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

    pub fn search_game(&self, library: &Library, cx: &App) -> Option<String> {
        match self.game_filter(cx) {
            GameFilter::Follow if self.kind != ResourceKind::Pack => self
                .target(library, cx)
                .map(|instance| instance.version.clone()),
            GameFilter::Exact(game) => Some(game),
            _ => None,
        }
    }

    pub fn set_filters_default(&self, window: &mut Window, cx: &mut App) {
        self.query
            .update(cx, |field, cx| field.set_value("", window, cx));
        self.set_filter_choices_default(window, cx);
    }

    pub fn set_filter_choices_default(&self, window: &mut Window, cx: &mut App) {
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

    pub fn filters_active(&self, cx: &App) -> bool {
        !self.query.read(cx).value().is_empty() || self.filter_count(cx) > 0
    }

    /// Changed menus. The search stays in view, so it does not count.
    pub fn filter_count(&self, cx: &App) -> usize {
        let category_active = match self.source() {
            ResourceSource::Modrinth => self
                .category
                .read(cx)
                .selected_value()
                .is_some_and(Option::is_some),
            ResourceSource::CurseForge => self.curseforge.category_id(cx).is_some(),
        };
        let sorted = self
            .sort
            .read(cx)
            .selected_value()
            .is_some_and(|sort| *sort != Sort::Relevance);

        [
            category_active,
            self.game_filter(cx) != GameFilter::Follow,
            self.loader_filter(cx) != LoaderFilter::Follow,
            sorted,
        ]
        .into_iter()
        .filter(|active| *active)
        .count()
    }

    pub fn refresh_targets(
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
        let mut items = library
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
            .collect::<Vec<_>>();
        if items.is_empty() {
            items.push(Choice::localized(None, "无可选实例"));
        }
        sync_menu(
            &self.target,
            &self.menu_items.targets,
            items,
            Some(&target),
            window,
            cx,
        );
    }

    pub fn refresh_worlds(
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

    pub fn refresh_options(&self, library: &Library, window: &mut Window, cx: &mut App) {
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
            self.curseforge.refresh_categories(
                curseforge_browser::project_type(self.kind),
                window,
                cx,
            );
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
        if source == ResourceSource::CurseForge {
            let games = self.curseforge.games(
                curseforge_browser::project_type(self.kind),
                self.search_loader(library, cx),
            );
            game_choices.extend(version_choices(games));
        } else if self.kind == ResourceKind::Pack {
            let games = self
                .remote
                .pack_game_options(self.search_loader(library, cx));
            game_choices.extend(version_choices(games.iter().map(String::as_str)));
        } else {
            let installed = library.instances.iter().map(|item| item.version.as_str());
            let remote = self.remote.game_versions.names.iter().map(String::as_str);
            game_choices.extend(version_choices(installed.chain(remote)));
        }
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

fn version_choices<'a>(
    games: impl Iterator<Item = &'a str>,
) -> impl Iterator<Item = Choice<GameFilter>> {
    // Sorting labels first removes duplicates before parsing and breaks numeric ties consistently.
    let mut labels: Vec<_> = games.collect();
    labels.sort_unstable_by(|a, b| b.cmp(a));
    labels.dedup();
    labels.sort_by_cached_key(|game| Reverse(version_order(game)));

    labels
        .into_iter()
        .map(|game| Choice::new(GameFilter::Exact(game.to_owned()), game.to_owned()))
}

pub fn version_order(version: &str) -> [u32; 3] {
    let mut result = [0; 3];
    for (index, segment) in version.split('.').take(3).enumerate() {
        result[index] = segment.parse().unwrap_or_default();
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_menu_orders_numeric_ties_by_label_and_drops_duplicates() {
        let names = ["1.9", "1.21.0", "24w40a", "1.21", "1.9", "1.21.1", "24w40b"];
        let games: Vec<_> = version_choices(names.into_iter())
            .map(|choice| choice.text().to_string())
            .collect();

        assert_eq!(
            games,
            ["1.21.1", "1.21.0", "1.21", "1.9", "24w40b", "24w40a"]
        );
    }
}
