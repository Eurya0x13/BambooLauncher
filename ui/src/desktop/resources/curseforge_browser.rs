use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::Instant,
};

use gpui_kit::{
    App, Context, Div, Entity, IntoElement, ParentElement as _, Stateful, Styled as _, Task,
    Window, div,
};

use crate::{
    design_system::{
        Button, ButtonState, ButtonVariant, Choice, ControlSize, SelectFieldState, StatusTone,
        loading_indicator, new_select, scrollable, select_field_on, status, tokens::*,
    },
    minecraft::{
        curseforge::{
            self, Category, Client, PAGE_SIZE, Project, ProjectType, Release, ResourceTarget,
            Search,
        },
        modrinth::{ContentKind, InstalledMod, shader_loader_name},
        pack_games,
    },
};

use super::{
    super::widgets::{column, empty, field_row, labels, muted, reset_scroll, row},
    AppShell, Instance, Loader, ResourceKind, ResourceRow, ResourceSource, SEARCH_DEBOUNCE,
    SearchAction, Sort, WorldSave,
    install::{InstallIssue, cached_data_pack},
    modrinth_browser::{Remote, version_tokens},
    watch_results,
};

pub(super) struct CurseForgeBrowser {
    client: Result<Option<Client>, String>,
    category: Entity<SelectFieldState<Option<u32>>>,
    categories: HashMap<ProjectType, Remote<Vec<Category>>>,
    available_games: HashMap<(ProjectType, Option<Loader>), HashSet<String>>,
    pack_games_requested_at: Option<Instant>,
    pub(super) offset: usize,
    key: Option<Search>,
    results: Remote<curseforge::Page<Project>>,
    search_task: Option<Task<()>>,
    project: Option<u32>,
    versions: Remote<Vec<Arc<Release>>>,
    versions_task: Option<Task<()>>,
}

impl CurseForgeBrowser {
    pub(super) fn new(window: &mut Window, cx: &mut Context<AppShell>) -> Self {
        let category = new_select(vec![Choice::localized(None, "全部分类")], None, window, cx);
        watch_results(&category, window, cx);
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

    pub(super) fn label(&self) -> &'static str {
        match &self.client {
            Ok(Some(client)) if client.preview() => tr!("CurseForge（预览）"),
            _ => "CurseForge",
        }
    }

    pub(super) fn games(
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

    pub(super) fn category_field(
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

    pub(super) fn category_id(&self, cx: &App) -> Option<u32> {
        self.category.read(cx).selected_value().copied().flatten()
    }

    pub(super) fn reset_category(&self, window: &mut Window, cx: &mut App) {
        self.category
            .update(cx, |field, cx| field.set_selected_value(&None, window, cx));
    }

    pub(super) fn refresh_categories(&self, kind: ProjectType, window: &mut Window, cx: &mut App) {
        let categories = match self.categories.get(&kind) {
            Some(Remote::Ready(categories)) => categories.as_slice(),
            _ => &[],
        };
        self.category.update(cx, |field, cx| {
            let items = std::iter::once(Choice::localized(None, "全部分类"))
                .chain(
                    categories
                        .iter()
                        .map(|category| Choice::new(Some(category.id), category.name.clone())),
                )
                .collect();
            field.set_items(items, window, cx);
            if field.selected_value().is_none() {
                field.set_selected_value(&None, window, cx);
            }
        });
    }

    pub(super) fn clear_search(&mut self) {
        self.offset = 0;
        self.key = None;
        self.search_task = None;
        self.results = Remote::Idle;
        self.clear_versions();
    }

    fn clear_versions(&mut self) {
        self.project = None;
        self.versions = Remote::Idle;
        self.versions_task = None;
    }

    fn record_games(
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

    fn project(&self) -> Option<&Project> {
        let id = self.project?;
        match &self.results {
            Remote::Ready(page) => page.data.iter().find(|project| project.id == id),
            _ => None,
        }
    }

    fn release(&self, id: &str) -> Option<&Arc<Release>> {
        let id = id.parse::<u32>().ok()?;
        match &self.versions {
            Remote::Ready(versions) => versions.iter().find(|version| version.id == id),
            _ => None,
        }
    }
}

impl AppShell {
    fn load_curseforge_pack_games(
        &mut self,
        client: Client,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = &mut self.resources.curseforge;
        if state
            .pack_games_requested_at
            .is_some_and(|at| at.elapsed() < pack_games::REFRESH_INTERVAL)
        {
            return;
        }
        state.pack_games_requested_at = Some(Instant::now());
        let source = cache_source(&client);
        cx.spawn_in(window, async move |view, cx| {
            let cached: Vec<_> = cx
                .background_executor()
                .spawn(async move {
                    game_filter_loaders()
                        .map(|loader| {
                            let index = pack_games::Scope { source, loader }.read();
                            (
                                loader,
                                index.supported().map(str::to_owned).collect::<Vec<_>>(),
                            )
                        })
                        .collect()
                })
                .await;
            let _ = view.update_in(cx, |view, window, cx| {
                let state = &mut view.resources.curseforge;
                for (loader, games) in cached {
                    state
                        .available_games
                        .entry((ProjectType::Pack, loader))
                        .or_default()
                        .extend(games);
                }
                let loader = view.resources.search_loader(&view.library, cx);
                view.sync_pack_game_options(ResourceSource::CurseForge, loader, window, cx);
            });
            let updated = cx
                .background_executor()
                .spawn(async move {
                    client.search(&Search {
                        kind: ProjectType::Pack,
                        query: String::new(),
                        game: None,
                        loader: None,
                        category: None,
                        sort: Some(3),
                        offset: 0,
                    })
                })
                .await;
            if let Ok(updated) = updated {
                let _ = view.update_in(cx, |view, window, cx| {
                    let observed = view
                        .resources
                        .curseforge
                        .record_games(ProjectType::Pack, &updated);
                    persist_observed_games(source, observed, cx);
                    let loader = view.resources.search_loader(&view.library, cx);
                    view.sync_pack_game_options(ResourceSource::CurseForge, loader, window, cx);
                });
            }
        })
        .detach();
    }

    fn load_curseforge_categories(
        &mut self,
        kind: ProjectType,
        client: Client,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = &mut self.resources.curseforge;
        if matches!(
            state.categories.get(&kind),
            Some(Remote::Loading | Remote::Ready(_))
        ) {
            return;
        }
        state.categories.insert(kind, Remote::Loading);
        cx.spawn_in(window, async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { client.categories(kind) })
                .await;
            let _ = view.update_in(cx, |view, window, cx| {
                let current = view.resources.source() == ResourceSource::CurseForge
                    && view.resources.kind.curseforge() == kind;
                let state = &mut view.resources.curseforge;
                state.categories.insert(
                    kind,
                    match result {
                        Ok(categories) => Remote::Ready(categories),
                        Err(error) => Remote::Failed(format!("{error:#}")),
                    },
                );
                if current {
                    state.refresh_categories(kind, window, cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn refresh_curseforge_search(
        &mut self,
        action: SearchAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let browser = &self.resources;
        let state = &browser.curseforge;
        let client = match &state.client {
            Ok(Some(client)) => client.clone(),
            Ok(None) => {
                self.resources.reset_result_rows(0);
                self.resources.curseforge.results = Remote::Failed(
                    tr!("配置 CurseForge API Key 或启动本地预览后可浏览资源。").into(),
                );
                cx.notify();
                return;
            }
            Err(error) => {
                self.resources.reset_result_rows(0);
                self.resources.curseforge.results = Remote::Failed(error.clone());
                cx.notify();
                return;
            }
        };
        let search = Search {
            kind: browser.kind.curseforge(),
            query: browser.query.read(cx).value().trim().to_owned(),
            game: browser.search_game(&self.library, cx),
            loader: browser.search_loader(&self.library, cx),
            category: state.category_id(cx),
            sort: match browser.sort.read(cx).selected_value() {
                Some(Sort::Downloads) => Some(6),
                Some(Sort::Newest) => Some(11),
                Some(Sort::Updated) => Some(3),
                _ => None,
            },
            offset: state.offset,
        };
        if search.kind == ProjectType::Pack {
            self.load_curseforge_pack_games(client.clone(), window, cx);
        }
        let state = &self.resources.curseforge;
        if action != SearchAction::Retry && state.key.as_ref() == Some(&search) {
            cx.notify();
            return;
        }
        self.load_curseforge_categories(search.kind, client.clone(), window, cx);
        self.resources.release.update(cx, |field, cx| {
            field.set_items(Vec::new(), window, cx);
            field.set_selected_value(&None, window, cx);
        });
        let state = &mut self.resources.curseforge;
        self.resources.results_shown = None;
        self.resources.detail_changed = None;
        state.key = Some(search.clone());
        state.results = Remote::Loading;
        state.clear_versions();
        let cache = cache_source(&client);
        state.search_task = Some(cx.spawn_in(window, async move |view, cx| {
            let executor = cx.background_executor();
            if action == SearchAction::Type {
                executor.timer(SEARCH_DEBOUNCE).await;
            }
            let requested = search.clone();
            let result = executor
                .spawn(async move { client.search(&requested) })
                .await;
            let _ = view.update_in(cx, |view, window, cx| {
                if view.resources.source() != ResourceSource::CurseForge
                    || view.resources.kind.curseforge() != search.kind
                    || view.resources.curseforge.key.as_ref() != Some(&search)
                {
                    return;
                }
                let state = &mut view.resources.curseforge;
                let first = result
                    .as_ref()
                    .ok()
                    .and_then(|page| page.data.first())
                    .map(|project| project.id);
                state.results = match result {
                    Ok(page) => {
                        let observed = state.record_games(search.kind, &page);
                        persist_observed_games(cache, observed, cx);
                        Remote::Ready(page)
                    }
                    Err(error) => Remote::Failed(format!("{error:#}")),
                };
                let count = match &state.results {
                    Remote::Ready(page) => page.data.len(),
                    _ => 0,
                };
                view.resources.reset_result_rows(count);
                view.resources.refresh_options(&view.library, window, cx);
                view.resources.results_shown = first.map(|_| Instant::now());
                if let Some(project) = first {
                    view.select_curseforge_project(project, false, window, cx);
                }
                cx.notify();
            });
        }));
        self.resources.reset_result_rows(0);
        cx.notify();
    }

    fn select_curseforge_project(
        &mut self,
        id: u32,
        retry: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = &mut self.resources.curseforge;
        if !retry && state.project == Some(id) {
            return;
        }
        let (Ok(Some(client)), Some(search)) = (&state.client, state.key.clone()) else {
            return;
        };
        let client = client.clone();
        self.resources.detail_changed = (state.project.is_some() && !retry).then(Instant::now);
        state.project = Some(id);
        state.versions = Remote::Loading;
        reset_scroll(&self.resources.inspector_scroll);
        self.resources.release.update(cx, |field, cx| {
            field.set_items(Vec::new(), window, cx);
            field.set_selected_value(&None, window, cx);
        });
        state.versions_task = Some(cx.spawn_in(window, async move |view, cx| {
            let requested = search.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    client.versions(
                        id,
                        requested.kind,
                        requested.game.as_deref(),
                        requested.loader,
                    )
                })
                .await;
            let _ = view.update_in(cx, |view, window, cx| {
                if view.resources.source() != ResourceSource::CurseForge
                    || view.resources.kind.curseforge() != search.kind
                {
                    return;
                }
                let target = view.resources.target(&view.library, cx);
                let state = &mut view.resources.curseforge;
                if state.key.as_ref() != Some(&search) || state.project != Some(id) {
                    return;
                }
                state.versions = match result {
                    Ok(mut versions) => {
                        if let Some(target) = target.filter(|_| search.kind != ProjectType::Pack) {
                            versions.sort_by_key(|file| {
                                !file.usable() || !compatible_with_target(file, search.kind, target)
                            });
                        }
                        let preferred = versions
                            .iter()
                            .find(|file| file.usable())
                            .or(versions.first());
                        let value = preferred.map(|file| file.id.to_string());
                        view.resources.release.update(cx, |field, cx| {
                            field.set_items(
                                versions
                                    .iter()
                                    .map(|file| {
                                        Choice::new(Some(file.id.to_string()), file.name.clone())
                                    })
                                    .collect(),
                                window,
                                cx,
                            );
                            field.set_selected_value(&value, window, cx);
                        });
                        Remote::Ready(versions)
                    }
                    Err(error) => Remote::Failed(format!("{error:#}")),
                };
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(super) fn curseforge_results(
        &self,
        compact: bool,
        cx: &Context<Self>,
    ) -> (Option<Div>, Div) {
        let state = &self.resources.curseforge;
        let label = self.resources.kind.label();
        let list = column().gap(SPACE_S2);
        let page = match &state.results {
            Remote::Idle | Remote::Loading => {
                return (
                    None,
                    list.child(loading_indicator(
                        "curseforge-search",
                        tr!("正在搜索 CurseForge…"),
                        cx,
                    )),
                );
            }
            Remote::Failed(error) => {
                let list = list
                    .items_start()
                    .child(status(tr!("CurseForge 搜索不可用"), StatusTone::Danger, cx))
                    .child(TEXT_CAPTION.apply(muted(error.clone(), cx)))
                    .children(matches!(state.client, Ok(Some(_))).then(|| {
                        Button::new("retry-curseforge-search", tr!("重试"))
                            .tile()
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.refresh_curseforge_search(SearchAction::Retry, window, cx)
                            }))
                    }))
                    .children((self.resources.kind == ResourceKind::World).then(|| {
                        Button::new("world-browse", tr!("在 CurseForge 浏览地图"))
                            .tile()
                            .variant(ButtonVariant::Ghost)
                            .on_click(|_, _, cx| {
                                cx.open_url("https://www.curseforge.com/minecraft/worlds")
                            })
                    }));
                return (None, list);
            }
            Remote::Ready(page) => page,
        };
        let total = page.total();
        let offset = state.offset;
        let page_number = offset / PAGE_SIZE + 1;
        let pages = total.div_ceil(PAGE_SIZE).max(1);
        let controls = row()
            .gap(SPACE_S2)
            .child(
                Button::new("curseforge-previous-page", tr!("上一页"))
                    .tile()
                    .size(ControlSize::Small)
                    .variant(ButtonVariant::Outline)
                    .state(ButtonState::disabled_if(offset == 0))
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.resources.curseforge.offset = offset.saturating_sub(PAGE_SIZE);
                        view.refresh_curseforge_search(SearchAction::Browse, window, cx);
                    })),
            )
            .child(TEXT_CAPTION.apply(muted(format!("{page_number}/{pages}"), cx)))
            .child(
                Button::new("curseforge-next-page", tr!("下一页"))
                    .tile()
                    .size(ControlSize::Small)
                    .variant(ButtonVariant::Outline)
                    .state(ButtonState::disabled_if(offset + PAGE_SIZE >= total))
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.resources.curseforge.offset = offset + PAGE_SIZE;
                        view.refresh_curseforge_search(SearchAction::Browse, window, cx);
                    })),
            );
        let needs_game = state
            .key
            .as_ref()
            .is_some_and(|search| search.loader.is_some() && search.game.is_none());
        let header = column()
            .gap(SPACE_S1)
            .child(
                row()
                    .justify_between()
                    .child(
                        TEXT_CAPTION.apply(muted(tr_format!("共 {total} 项", total = total), cx)),
                    )
                    .child(controls),
            )
            .children(needs_game.then(|| {
                TEXT_CAPTION.apply(muted(tr!("选择游戏版本后应用 CurseForge 加载器筛选。"), cx))
            }));
        if page.data.is_empty() {
            return (
                Some(header),
                list.child(empty(
                    tr_format!("没有匹配的 CurseForge {label}。", label = label),
                    cx,
                )),
            );
        }
        let owner = cx.weak_entity();
        let surface_opacity = self.appearance.workspace_surface_opacity();
        let list = self.resource_results_list(
            "curseforge-results",
            format!("CurseForge {label}"),
            move |index, _, cx| {
                let row = owner.upgrade().and_then(|view| {
                    let state = &view.read(cx).resources.curseforge;
                    let Remote::Ready(page) = &state.results else {
                        return None;
                    };
                    let project = page.data.get(index)?;
                    let id = project.id;
                    let owner = owner.clone();
                    Some(Self::resource_row(
                        ResourceRow {
                            id: &id.to_string(),
                            title: &project.name,
                            summary: &project.summary,
                            source: state.label(),
                            icon: None,
                            remote_icon: None,
                            labels: project
                                .categories
                                .iter()
                                .map(|category| category.name.as_str())
                                .collect(),
                            selected: state.project == Some(id),
                        },
                        compact,
                        surface_opacity,
                        cx,
                        move |_, window, cx| {
                            let _ = owner.update(cx, |view, cx| {
                                view.select_curseforge_project(id, false, window, cx);
                            });
                        },
                    ))
                });
                row.map_or_else(|| div().into_any_element(), IntoElement::into_any_element)
            },
        );
        (Some(header), list)
    }

    pub(super) fn curseforge_inspector(
        &self,
        inspector: Stateful<Div>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let field_surface = self.appearance.workspace_surface(cx);
        let state = &self.resources.curseforge;
        let kind = self.resources.kind.curseforge();
        let label = self.resources.kind.label();
        let is_data_pack = kind == ProjectType::Content(ContentKind::DataPack);
        let Some(project) = state.project() else {
            return inspector.child(
                column()
                    .p(DESKTOP_INSPECTOR_PADDING)
                    .child(TEXT_H2.apply(div().child(tr!("资源详情"))))
                    .child(empty(
                        tr_format!("选择{label}查看可用版本。", label = label),
                        cx,
                    )),
            );
        };
        let mut body = column()
            .child(TEXT_H2.apply(div().child(project.name.clone())))
            .child(labels(
                project
                    .categories
                    .iter()
                    .map(|category| category.name.as_str()),
                cx,
            ))
            .child(super::resource_source_details(
                state.label(),
                project.authors.iter().map(|author| author.name.as_str()),
                project.download_count,
                cx,
            ))
            .child(muted(project.summary.clone(), cx))
            .children(is_data_pack.then(|| {
                select_field_on(
                    "resource-world",
                    tr!("目标存档"),
                    tr!("选择存档"),
                    &self.resources.world,
                    field_surface,
                    cx,
                )
            }));
        body = match &state.versions {
            Remote::Idle | Remote::Loading => body.child(loading_indicator(
                "curseforge-files",
                tr!("正在读取可用版本…"),
                cx,
            )),
            Remote::Failed(error) => {
                let id = project.id;
                body.child(status(
                    tr!("读取 CurseForge 版本失败"),
                    StatusTone::Danger,
                    cx,
                ))
                .child(TEXT_CAPTION.apply(muted(error.clone(), cx)))
                .child(
                    Button::new("retry-curseforge-files", tr!("重试"))
                        .tile()
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.select_curseforge_project(id, true, window, cx)
                        })),
                )
            }
            Remote::Ready(versions) if versions.is_empty() => body.child(empty(
                tr_format!("这个{label}没有匹配当前筛选的可安装版本。", label = label),
                cx,
            )),
            Remote::Ready(_) => body.child(select_field_on(
                "curseforge-release",
                tr!("版本"),
                tr!("选择版本"),
                &self.resources.release,
                field_surface,
                cx,
            )),
        };
        let release = self.curseforge_release(cx);
        if let Some(file) = release {
            body = body.child(
                div()
                    .child(field_row(
                        tr!("版本标签"),
                        version_tokens(file.game_versions.clone()),
                        cx,
                    ))
                    .children(
                        (kind == ProjectType::Content(ContentKind::Shader)).then(|| {
                            field_row(tr!("所需光影加载器"), shader_requirement(file), cx)
                        }),
                    )
                    .child(field_row(
                        tr!("发布日期"),
                        file.file_date
                            .split('T')
                            .next()
                            .unwrap_or_default()
                            .to_owned(),
                        cx,
                    ))
                    .child(field_row(
                        tr!("文件大小"),
                        format!("{:.1} MiB", file.size as f64 / 1_048_576.),
                        cx,
                    )),
            );
        }
        inspector
            .child(
                scrollable(
                    "resource-inspector-scroll",
                    &self.resources.inspector_scroll,
                    super::state_feedback(
                        self.resources.detail_changed,
                        body.p(DESKTOP_INSPECTOR_PADDING),
                    ),
                )
                .flex_1(),
            )
            .children(release.map(|file| {
                let issue = if !project.downloadable() || !file.usable() {
                    Some(InstallIssue::Unavailable)
                } else if kind != ProjectType::Pack {
                    self.curseforge_install_target(project.id, file, cx).err()
                } else {
                    None
                };
                self.resource_install_footer(
                    issue.as_ref(),
                    (kind == ProjectType::Pack)
                        .then(|| self.curseforge_pack_download(file.id))
                        .flatten(),
                    is_data_pack && self.resources.world_id(cx).is_none(),
                    cx,
                    move |view, window, cx| {
                        if kind == ProjectType::Pack {
                            view.confirm_curseforge_pack(window, cx);
                        } else {
                            view.confirm_curseforge_resource(window, cx);
                        }
                    },
                )
            }))
    }

    fn curseforge_release(&self, cx: &App) -> Option<&Arc<Release>> {
        let id = self
            .resources
            .release
            .read(cx)
            .selected_value()
            .and_then(Option::as_deref)?;
        self.resources.curseforge.release(id)
    }

    fn confirm_curseforge_pack(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = &self.resources.curseforge;
        let (Ok(Some(client)), Some(project), Some(search), Some(file)) = (
            &state.client,
            state.project(),
            &state.key,
            self.curseforge_release(cx),
        ) else {
            return;
        };
        if let Some(id) = self.curseforge_pack_download(file.id) {
            self.open_download(id, window, cx);
            return;
        }
        if !project.downloadable() || !file.usable() {
            return;
        }
        let title = project.name.clone();
        let description = tr_format!("将「{title}」安装为新实例", title = title);
        let mut lines = vec![
            format!("{} - {}", file.name, file.filename),
            tr!("按 ZIP 清单安装游戏、加载器和必需文件。").into(),
            tr!("可选文件默认跳过。").into(),
        ];
        if client.preview() {
            lines.push(tr!("本地预览样例。").into());
        }
        #[cfg(target_os = "android")]
        lines.extend(crate::minecraft::diagnostics::android_pack::preview([file
            .filename
            .as_str()]));
        let request = curseforge::PackRequest {
            isolation: self.game_settings.saved.isolation,
            #[cfg(not(target_os = "android"))]
            java: self.game_settings.saved.game.java.clone(),
            client: client.clone(),
            project: project.id,
            title,
            release: file.clone(),
            game: search.game.clone(),
            loader: search.loader.filter(|_| search.game.is_some()),
        };
        self.confirm(
            tr!("安装 CurseForge 整合包"),
            description,
            lines,
            tr!("开始安装"),
            ButtonVariant::Primary,
            window,
            cx,
            move |view, window, cx| view.install_curseforge_pack(request, window, cx),
        );
    }

    fn curseforge_install_target(
        &self,
        project: u32,
        file: &Release,
        cx: &App,
    ) -> Result<(&Instance, Option<&WorldSave>), InstallIssue> {
        let state = &self.resources.curseforge;
        let target = self.resource_install_target(cx)?;
        let Ok(Some(client)) = &state.client else {
            return Err(InstallIssue::Unavailable);
        };
        let kind = self.resources.kind.curseforge();
        if kind == ProjectType::Mod && target.loader == Loader::Vanilla {
            return Err(InstallIssue::ModLoader);
        }
        if !compatible_with_target(file, kind, target) {
            let target_label = if kind == ProjectType::Mod {
                format!("Minecraft {} - {}", target.version, target.loader.label())
            } else {
                format!("Minecraft {}", target.version)
            };
            return Err(InstallIssue::Incompatible(target_label));
        }
        let project = client.record_id(project);
        if kind == ProjectType::Mod
            && target
                .mods
                .iter()
                .any(|item| item.record.project_id == project)
        {
            return Err(InstallIssue::ProjectInstalled);
        }
        let ProjectType::Content(kind) = kind else {
            return Ok((target, None));
        };
        let world = self.resource_install_world(kind, target, cx)?;
        if target.assets.iter().any(|item| {
            item.record.kind == kind
                && item.record.world.as_deref() == world.map(|world| world.record.folder.as_str())
                && item
                    .record
                    .release
                    .as_ref()
                    .is_some_and(|release| release.project_id == project)
        }) {
            return Err(InstallIssue::ProjectInstalled);
        }
        Ok((target, world))
    }

    fn confirm_curseforge_resource(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = &self.resources.curseforge;
        let (Ok(Some(client)), Some(project), Some(file)) =
            (&state.client, state.project(), self.curseforge_release(cx))
        else {
            return;
        };
        if !project.downloadable() || !file.usable() {
            return;
        }
        let Ok((target, world)) = self.curseforge_install_target(project.id, file, cx) else {
            return;
        };
        let Some(directory) = target.content_directory().map(std::path::Path::to_owned) else {
            return;
        };
        let target_id = target.id;
        let origin = self.resource_return_route(target_id);
        let kind = self.resources.kind;
        let mut lines = vec![
            format!("Minecraft {}", target.version),
            format!("{} - {}", file.name, file.filename),
        ];
        let destination = match kind.curseforge() {
            ProjectType::Mod => {
                lines.push(tr_format!("Mod 加载器 - {}", target.loader.label()));
                if file.has_required_dependencies() {
                    lines.push(tr!("安装时同时解析并下载必需依赖。").into());
                }
                ResourceTarget::Mod {
                    loader: target.loader,
                    installed: target
                        .mods
                        .iter()
                        .map(|item| InstalledMod {
                            record: item.record.clone(),
                            enabled: item.enabled,
                        })
                        .collect(),
                }
            }
            ProjectType::Content(kind) => {
                if let Some(world) = world {
                    lines.push(tr_format!("目标存档 - {}", world.record.name));
                } else if kind == ContentKind::DataPack {
                    lines.push(tr!("下载后可在游戏中手动导入。").into());
                }
                if kind == ContentKind::Shader {
                    lines.push(tr_format!("所需光影加载器 - {}", shader_requirement(file)));
                }
                let cached_file = if world.is_some() {
                    cached_data_pack(
                        target,
                        &directory,
                        &client.record_id(project.id),
                        &client.record_id(file.id),
                    )
                } else {
                    None
                };
                ResourceTarget::Content {
                    kind,
                    world: world.map(|world| world.record.folder.clone()),
                    cached_file,
                }
            }
            ProjectType::World => ResourceTarget::World,
            ProjectType::Pack => return,
        };
        let download_only = kind == ResourceKind::Data && world.is_none();
        let request = curseforge::ResourceRequest {
            client: client.clone(),
            target: destination,
            directory,
            project: project.id,
            title: project.name.clone(),
            game: target.version.clone(),
            release: file.clone(),
        };
        let description = tr_format!("将「{}」添加到「{}」", project.name, target.name);
        let (title, action) = match kind {
            ResourceKind::World => (tr!("导入世界存档"), tr!("导入")),
            _ if download_only => (tr!("下载到实例"), tr!("下载")),
            _ => (kind.install_action(), tr!("安装")),
        };
        self.confirm(
            title,
            description,
            lines,
            action,
            ButtonVariant::Primary,
            window,
            cx,
            move |view, window, cx| {
                view.install_curseforge_resource(target_id, request, origin, window, cx)
            },
        );
    }
}

fn game_filter_loaders() -> impl Iterator<Item = Option<Loader>> {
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

fn cache_source(client: &Client) -> pack_games::Source {
    if client.preview() {
        pack_games::Source::CurseForgePreview
    } else {
        pack_games::Source::CurseForge
    }
}

fn persist_observed_games(
    source: pack_games::Source,
    observations: Vec<(Option<Loader>, Vec<String>)>,
    cx: &App,
) {
    if !observations.is_empty() {
        cx.background_executor()
            .spawn(async move {
                for (loader, games) in observations {
                    pack_games::Scope { source, loader }.observe(&games);
                }
            })
            .detach();
    }
}

fn compatible_with_target(file: &Release, kind: ProjectType, target: &Instance) -> bool {
    file.supports_game(&target.version)
        && (kind != ProjectType::Mod || file.supports_loader(target.loader))
}

fn shader_requirement(file: &Release) -> String {
    let loaders = file.shader_loaders();
    if loaders.is_empty() {
        tr!("请查看作者说明并启用兼容的光影加载器").into()
    } else {
        loaders
            .iter()
            .map(|loader| shader_loader_name(loader))
            .collect::<Vec<_>>()
            .join(" / ")
    }
}
