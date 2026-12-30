use std::{sync::Arc, time::Instant};

use gpui_kit::{App, Context, Div, IntoElement, ParentElement as _, Styled as _, Window, div};

use crate::{
    design_system::{Button, ButtonVariant, tokens::*},
    minecraft::{
        curseforge::{
            self, Client, PAGE_SIZE, Project, ProjectType, Release, ResourceTarget, Search,
        },
        modrinth::{InstalledMod, shader_loader_name},
        pack_games,
    },
};

use super::{
    super::widgets::{column, empty, muted},
    Instance, Loader, ResourceKind, ResourceRow, ResourceSource, ResourcesView, SEARCH_DEBOUNCE,
    SearchAction, Sort, WorldSave,
    install::{InstallIssue, cached_data_pack},
};

use bamboo_ui_resources::curseforge_browser::*;
use bamboo_ui_resources::modrinth_browser::Remote;
use bamboo_ui_widgets::feedback::failure;

impl ResourcesView {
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
                    && project_type(view.resources.kind) == kind;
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
                self.resources.curseforge.results = Remote::Failed(error.clone());
                self.resources.reset_result_rows(0);
                cx.notify();
                return;
            }
        };
        let search = Search {
            kind: project_type(browser.kind),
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
            offset: browser.offset,
        };
        if search.kind == ProjectType::Pack {
            self.load_curseforge_pack_games(client.clone(), window, cx);
        }
        let state = &self.resources.curseforge;
        if action != SearchAction::Retry && state.key.as_ref() == Some(&search) {
            cx.notify();
            return;
        }
        self.dismiss_detail();
        self.load_curseforge_categories(search.kind, client.clone(), window, cx);
        self.resources.release = None;
        let state = &mut self.resources.curseforge;
        self.resources.results_shown = None;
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
                    || project_type(view.resources.kind) != search.kind
                    || view.resources.curseforge.key.as_ref() != Some(&search)
                {
                    return;
                }
                let state = &mut view.resources.curseforge;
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
                view.resources.show_results(count, action);
                view.resources.refresh_options(&view.library, window, cx);
                cx.notify();
            });
        }));
        self.resources.reset_result_rows(0);
        cx.notify();
    }

    pub(super) fn select_curseforge_project(
        &mut self,
        id: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = &mut self.resources.curseforge;
        let (Ok(Some(client)), Some(search)) = (&state.client, state.key.clone()) else {
            return;
        };
        let client = client.clone();
        state.project = Some(id);
        state.versions = Remote::Loading;
        self.resources.release = None;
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
            let _ = view.update_in(cx, |view, _, cx| {
                if view.resources.source() != ResourceSource::CurseForge
                    || project_type(view.resources.kind) != search.kind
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
                        view.resources.release = preferred.map(|file| file.id.to_string());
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
        layout: super::stage::ListLayout,
        cx: &Context<Self>,
    ) -> (Option<super::ResourcePager>, Div) {
        let state = &self.resources.curseforge;
        let label = self.resources.kind.label();
        let list = column().gap(SPACE_S2);
        let needs_game = state
            .key
            .as_ref()
            .is_some_and(|search| search.loader.is_some() && search.game.is_none());
        let header = |total| super::ResourcePager {
            total,
            page_size: PAGE_SIZE,
            hint: needs_game.then(|| {
                TEXT_CAPTION.apply(muted(tr!("选择游戏版本后应用 CurseForge 加载器筛选。"), cx))
            }),
        };
        let page = match &state.results {
            Remote::Idle | Remote::Loading => {
                return (
                    Some(header(0)),
                    layout.loading(tr!("正在搜索 CurseForge…"), PAGE_SIZE, cx),
                );
            }
            Remote::Failed(error) => {
                let notice = failure(
                    "curseforge-search-error",
                    tr!("CurseForge 搜索不可用"),
                    error,
                    self.compact,
                    cx,
                )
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
                return (None, notice);
            }
            Remote::Ready(page) => page,
        };
        let header = header(page.total());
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
        let list = self.resource_results_list(
            "curseforge-results",
            format!("CurseForge {label}"),
            move |index, _, cx| {
                let row = owner.upgrade().and_then(|view| {
                    let view = view.read(cx);
                    let state = &view.resources.curseforge;
                    let Remote::Ready(page) = &state.results else {
                        return None;
                    };
                    let project = page.data.get(index)?;
                    let id = project.id;
                    let owner = owner.clone();
                    let key = state.key.as_ref();
                    let loader = key.and_then(|s| s.loader);
                    let game = super::stage::latest_game(
                        project.games(loader),
                        key.and_then(|s| s.game.as_deref()),
                    );
                    let loader = loader.or_else(|| {
                        [
                            Loader::Forge,
                            Loader::Fabric,
                            Loader::Quilt,
                            Loader::NeoForge,
                        ]
                        .into_iter()
                        .find(|&loader| {
                            project
                                .games(Some(loader))
                                .any(|version| Some(version) == game.as_deref())
                        })
                    });

                    Some(super::stage::result_row(
                        ResourceRow {
                            id: &id.to_string(),
                            title: &project.name,
                            summary: &project.summary,
                            source: state.label(),
                            icon: None,
                            remote_icon: None,
                        },
                        view.stage_row_state(
                            layout,
                            &state.record_id(id),
                            project.download_count,
                            (game, loader.map(Loader::label)),
                            cx,
                        ),
                        cx,
                        owner,
                        super::actions::Project::CurseForge(id),
                    ))
                });
                row.map_or_else(|| div().into_any_element(), IntoElement::into_any_element)
            },
        );
        (Some(header), list)
    }

    pub(super) fn curseforge_issue(
        &self,
        project: &Project,
        file: &Release,
        cx: &App,
    ) -> Option<InstallIssue> {
        let kind = project_type(self.resources.kind);
        if !project.downloadable() || !file.usable() {
            Some(InstallIssue::Unavailable)
        } else if kind != ProjectType::Pack {
            self.curseforge_install_target(project.id, file, cx).err()
        } else {
            None
        }
    }

    pub(super) fn can_install_curseforge(&self, id: u32, cx: &App) -> bool {
        let Some(project) = self.resources.curseforge.project() else {
            return false;
        };
        self.resources.source() == ResourceSource::CurseForge
            && project.id == id
            && self.curseforge_release().is_some_and(|file| {
                (self.resources.kind != ResourceKind::Pack
                    || self.curseforge_pack_download(file.id).is_none())
                    && self.curseforge_issue(project, file, cx).is_none()
            })
    }

    pub(super) fn install_curseforge_selection(&mut self, cx: &mut Context<Self>) {
        if self.resources.kind == ResourceKind::Pack {
            self.submit_curseforge_pack(cx);
        } else {
            self.submit_curseforge_resource(cx);
        }
    }

    pub(super) fn curseforge_release(&self) -> Option<&Arc<Release>> {
        let id = self.resources.release.as_deref()?;
        self.resources.curseforge.release(id)
    }

    fn submit_curseforge_pack(&mut self, cx: &mut Context<Self>) {
        let state = &self.resources.curseforge;
        let (Ok(Some(client)), Some(project), Some(search), Some(file)) = (
            &state.client,
            state.project(),
            &state.key,
            self.curseforge_release(),
        ) else {
            return;
        };
        if !project.downloadable() || !file.usable() {
            return;
        }
        let title = project.name.clone();
        let request = curseforge::PackRequest {
            isolation: self.isolation,
            #[cfg(not(target_os = "android"))]
            java: self.java.clone(),
            client: client.clone(),
            project: project.id,
            title,
            release: file.clone(),
            game: search.game.clone(),
            loader: search.loader.filter(|_| search.game.is_some()),
        };
        cx.emit(super::ResourcesEvent::Install(Box::new(
            super::Install::CurseForgePack(request),
        )));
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
        let kind = project_type(self.resources.kind);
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
        if super::install::installed_content(target, kind, &project, world) {
            return Err(InstallIssue::ProjectInstalled);
        }
        Ok((target, world))
    }

    fn submit_curseforge_resource(&mut self, cx: &mut Context<Self>) {
        let state = &self.resources.curseforge;
        let (Ok(Some(client)), Some(project), Some(file)) =
            (&state.client, state.project(), self.curseforge_release())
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
        let destination = match project_type(kind) {
            ProjectType::Mod => ResourceTarget::Mod {
                loader: target.loader,
                installed: target
                    .mods
                    .iter()
                    .map(|item| InstalledMod {
                        record: item.record.clone(),
                        enabled: item.enabled,
                    })
                    .collect(),
            },
            ProjectType::Content(kind) => {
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
        let request = curseforge::ResourceRequest {
            client: client.clone(),
            target: destination,
            directory,
            project: project.id,
            title: project.name.clone(),
            game: target.version.clone(),
            release: file.clone(),
        };
        cx.emit(super::ResourcesEvent::Install(Box::new(
            super::Install::CurseForgeResource(target_id, request, origin),
        )));
    }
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

pub(super) fn shader_requirement(file: &Release) -> String {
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
