use std::{sync::Arc, time::Instant};

use gpui_kit::{
    AnyElement, App, Context, Div, IntoElement, ParentElement as _, Styled as _, Window, div,
};

use crate::{
    design_system::{Button, ButtonVariant, Choice, ControlSize, StatusTone, status, tokens::*},
    minecraft::{
        modrinth::{self, ContentKind, ProjectType},
        pack_games,
    },
};

use super::{
    super::{
        model::{Instance, WorldSave},
        widgets::{column, empty, muted, row},
    },
    AppShell, ResourceKind, ResourceRow, ResourceSource, SEARCH_DEBOUNCE, SearchAction, Sort,
    install::InstallIssue,
    project_icon,
};

use bamboo_ui_resources::modrinth_browser::*;

impl AppShell {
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
        if self.resources.kind != ResourceKind::Pack {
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
            self.load_pack_games(false, window, cx);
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
            offset: browser.remote.offset,
        };
        let state = &mut self.resources.remote;
        if action != SearchAction::Retry && state.key.as_ref() == Some(&search) {
            cx.notify();
            return;
        }
        state.release_icons(cx);
        self.resources.results_shown = None;
        state.key = Some(search.clone());
        state.results = Remote::Loading;
        state.project = None;
        state.versions = Remote::Idle;
        state.versions_task = None;
        self.resources.release.update(cx, |field, cx| {
            field.set_items(Vec::new(), window, cx);
            field.set_selected_value(&None, window, cx);
        });
        state.search_task = Some(cx.spawn_in(window, async move |view, cx| {
            let executor = cx.background_executor();
            if action == SearchAction::Type {
                executor.timer(SEARCH_DEBOUNCE).await;
            }
            let requested = search.clone();
            let result = executor
                .spawn(async move { modrinth::search(&requested) })
                .await;
            let _ = view.update_in(cx, |view, window, cx| {
                if view.resources.source() != super::ResourceSource::Modrinth
                    || view.resources.kind.modrinth() != Some(search.kind)
                    || view.resources.remote.key.as_ref() != Some(&search)
                {
                    return;
                }
                let first = result
                    .as_ref()
                    .ok()
                    .and_then(|page| page.hits.first())
                    .map(|project| project.project_id.clone());
                view.resources
                    .reset_result_rows(result.as_ref().map_or(0, |page| page.hits.len()));
                view.resources.remote.results = match result {
                    Ok(page) => Remote::Ready(page),
                    Err(error) => Remote::Failed(format!("{error:#}")),
                };
                view.resources.results_shown = first.as_ref().map(|_| Instant::now());
                if !view.compact_resources(window)
                    && let Some(first) = first
                {
                    view.select_modrinth_project(first, false, window, cx);
                }
                cx.notify();
            });
        }));
        self.resources.reset_result_rows(0);
        cx.notify();
    }

    pub(super) fn select_modrinth_project(
        &mut self,
        project: String,
        retry: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = &mut self.resources.remote;
        if !retry && state.project.as_deref() == Some(&project) {
            state.project = None;
            state.versions_task = None;
            self.resources.wheel.set(None);
            cx.notify();
            return;
        }
        let Some(search) = state.key.clone() else {
            return;
        };
        state.project = Some(project.clone());
        state.versions = Remote::Loading;
        self.resources.picker = Default::default();
        self.resources.release.update(cx, |field, cx| {
            field.set_items(Vec::new(), window, cx);
            field.set_selected_value(&None, window, cx);
        });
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
            let _ = view.update_in(cx, |view, window, cx| {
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
                        let selected = versions.first().map(|version| version.id.clone());
                        view.resources.release.update(cx, |field, cx| {
                            field.set_items(
                                versions
                                    .iter()
                                    .map(|version| {
                                        Choice::new(
                                            Some(version.id.clone()),
                                            version.version_number.clone(),
                                        )
                                    })
                                    .collect(),
                                window,
                                cx,
                            );
                            field.set_selected_value(&selected, window, cx);
                        });
                        Remote::Ready(versions)
                    }
                    Err(error) => Remote::Failed(format!("{error:#}")),
                };
                view.finish_quick_install(window, cx);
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
                    super::skeleton::results(tr!("正在搜索 Modrinth…"), cx),
                );
            }
            Remote::Failed(error) => {
                return (
                    None,
                    list.items_start()
                        .child(status(tr!("Modrinth 搜索失败"), StatusTone::Danger, cx))
                        .child(TEXT_CAPTION.apply(muted(error.clone(), cx)))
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
            offset: state.offset,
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
                    let selected = state.project.as_deref() == Some(id.as_str());
                    Some(super::stage::result_row(
                        ResourceRow {
                            id: &project.project_id,
                            title: &project.title,
                            summary: &project.description,
                            source: "Modrinth",
                            icon: project_icon(&project.slug),
                            remote_icon: project.icon_url.as_deref(),
                            selected,
                        },
                        view.stage_row_state(
                            layout,
                            &id,
                            project.downloads,
                            selected,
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
            && self.picked_modrinth_version(cx).is_some_and(|version| {
                version.download_file(kind).is_some()
                    && (kind != ProjectType::Pack || self.pack_download(&version.id).is_none())
                    && self.modrinth_issue(kind, version, cx).is_none()
            })
    }

    pub(super) fn install_modrinth_selection(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.resources.kind.modrinth() {
            Some(ProjectType::Mod) => self.confirm_modrinth_install(window, cx),
            Some(ProjectType::Pack) => self.confirm_modrinth_pack(window, cx),
            Some(ProjectType::Content(kind)) => self.confirm_modrinth_content(kind, window, cx),
            None => {}
        }
    }

    pub(super) fn picked_modrinth_version(&self, cx: &App) -> Option<&Arc<modrinth::Version>> {
        let id = self
            .resources
            .release
            .read(cx)
            .selected_value()
            .and_then(Option::as_deref)?;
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
        if target.assets.iter().any(|item| {
            item.record.kind == kind
                && item.record.world.as_deref() == world.map(|world| world.record.folder.as_str())
                && item
                    .record
                    .release
                    .as_ref()
                    .is_some_and(|release| release.project_id == version.project_id)
        }) {
            return Err(InstallIssue::ProjectInstalled);
        }
        Ok((target, world))
    }

    fn confirm_modrinth_content(
        &mut self,
        kind: ContentKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(project), Some(version)) = (
            self.resources.remote.project(),
            self.picked_modrinth_version(cx),
        ) else {
            return;
        };
        let Ok((target, world)) = self.content_target(kind, version, cx) else {
            return;
        };
        let (Some(directory), Some(file)) = (
            target.content_directory().map(std::path::Path::to_owned),
            version.download_file(ProjectType::Content(kind)),
        ) else {
            return;
        };
        let target_id = target.id;
        let origin = self.resource_return_route(target_id);
        let description = tr_format!("将「{}」添加到「{}」", project.title, target.name);
        let mut lines = vec![
            format!("Minecraft {}", target.version),
            format!("{} - {}", version.version_number, file.filename),
        ];
        if let Some(world) = world {
            lines.push(tr_format!("目标存档 - {}", world.record.name));
        } else if kind == ContentKind::DataPack {
            lines.push(tr!("保存到实例的 datapacks 文件夹，可在游戏中手动导入。").into());
        }
        if kind == ContentKind::Shader {
            lines.push(tr_format!(
                "所需光影加载器 - {}",
                shader_requirement(version)
            ));
            lines.push(shader_hint(version).into());
        }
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
        self.confirm(
            if kind == ContentKind::DataPack && world.is_none() {
                tr!("下载到实例")
            } else {
                ResourceKind::from(kind).install_action()
            },
            description,
            lines,
            if kind == ContentKind::DataPack && world.is_none() {
                tr!("下载")
            } else {
                tr!("安装")
            },
            ButtonVariant::Primary,
            window,
            cx,
            move |view, window, cx| view.install_content(target_id, request, origin, window, cx),
        );
    }

    fn confirm_modrinth_install(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(project), Some(version)) = (
            self.resources.remote.project(),
            self.picked_modrinth_version(cx),
        ) else {
            return;
        };
        let Ok(target) = self.mod_target(version, cx) else {
            return;
        };
        let Some(directory) = target.content_directory().map(std::path::Path::to_owned) else {
            return;
        };
        let Some(file) = version.main_file() else {
            return;
        };
        let target_id = target.id;
        let origin = self.resource_return_route(target_id);
        let description = tr_format!("将「{}」安装到「{}」", project.title, target.name);
        let mut lines = vec![
            format!("Minecraft {} - {}", target.version, target.loader.label()),
            format!("{} - {}", version.version_number, file.filename),
        ];
        if version.required_count() > 0 {
            lines.push(tr!("安装时同时解析并下载必需依赖。").into());
        }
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
        self.confirm(
            tr!("安装模组"),
            description,
            lines,
            tr!("安装"),
            ButtonVariant::Primary,
            window,
            cx,
            move |view, window, cx| view.install_mod(target_id, request, origin, window, cx),
        );
    }

    fn confirm_modrinth_pack(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(project), Some(version)) = (
            self.resources.remote.project(),
            self.picked_modrinth_version(cx),
        ) else {
            return;
        };
        let Some(file) = version.download_file(ProjectType::Pack) else {
            return;
        };
        if let Some(id) = self.pack_download(&version.id) {
            self.open_download(id, window, cx);
            return;
        }
        let description = tr_format!("将「{}」安装为新实例", project.title);
        let lines = vec![
            format!("{} - {}", version.version_number, file.filename),
            tr!("按整合包清单安装游戏、加载器和客户端必需文件。").into(),
            tr!("可选文件默认跳过。").into(),
        ];
        #[cfg(target_os = "android")]
        let lines = lines
            .into_iter()
            .chain(version.android_pack_notes())
            .collect();
        let request = modrinth::PackRequest {
            isolation: self.game_settings.saved.isolation,
            #[cfg(not(target_os = "android"))]
            java: self.game_settings.saved.game.java.clone(),
            title: project.title.clone(),
            icon_url: project.icon_url.clone(),
            version: version.clone(),
        };
        self.confirm(
            tr!("安装整合包"),
            description,
            lines,
            tr!("开始安装"),
            ButtonVariant::Primary,
            window,
            cx,
            move |view, window, cx| view.install_pack(request, window, cx),
        );
    }
}
