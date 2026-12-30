use std::{sync::Arc, time::Instant};

use gpui_kit::{
    AnyElement, App, Context, Div, IntoElement, ParentElement as _, Styled as _, Window, div,
};

use crate::{
    design_system::{Button, ButtonVariant, ControlSize, StatusTone, status, tokens::*},
    minecraft::{
        modrinth::{self, ContentKind, ProjectType},
        pack_games,
    },
};

use super::{
    super::{
        model::{Instance, WorldSave},
        widgets::{column, empty, row},
    },
    ResourceKind, ResourceRow, ResourceSource, ResourcesView, SEARCH_DEBOUNCE, SearchAction, Sort,
    install::InstallIssue,
    project_icon,
};

use bamboo_ui_resources::modrinth_browser::*;
use bamboo_ui_widgets::feedback::failure;

impl ResourcesView {
    fn load_modrinth_game_versions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.resources.remote.requested_game_versions
            || !self.resources.remote.game_versions.names.is_empty()
        {
            return;
        }
        self.resources.remote.requested_game_versions = true;
        cx.spawn_in(window, async move |view, cx| {
            let versions = cx
                .background_executor()
                .spawn(async { modrinth::game_versions() })
                .await;
            let _ = view.update_in(cx, |view, window, cx| {
                match versions {
                    Ok(versions) => {
                        view.resources.remote.game_versions = versions;
                        if view.resources.source() == ResourceSource::Modrinth
                            && view.resources.kind != ResourceKind::Pack
                        {
                            view.resources.refresh_options(&view.library, window, cx);
                        }
                    }
                    Err(_) => {
                        view.resources.remote.requested_game_versions = false;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn load_pack_games(&mut self, retry: bool, window: &mut Window, cx: &mut Context<Self>) {
        let loader = self.resources.search_loader(&self.library, cx);
        let entry = self.resources.remote.pack_games.entry(loader).or_default();
        if matches!(entry.status, Remote::Loading)
            || (!retry
                && entry
                    .requested_at
                    .is_some_and(|at| at.elapsed() < pack_games::REFRESH_INTERVAL))
        {
            return;
        }
        entry.requested_at = Some(Instant::now());
        entry.status = Remote::Loading;
        let scope = pack_games::Scope {
            source: pack_games::Source::Modrinth,
            loader,
        };
        cx.spawn_in(window, async move |view, cx| {
            let cached = cx
                .background_executor()
                .spawn(async move { scope.read() })
                .await;
            if !cached.is_empty() {
                let games = cached.supported().map(str::to_owned).collect();
                let _ = view.update_in(cx, |view, window, cx| {
                    view.resources
                        .remote
                        .pack_games
                        .entry(loader)
                        .or_default()
                        .games = games;
                    view.sync_pack_game_options(ResourceSource::Modrinth, loader, window, cx);
                });
            }
            let result = cx
                .background_executor()
                .spawn(async move {
                    let catalog = modrinth::game_versions()?;
                    let checked_at = pack_games::now();
                    let pending = cached.pending(&catalog.names, checked_at);
                    let available =
                        modrinth::pack_game_versions(loader, &pending, cached.is_empty())?;
                    let checked: Vec<_> = pending
                        .into_iter()
                        .map(|game| {
                            let found = available.contains(&game);
                            (game, found)
                        })
                        .collect();
                    let index = scope.commit(cached, &checked, checked_at);
                    Ok::<_, anyhow::Error>((catalog, index))
                })
                .await;
            let _ = view.update_in(cx, |view, window, cx| {
                let remote = &mut view.resources.remote;
                let entry = remote.pack_games.entry(loader).or_default();
                entry.status = match result {
                    Ok((catalog, index)) => {
                        remote.game_versions = catalog;
                        entry.games = index.supported().map(str::to_owned).collect();
                        Remote::Ready(())
                    }
                    Err(error) => Remote::Failed(format!("{error:#}")),
                };
                view.sync_pack_game_options(ResourceSource::Modrinth, loader, window, cx);
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn pack_game_retry(&self, cx: &Context<Self>) -> Option<AnyElement> {
        // A failed search already explains the outage and offers one retry for both requests.
        if self.resources.kind != ResourceKind::Pack
            || matches!(self.resources.remote.results, Remote::Failed(_))
        {
            return None;
        }
        let loader = self.resources.search_loader(&self.library, cx);
        let entry = self.resources.remote.pack_games.get(&loader);
        if entry.is_some_and(|entry| !entry.games.is_empty()) {
            return None;
        }
        match entry.map(|entry| &entry.status) {
            Some(Remote::Failed(_)) => Some(
                row()
                    .child(status(tr!("读取整合包版本失败"), StatusTone::Danger, cx))
                    .child(
                        Button::new("retry-pack-games", tr!("重试"))
                            .tile()
                            .size(ControlSize::Small)
                            .variant(ButtonVariant::Outline)
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.load_pack_games(true, window, cx)
                            })),
                    )
                    .into_any_element(),
            ),
            _ => None,
        }
    }

    pub(super) fn refresh_modrinth_search(
        &mut self,
        action: SearchAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(kind) = self.resources.kind.modrinth() else {
            return;
        };
        if kind == ProjectType::Pack {
            let loader = self.resources.search_loader(&self.library, cx);
            let games = self.resources.remote.pack_games.get(&loader);
            let failed = games.is_some_and(|entry| matches!(entry.status, Remote::Failed(_)));
            self.load_pack_games(action == SearchAction::Retry && failed, window, cx);
        } else {
            self.load_modrinth_game_versions(window, cx);
        }
        let browser = &self.resources;
        let game = browser.search_game(&self.library, cx);
        let sort = match browser.sort.read(cx).selected_value() {
            Some(Sort::Downloads) => "downloads",
            Some(Sort::Newest) => "newest",
            Some(Sort::Updated) => "updated",
            _ => "relevance",
        };
        let search = modrinth::Search {
            kind,
            query: browser.query.read(cx).value().trim().to_owned(),
            category: browser
                .category
                .read(cx)
                .selected_value()
                .copied()
                .flatten(),
            loader: browser.search_loader(&self.library, cx),
            game,
            sort,
            offset: browser.offset,
        };
        let state = &self.resources.remote;
        if action != SearchAction::Retry && state.key.as_ref() == Some(&search) {
            cx.notify();
            return;
        }
        self.dismiss_detail();
        let state = &mut self.resources.remote;
        state.release_icons(cx);
        self.resources.results_shown = None;
        state.key = Some(search.clone());
        state.results = Remote::Loading;
        state.project = None;
        state.versions = Remote::Idle;
        state.versions_task = None;
        self.resources.release = None;
        state.search_task = Some(cx.spawn_in(window, async move |view, cx| {
            let executor = cx.background_executor();
            if action == SearchAction::Type {
                executor.timer(SEARCH_DEBOUNCE).await;
            }
            let requested = search.clone();
            let result = executor
                .spawn(async move { modrinth::search(&requested) })
                .await;
            let _ = view.update_in(cx, |view, _, cx| {
                if view.resources.source() != super::ResourceSource::Modrinth
                    || view.resources.kind.modrinth() != Some(search.kind)
                    || view.resources.remote.key.as_ref() != Some(&search)
                {
                    return;
                }
                let count = result.as_ref().map_or(0, |page| page.hits.len());
                view.resources.show_results(count, action);
                view.resources.remote.results = match result {
                    Ok(page) => Remote::Ready(page),
                    Err(error) => Remote::Failed(format!("{error:#}")),
                };
                cx.notify();
            });
        }));
        self.resources.reset_result_rows(0);
        cx.notify();
    }

    pub(super) fn select_modrinth_project(
        &mut self,
        project: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = &mut self.resources.remote;
        let Some(search) = state.key.clone() else {
            return;
        };
        state.project = Some(project.clone());
        state.versions = Remote::Loading;
        self.resources.release = None;
        state.versions_task = Some(cx.spawn_in(window, async move |view, cx| {
            let requested = project.clone();
            let game = search.game.clone();
            let loader = search.loader;
            let versions = cx
                .background_executor()
                .spawn(async move {
                    modrinth::versions(search.kind, &requested, game.as_deref(), loader)
                })
                .await;
            let _ = view.update_in(cx, |view, _, cx| {
                let state = &view.resources.remote;
                if view.resources.source() != super::ResourceSource::Modrinth
                    || view.resources.kind.modrinth() != Some(search.kind)
                    || state.key.as_ref() != Some(&search)
                    || state.project.as_deref() != Some(&project)
                {
                    return;
                }
                view.resources.remote.versions = match versions {
                    Ok(mut versions) => {
                        if let Some(target) = view
                            .resources
                            .target(&view.library, cx)
                            .filter(|_| search.kind != ProjectType::Pack)
                        {
                            versions.sort_by_key(|version| match search.kind {
                                ProjectType::Mod => {
                                    !version.compatible(&target.version, target.loader)
                                }
                                ProjectType::Content(kind) => {
                                    !version.supports_content(kind, &target.version)
                                }
                                ProjectType::Pack => false,
                            });
                        }
                        view.resources.release = versions.first().map(|version| version.id.clone());
                        Remote::Ready(versions)
                    }
                    Err(error) => Remote::Failed(format!("{error:#}")),
                };
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(super) fn modrinth_results(
        &self,
        layout: super::stage::ListLayout,
        cx: &Context<Self>,
    ) -> (Option<super::ResourcePager>, Div) {
        let resource = self.resources.kind;
        let label = resource.label();
        let state = &self.resources.remote;
        let list = column().gap(SPACE_S2);
        let page = match &state.results {
            Remote::Idle | Remote::Loading => {
                return (
                    None,
                    layout.loading(tr!("正在搜索 Modrinth…"), modrinth::PAGE_SIZE, cx),
                );
            }
            Remote::Failed(error) => {
                return (
                    None,
                    failure(
                        "modrinth-search-error",
                        tr!("Modrinth 搜索失败"),
                        error,
                        self.compact,
                        cx,
                    )
                    .child(
                        Button::new("retry-modrinth-search", tr!("重试"))
                            .tile()
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.refresh_modrinth_search(SearchAction::Retry, window, cx)
                            })),
                    ),
                );
            }
            Remote::Ready(page) => page,
        };
        if page.hits.is_empty() {
            return (
                None,
                list.child(empty(
                    tr_format!("没有匹配的{label}。请调整搜索或筛选。", label = label),
                    cx,
                )),
            );
        }
        let header = super::ResourcePager {
            total: page.total_hits,
            page_size: modrinth::PAGE_SIZE,
            hint: None,
        };
        let owner = cx.weak_entity();
        let list = self.resource_results_list(
            "resource-results",
            tr_format!("{label}列表", label = label),
            move |index, _, cx| {
                let row = owner.upgrade().and_then(|view| {
                    let view = view.read(cx);
                    let state = &view.resources.remote;
                    let Remote::Ready(page) = &state.results else {
                        return None;
                    };
                    let project = page.hits.get(index)?;
                    let id = project.project_id.clone();
                    let owner = owner.clone();
                    let game = super::stage::latest_game(
                        project.game_versions.iter().map(String::as_str),
                        state.key.as_ref().and_then(|s| s.game.as_deref()),
                    );
                    let loader = state.key.as_ref().and_then(|s| s.loader).or_else(|| {
                        super::Loader::ALL.into_iter().find(|loader| {
                            project
                                .display_categories
                                .iter()
                                .any(|tag| loader.label().eq_ignore_ascii_case(tag))
                        })
                    });

                    Some(super::stage::result_row(
                        ResourceRow {
                            id: &project.project_id,
                            title: &project.title,
                            summary: &project.description,
                            source: "Modrinth",
                            icon: project_icon(&project.slug),
                            remote_icon: project.icon_url.as_deref(),
                        },
                        view.stage_row_state(
                            layout,
                            &id,
                            project.downloads,
                            (game, loader.map(super::Loader::label)),
                            cx,
                        ),
                        cx,
                        owner,
                        super::actions::Project::Modrinth(id),
                    ))
                });
                row.map_or_else(|| div().into_any_element(), IntoElement::into_any_element)
            },
        );
        (Some(header), list)
    }

    pub(super) fn modrinth_issue(
        &self,
        kind: ProjectType,
        version: &modrinth::Version,
        cx: &App,
    ) -> Option<InstallIssue> {
        match kind {
            ProjectType::Mod => self.mod_target(version, cx).err(),
            ProjectType::Pack => None,
            ProjectType::Content(kind) => self.content_target(kind, version, cx).err(),
        }
    }

    pub(super) fn can_install_modrinth(&self, id: &str, cx: &App) -> bool {
        let Some(kind) = self.resources.kind.modrinth() else {
            return false;
        };
        self.resources.source() == ResourceSource::Modrinth
            && self
                .resources
                .remote
                .project()
                .is_some_and(|p| p.project_id == id)
            && self.picked_modrinth_version().is_some_and(|version| {
                version.download_file(kind).is_some()
                    && (kind != ProjectType::Pack || self.pack_download(&version.id).is_none())
                    && self.modrinth_issue(kind, version, cx).is_none()
            })
    }

    pub(super) fn install_modrinth_selection(&mut self, cx: &mut Context<Self>) {
        match self.resources.kind.modrinth() {
            Some(ProjectType::Mod) => self.submit_modrinth_install(cx),
            Some(ProjectType::Pack) => self.submit_modrinth_pack(cx),
            Some(ProjectType::Content(kind)) => self.submit_modrinth_content(kind, cx),
            None => {}
        }
    }

    pub(super) fn picked_modrinth_version(&self) -> Option<&Arc<modrinth::Version>> {
        let id = self.resources.release.as_deref()?;
        self.resources.remote.release(id)
    }

    fn mod_target(&self, version: &modrinth::Version, cx: &App) -> Result<&Instance, InstallIssue> {
        let target = self.resource_install_target(cx)?;
        if modrinth::loader_code(target.loader).is_none() {
            return Err(InstallIssue::ModLoader);
        }
        if !version.compatible(&target.version, target.loader) {
            return Err(InstallIssue::Incompatible(format!(
                "Minecraft {} - {}",
                target.version,
                target.loader.label()
            )));
        }
        if target
            .mods
            .iter()
            .any(|item| item.record.project_id == version.project_id)
        {
            return Err(InstallIssue::ProjectInstalled);
        }
        Ok(target)
    }

    fn content_target(
        &self,
        kind: ContentKind,
        version: &modrinth::Version,
        cx: &App,
    ) -> Result<(&Instance, Option<&WorldSave>), InstallIssue> {
        let target = self.resource_install_target(cx)?;
        let world = self.resource_install_world(kind, target, cx)?;
        if !version.supports_content(kind, &target.version) {
            return Err(InstallIssue::Incompatible(format!(
                "Minecraft {}",
                target.version
            )));
        }
        if super::install::installed_content(target, kind, &version.project_id, world) {
            return Err(InstallIssue::ProjectInstalled);
        }
        Ok((target, world))
    }

    fn submit_modrinth_content(&mut self, kind: ContentKind, cx: &mut Context<Self>) {
        let (Some(project), Some(version)) = (
            self.resources.remote.project(),
            self.picked_modrinth_version(),
        ) else {
            return;
        };
        let Ok((target, world)) = self.content_target(kind, version, cx) else {
            return;
        };
        let (Some(directory), Some(_)) = (
            target.content_directory().map(std::path::Path::to_owned),
            version.download_file(ProjectType::Content(kind)),
        ) else {
            return;
        };
        let target_id = target.id;
        let origin = self.resource_return_route(target_id);
        let cached_file = if kind == ContentKind::DataPack && world.is_some() {
            super::install::cached_data_pack(target, &directory, &version.project_id, &version.id)
        } else {
            None
        };
        let request = modrinth::ContentRequest {
            directory,
            kind,
            world: world.map(|world| world.record.folder.clone()),
            cached_file,
            game: target.version.clone(),
            title: project.title.clone(),
            version: version.clone(),
        };
        cx.emit(super::ResourcesEvent::Install(Box::new(
            super::Install::Content(target_id, request, origin),
        )));
    }

    fn submit_modrinth_install(&mut self, cx: &mut Context<Self>) {
        let (Some(project), Some(version)) = (
            self.resources.remote.project(),
            self.picked_modrinth_version(),
        ) else {
            return;
        };
        let Ok(target) = self.mod_target(version, cx) else {
            return;
        };
        let Some(directory) = target.content_directory().map(std::path::Path::to_owned) else {
            return;
        };
        let Some(_) = version.main_file() else {
            return;
        };
        let target_id = target.id;
        let origin = self.resource_return_route(target_id);
        let request = modrinth::InstallRequest {
            title: project.title.clone(),
            directory,
            game: target.version.clone(),
            loader: target.loader,
            version: version.clone(),
            installed: target
                .mods
                .iter()
                .map(|item| modrinth::InstalledMod {
                    record: item.record.clone(),
                    enabled: item.enabled,
                })
                .collect(),
        };
        cx.emit(super::ResourcesEvent::Install(Box::new(
            super::Install::Mod(target_id, request, origin),
        )));
    }

    fn submit_modrinth_pack(&mut self, cx: &mut Context<Self>) {
        let (Some(project), Some(version)) = (
            self.resources.remote.project(),
            self.picked_modrinth_version(),
        ) else {
            return;
        };
        let Some(_) = version.download_file(ProjectType::Pack) else {
            return;
        };
        let request = modrinth::PackRequest {
            isolation: self.isolation,
            #[cfg(not(target_os = "android"))]
            java: self.java.clone(),
            title: project.title.clone(),
            icon_url: project.icon_url.clone(),
            version: version.clone(),
        };
        cx.emit(super::ResourcesEvent::Install(Box::new(
            super::Install::Pack(request),
        )));
    }
}
