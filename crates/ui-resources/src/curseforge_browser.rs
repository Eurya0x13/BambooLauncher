use super::{Loader, modrinth_browser::Remote};
use bamboo_curseforge::curseforge::{
    self, Category, Client, Project, ProjectType, Release, Search,
};
use bamboo_design::design_system::{Choice, SelectFieldState, select_field_on};
use gpui_kit::{App, Entity, Task, Window};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::Instant,
};

use bamboo_ui_model::catalog::ResourceKind;

pub fn project_type(kind: ResourceKind) -> ProjectType {
    use bamboo_modrinth::modrinth::ContentKind;
    match kind {
        ResourceKind::Pack => ProjectType::Pack,
        ResourceKind::Mod => ProjectType::Mod,
        ResourceKind::Texture => ProjectType::Content(ContentKind::ResourcePack),
        ResourceKind::Shader => ProjectType::Content(ContentKind::Shader),
        ResourceKind::Data => ProjectType::Content(ContentKind::DataPack),
        ResourceKind::World => ProjectType::World,
    }
}

pub struct CurseForgeBrowser {
    pub client: Result<Option<Client>, String>,
    pub category: Entity<SelectFieldState<Option<u32>>>,
    pub categories: HashMap<ProjectType, Remote<Vec<Category>>>,
    pub available_games: HashMap<(ProjectType, Option<Loader>), HashSet<String>>,
    pub pack_games_requested_at: Option<Instant>,
    pub offset: usize,
    pub key: Option<Search>,
    pub results: Remote<curseforge::Page<Project>>,
    pub search_task: Option<Task<()>>,
    pub project: Option<u32>,
    pub versions: Remote<Vec<Arc<Release>>>,
    pub versions_task: Option<Task<()>>,
}

impl CurseForgeBrowser {
    pub fn new(category: Entity<SelectFieldState<Option<u32>>>) -> Self {
        Self {
            client: Client::from_env().map_err(|error| format!("{error:#}")),
            category,
            categories: HashMap::new(),
            available_games: HashMap::new(),
            pack_games_requested_at: None,
            offset: 0,
            key: None,
            results: Remote::Idle,
            search_task: None,
            project: None,
            versions: Remote::Idle,
            versions_task: None,
        }
    }

    pub fn label(&self) -> &'static str {
        match &self.client {
            Ok(Some(client)) if client.preview() => tr!("CurseForge（预览）"),
            _ => "CurseForge",
        }
    }

    /// Installed files keep the project under this identifier.
    pub fn record_id(&self, id: u32) -> String {
        match &self.client {
            Ok(Some(client)) => client.record_id(id),
            _ => String::new(),
        }
    }

    pub fn games(
        &self,
        kind: ProjectType,
        loader: Option<Loader>,
    ) -> impl Iterator<Item = String> + '_ {
        self.available_games
            .get(&(kind, loader))
            .into_iter()
            .flatten()
            .cloned()
    }

    pub fn category_field(
        &self,
        background: gpui_kit::Hsla,
        cx: &App,
    ) -> impl gpui_kit::IntoElement {
        select_field_on(
            "curseforge-category",
            tr!("分类"),
            tr!("全部分类"),
            &self.category,
            background,
            cx,
        )
    }

    pub fn category_id(&self, cx: &App) -> Option<u32> {
        self.category.read(cx).selected_value().copied().flatten()
    }

    pub fn reset_category(&self, window: &mut Window, cx: &mut App) {
        self.category
            .update(cx, |field, cx| field.set_selected_value(&None, window, cx));
    }

    pub fn choices(&self, kind: ProjectType) -> Vec<Choice<Option<u32>>> {
        let categories = match self.categories.get(&kind) {
            Some(Remote::Ready(categories)) => categories.as_slice(),
            _ => &[],
        };

        std::iter::once(Choice::localized(None, "全部分类"))
            .chain(
                categories
                    .iter()
                    .map(|category| Choice::new(Some(category.id), category.name.clone())),
            )
            .collect()
    }

    pub fn refresh_categories(&self, kind: ProjectType, window: &mut Window, cx: &mut App) {
        let items = self.choices(kind);
        self.category.update(cx, |field, cx| {
            field.set_items(items, window, cx);
            if field.selected_value().is_none() {
                field.set_selected_value(&None, window, cx);
            }
        });
    }

    pub fn clear_search(&mut self) {
        self.offset = 0;
        self.key = None;
        self.search_task = None;
        self.results = Remote::Idle;
        self.clear_versions();
    }

    pub fn clear_versions(&mut self) {
        self.project = None;
        self.versions = Remote::Idle;
        self.versions_task = None;
    }

    pub fn record_games(
        &mut self,
        kind: ProjectType,
        page: &curseforge::Page<Project>,
    ) -> Vec<(Option<Loader>, Vec<String>)> {
        let mut observations = Vec::new();
        for loader in game_filter_loaders() {
            let known = self.available_games.entry((kind, loader)).or_default();
            let mut added = Vec::new();
            for game in page.data.iter().flat_map(|project| project.games(loader)) {
                if !known.contains(game) {
                    known.insert(game.to_owned());
                    if kind == ProjectType::Pack {
                        added.push(game.to_owned());
                    }
                }
            }
            if !added.is_empty() {
                observations.push((loader, added));
            }
        }
        observations
    }

    pub fn project(&self) -> Option<&Project> {
        let id = self.project?;
        match &self.results {
            Remote::Ready(page) => page.data.iter().find(|project| project.id == id),
            _ => None,
        }
    }

    pub fn release(&self, id: &str) -> Option<&Arc<Release>> {
        let id = id.parse::<u32>().ok()?;
        match &self.versions {
            Remote::Ready(versions) => versions.iter().find(|version| version.id == id),
            _ => None,
        }
    }
}

pub fn game_filter_loaders() -> impl Iterator<Item = Option<Loader>> {
    std::iter::once(None).chain(
        Loader::ALL
            .into_iter()
            .filter(|loader| {
                matches!(
                    loader,
                    Loader::Fabric | Loader::Forge | Loader::NeoForge | Loader::Quilt
                )
            })
            .map(Some),
    )
}
