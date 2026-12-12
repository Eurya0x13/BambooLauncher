use std::{cell::RefCell, collections::HashMap, sync::Arc, time::Instant};

use gpui_kit::{
    AnyElement, App, Context, Div, IntoElement, ParentElement as _, Stateful, Styled as _, Task,
    Window, div,
};

use crate::{
    design_system::{
        Button, ButtonState, ButtonVariant, Choice, ControlSize, StatusTone, loading_indicator,
        palette, scrollable, select_field_on, status, tokens::*,
    },
    minecraft::{
        modrinth::{self, ContentKind, PackDirectory, ProjectType},
        pack_games,
    },
};

use super::{
    super::{
        assets::{ModrinthIcon, resource_mark},
        model::{Instance, WorldSave},
        page_scaffold::{PageActivity, PageScaffold},
        widgets::{column, empty, field_row, labels, muted, reset_scroll, row},
    },
    AppShell, Loader, ResourceKind, ResourceRow, ResourceSource, SEARCH_DEBOUNCE, SearchAction,
    Sort,
    install::InstallIssue,
    project_icon,
};

const MOD_CATEGORIES: &[(&str, &str)] = &[
    ("adventure", "冒险"),
    ("decoration", "装饰"),
    ("equipment", "装备"),
    ("food", "食物"),
    ("game-mechanics", "游戏机制"),
    ("library", "前置库"),
    ("magic", "魔法"),
    ("mobs", "生物"),
    ("optimization", "优化"),
    ("storage", "存储"),
    ("technology", "科技"),
    ("transportation", "交通"),
    ("utility", "实用工具"),
    ("worldgen", "世界生成"),
    ("management", "管理"),
    ("social", "联机"),
    ("economy", "经济"),
    ("minigame", "小游戏"),
    ("cursed", "整活"),
];

const PACK_CATEGORIES: &[(&str, &str)] = &[
    ("adventure", "冒险"),
    ("challenging", "挑战"),
    ("combat", "战斗"),
    ("kitchen-sink", "综合"),
    ("lightweight", "轻量"),
    ("magic", "魔法"),
    ("multiplayer", "多人"),
    ("optimization", "优化"),
    ("quests", "任务"),
    ("technology", "科技"),
];

const TEXTURE_CATEGORIES: &[(&str, &str)] = &[
    ("8x-", "8× 及以下"),
    ("16x", "16×"),
    ("32x", "32×"),
    ("48x", "48×"),
    ("64x", "64×"),
    ("128x", "128×"),
    ("256x", "256×"),
    ("512x+", "512× 及以上"),
    ("vanilla-like", "原版风格"),
    ("realistic", "写实"),
    ("simplistic", "简约"),
    ("themed", "主题"),
    ("blocks", "方块"),
    ("items", "物品"),
    ("entities", "实体"),
    ("equipment", "装备"),
    ("environment", "环境"),
    ("decoration", "装饰"),
    ("gui", "界面"),
    ("fonts", "字体"),
    ("locale", "本地化"),
    ("audio", "音效"),
    ("models", "模型"),
    ("combat", "战斗"),
    ("modded", "模组支持"),
    ("core-shaders", "核心光影"),
    ("tweaks", "微调"),
    ("utility", "实用工具"),
    ("cursed", "整活"),
];

const SHADER_CATEGORIES: &[(&str, &str)] = &[
    ("potato", "极低配置"),
    ("low", "低配置"),
    ("medium", "中等配置"),
    ("high", "高配置"),
    ("vanilla-like", "原版风格"),
    ("realistic", "写实"),
    ("semi-realistic", "半写实"),
    ("cartoon", "卡通"),
    ("fantasy", "奇幻"),
    ("atmosphere", "大气"),
    ("bloom", "泛光"),
    ("colored-lighting", "彩色光照"),
    ("foliage", "植被"),
    ("path-tracing", "路径追踪"),
    ("pbr", "物理材质"),
    ("reflections", "反射"),
    ("shadows", "阴影"),
    ("screenshot", "截图"),
    ("cursed", "整活"),
];

pub(super) fn categories(kind: ProjectType) -> &'static [(&'static str, &'static str)] {
    match kind {
        ProjectType::Pack => PACK_CATEGORIES,
        ProjectType::Mod => MOD_CATEGORIES,
        ProjectType::Content(ContentKind::ResourcePack) => TEXTURE_CATEGORIES,
        ProjectType::Content(ContentKind::Shader) => SHADER_CATEGORIES,
        ProjectType::Content(ContentKind::DataPack) => MOD_CATEGORIES,
    }
}

#[derive(Default)]
pub(super) enum Remote<T> {
    #[default]
    Idle,
    Loading,
    Ready(T),
    Failed(String),
}

#[derive(Default)]
pub(super) struct ModrinthBrowser {
    pub(super) offset: usize,
    pub(super) game_versions: modrinth::GameVersions,
    requested_game_versions: bool,
    version_labels: RefCell<Option<(String, modrinth::SupportedGameVersions)>>,
    pack_games: HashMap<Option<Loader>, PackGameOptions>,
    key: Option<modrinth::Search<'static>>,
    results: Remote<modrinth::Page>,
    search_task: Option<Task<()>>,
    project: Option<String>,
    versions: Remote<Vec<Arc<modrinth::Version>>>,
    versions_task: Option<Task<()>>,
    expanded_versions: Option<String>,
}

#[derive(Default)]
struct PackGameOptions {
    games: Vec<String>,
    status: Remote<()>,
    requested_at: Option<Instant>,
}

impl ModrinthBrowser {
    pub(super) fn clear(&mut self, cx: &mut App) {
        self.release_icons(cx);
        *self = Self {
            game_versions: std::mem::take(&mut self.game_versions),
            requested_game_versions: self.requested_game_versions,
            pack_games: std::mem::take(&mut self.pack_games),
            ..Self::default()
        };
    }

    pub(super) fn pack_game_options(&self, loader: Option<Loader>) -> &[String] {
        self.pack_games
            .get(&loader)
            .map_or(&[], |entry| entry.games.as_slice())
    }

    fn release_icons(&self, cx: &mut App) {
        if let Some(page) = self.page() {
            for url in page.hits.iter().filter_map(|hit| hit.icon_url.as_ref()) {
                ModrinthIcon::release(url, cx);
            }
        }
    }

    fn page(&self) -> Option<&modrinth::Page> {
        match &self.results {
            Remote::Ready(page) => Some(page),
            _ => None,
        }
    }

    fn project(&self) -> Option<&modrinth::Project> {
        let id = self.project.as_deref()?;
        self.page()?
            .hits
            .iter()
            .find(|project| project.project_id == id)
    }

    fn release(&self, id: &str) -> Option<&Arc<modrinth::Version>> {
        match &self.versions {
            Remote::Ready(versions) => versions.iter().find(|version| version.id == id),
            _ => None,
        }
    }
}

fn project_labels(project: &modrinth::Project, kind: ProjectType) -> Vec<&'static str> {
    project
        .display_categories
        .iter()
        .filter_map(|name| {
            categories(kind)
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, label)| tr!(label))
        })
        .collect()
}

pub(super) fn version_tokens(labels: Vec<String>) -> Div {
    let len = labels.len();
    div()
        .flex()
        .flex_wrap()
        .max_w_full()
        .min_w_0()
        .gap(SPACE_S1)
        .children(labels.into_iter().enumerate().map(|(index, mut label)| {
            if index + 1 < len {
                label.push('、');
            }
            div().whitespace_nowrap().child(label)
        }))
}

fn shader_requirement(version: &modrinth::Version) -> String {
    if version.loaders.is_empty() {
        tr!("此版本未标注").into()
    } else {
        version
            .loaders
            .iter()
            .map(|name| modrinth::shader_loader_name(name))
            .collect::<Vec<_>>()
            .join(tr!(" 或 "))
    }
}

fn shader_hint(version: &modrinth::Version) -> &'static str {
    if ContentKind::Shader.directory(&version.loaders) == PackDirectory::ResourcePacks {
        tr!("按所选版本的要求配置后，在游戏的「资源包」设置中启用。")
    } else {
        tr!("启用前请确认目标实例已配置兼容的光影加载器。")
    }
}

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
                        view.resources.remote.version_labels.get_mut().take();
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
                        remote.version_labels.get_mut().take();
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

    pub(super) fn pack_game_feedback(
        &self,
        page: &mut PageScaffold,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        if self.resources.kind != ResourceKind::Pack {
            return None;
        }
        let loader = self.resources.search_loader(&self.library, cx);
        let entry = self.resources.remote.pack_games.get(&loader);
        if entry.is_some_and(|entry| !entry.games.is_empty()) {
            return None;
        }
        match entry.map(|entry| &entry.status) {
            Some(Remote::Ready(())) => None,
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
            Some(Remote::Loading) => {
                page.add_activity(PageActivity::new(
                    "pack-games-loading",
                    tr!("正在读取整合包支持的版本…"),
                ));
                None
            }
            Some(Remote::Idle) | None => None,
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
        self.resources.detail_changed = None;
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
                if let Some(first) = first {
                    view.select_modrinth_project(first, false, window, cx);
                }
                cx.notify();
            });
        }));
        self.resources.reset_result_rows(0);
        cx.notify();
    }

    fn select_modrinth_project(
        &mut self,
        project: String,
        retry: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = &mut self.resources.remote;
        if !retry && state.project.as_deref() == Some(&project) {
            return;
        }
        let Some(search) = state.key.clone() else {
            return;
        };
        self.resources.detail_changed = (state.project.is_some() && !retry).then(Instant::now);
        state.project = Some(project.clone());
        state.expanded_versions = None;
        state.version_labels.get_mut().take();
        state.versions = Remote::Loading;
        reset_scroll(&self.resources.inspector_scroll);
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
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(super) fn modrinth_results(&self, compact: bool, cx: &Context<Self>) -> (Option<Div>, Div) {
        let resource = self.resources.kind;
        let kind = resource.modrinth().expect("Modrinth category");
        let label = resource.label();
        let state = &self.resources.remote;
        let list = column().gap(SPACE_S2);
        let page = match &state.results {
            Remote::Idle | Remote::Loading => {
                return (
                    None,
                    list.child(loading_indicator(
                        "modrinth-search-loading",
                        tr!("正在搜索 Modrinth…"),
                        cx,
                    )),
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
        let offset = state.offset;
        let after = offset + modrinth::PAGE_SIZE;
        let header = row()
            .justify_between()
            .child(TEXT_CAPTION.apply(muted(tr_format!("共 {} 项", page.total_hits), cx)))
            .children((page.total_hits > modrinth::PAGE_SIZE).then(|| {
                row()
                    .gap(SPACE_S2)
                    .child(
                        Button::new("modrinth-prev", tr!("上一页"))
                            .tile()
                            .size(ControlSize::Small)
                            .state(ButtonState::disabled_if(offset == 0))
                            .on_click(cx.listener(move |view, _, window, cx| {
                                view.resources.remote.offset =
                                    offset.saturating_sub(modrinth::PAGE_SIZE);
                                view.refresh_modrinth_search(SearchAction::Browse, window, cx);
                            })),
                    )
                    .child(TEXT_CAPTION.apply(muted(
                        format!(
                            "{}/{}",
                            1 + offset / modrinth::PAGE_SIZE,
                            page.total_hits.div_ceil(modrinth::PAGE_SIZE)
                        ),
                        cx,
                    )))
                    .child(
                        Button::new("modrinth-next", tr!("下一页"))
                            .tile()
                            .size(ControlSize::Small)
                            .state(ButtonState::disabled_if(after >= page.total_hits))
                            .on_click(cx.listener(move |view, _, window, cx| {
                                view.resources.remote.offset = after;
                                view.refresh_modrinth_search(SearchAction::Browse, window, cx);
                            })),
                    )
            }));
        let owner = cx.weak_entity();
        let surface_opacity = self.appearance.workspace_surface_opacity();
        let list = self.resource_results_list(
            "resource-results",
            tr_format!("{label}列表", label = label),
            move |index, _, cx| {
                let row = owner.upgrade().and_then(|view| {
                    let state = &view.read(cx).resources.remote;
                    let Remote::Ready(page) = &state.results else {
                        return None;
                    };
                    let project = page.hits.get(index)?;
                    let id = project.project_id.clone();
                    let owner = owner.clone();
                    Some(Self::resource_row(
                        ResourceRow {
                            id: &project.project_id,
                            title: &project.title,
                            summary: &project.description,
                            source: "Modrinth",
                            icon: project_icon(&project.slug),
                            remote_icon: project.icon_url.as_deref(),
                            labels: project_labels(project, kind),
                            selected: state.project.as_deref() == Some(id.as_str()),
                        },
                        compact,
                        surface_opacity,
                        cx,
                        move |_, window, cx| {
                            let _ = owner.update(cx, |view, cx| {
                                view.select_modrinth_project(id.clone(), false, window, cx);
                            });
                        },
                    ))
                });
                row.map_or_else(|| div().into_any_element(), IntoElement::into_any_element)
            },
        );
        (Some(header), list)
    }

    pub(super) fn modrinth_inspector(
        &self,
        inspector: Stateful<Div>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let field_surface = self.appearance.workspace_surface(cx);
        let resources = &self.resources;
        let kind = resources.kind.modrinth().expect("Modrinth category");
        let download_only =
            kind == ProjectType::Content(ContentKind::DataPack) && resources.world_id(cx).is_none();
        let label = resources.kind.label();
        let state = &resources.remote;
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
            .child(
                row()
                    .child(resource_mark(
                        project.icon_url.as_deref(),
                        project_icon(&project.slug),
                        RESOURCE_RESULT_THUMBNAIL_SIZE,
                        cx,
                    ))
                    .child(TEXT_H2.apply(div().min_w_0().child(project.title.clone()))),
            )
            .child(labels(project_labels(project, kind), cx))
            .child(super::resource_source_details(
                "Modrinth",
                project.author.as_deref(),
                project.downloads,
                cx,
            ))
            .child(muted(project.description.clone(), cx))
            .children(
                (kind == ProjectType::Content(ContentKind::DataPack)).then(|| {
                    select_field_on(
                        "resource-world",
                        tr!("目标存档"),
                        tr!("选择存档"),
                        &resources.world,
                        field_surface,
                        cx,
                    )
                }),
            );
        match &state.versions {
            Remote::Idle | Remote::Loading => {
                body = body.child(loading_indicator(
                    "modrinth-versions-loading",
                    tr!("正在读取可用版本…"),
                    cx,
                ));
            }
            Remote::Failed(error) => {
                let project_id = project.project_id.clone();
                body = body
                    .child(status(
                        tr_format!("读取{label}版本失败", label = label),
                        StatusTone::Danger,
                        cx,
                    ))
                    .child(TEXT_CAPTION.apply(muted(error.clone(), cx)))
                    .child(
                        Button::new("retry-modrinth-versions", tr!("重试"))
                            .tile()
                            .on_click(cx.listener(move |view, _, window, cx| {
                                view.select_modrinth_project(project_id.clone(), true, window, cx);
                            })),
                    );
            }
            Remote::Ready(versions) if versions.is_empty() => {
                body = body.child(empty(
                    tr_format!("这个{label}没有匹配当前筛选的可安装版本。", label = label),
                    cx,
                ));
            }
            Remote::Ready(_) => {
                body = body.child(select_field_on(
                    "resource-release",
                    tr!("版本"),
                    tr!("选择版本"),
                    &resources.release,
                    field_surface,
                    cx,
                ));
            }
        }
        let selected = self.picked_modrinth_version(cx);
        if let Some(release) = selected {
            body = body.child(
                div()
                    .child(self.minecraft_versions(release, cx))
                    .children(match kind {
                        ProjectType::Content(ContentKind::Shader) => Some(field_row(
                            tr!("所需光影加载器"),
                            shader_requirement(release),
                            cx,
                        )),
                        ProjectType::Content(ContentKind::ResourcePack | ContentKind::DataPack) => {
                            None
                        }
                        _ => Some(field_row(
                            tr!("加载器"),
                            release.loaders.join(tr!("、")),
                            cx,
                        )),
                    })
                    .child(field_row(
                        tr!("发布日期"),
                        release
                            .date_published
                            .split('T')
                            .next()
                            .unwrap_or_default()
                            .to_owned(),
                        cx,
                    ))
                    .children(release.download_file(kind).map(|file| {
                        field_row(
                            tr!("文件大小"),
                            format!("{:.1} MiB", file.size as f64 / 1_048_576.),
                            cx,
                        )
                    }))
                    .children(
                        (kind == ProjectType::Content(ContentKind::Shader)).then(|| {
                            TEXT_CAPTION
                                .apply(muted(shader_hint(release), cx))
                                .pt(SPACE_S2)
                        }),
                    ),
            );
        }
        let issue = selected.and_then(|version| match kind {
            ProjectType::Mod => self.mod_target(version, cx).err(),
            ProjectType::Pack => None,
            ProjectType::Content(kind) => self.content_target(kind, version, cx).err(),
        });
        let pack_job = selected
            .filter(|_| kind == ProjectType::Pack)
            .and_then(|version| self.pack_download(&version.id));
        inspector
            .child(
                scrollable(
                    "resource-inspector-scroll",
                    &resources.inspector_scroll,
                    super::state_feedback(
                        self.resources.detail_changed,
                        body.p(DESKTOP_INSPECTOR_PADDING),
                    ),
                )
                .flex_1(),
            )
            .children(selected.map(|_| {
                self.resource_install_footer(
                    issue.as_ref(),
                    pack_job,
                    download_only,
                    cx,
                    move |view, window, cx| match kind {
                        ProjectType::Mod => view.confirm_modrinth_install(window, cx),
                        ProjectType::Pack => view.confirm_modrinth_pack(window, cx),
                        ProjectType::Content(kind) => {
                            view.confirm_modrinth_content(kind, window, cx)
                        }
                    },
                )
            }))
    }

    fn picked_modrinth_version(&self, cx: &App) -> Option<&Arc<modrinth::Version>> {
        let id = self
            .resources
            .release
            .read(cx)
            .selected_value()
            .and_then(Option::as_deref)?;
        self.resources.remote.release(id)
    }

    fn minecraft_versions(&self, release: &modrinth::Version, cx: &Context<Self>) -> Div {
        let state = &self.resources.remote;
        let mut labels = state.version_labels.borrow_mut();
        if labels.as_ref().is_some_and(|(id, _)| id != &release.id) {
            *labels = None;
        }
        let (_, display) = labels.get_or_insert_with(|| {
            (
                release.id.clone(),
                state.game_versions.supported_labels(&release.game_versions),
            )
        });
        let expanded = state.expanded_versions.as_deref() == Some(release.id.as_str());
        let id = release.id.clone();
        let releases = if display.releases.is_empty() {
            vec!["—".to_owned()]
        } else {
            display.releases.clone()
        };
        div()
            .child(field_row(
                tr!("Minecraft 版本"),
                version_tokens(releases),
                cx,
            ))
            .children((!display.special.is_empty()).then(|| {
                let summary = display
                    .special
                    .iter()
                    .map(|(kind, versions)| tr_format!("{} {} 个", kind.label(), versions.len()))
                    .collect();
                column()
                    .gap(SPACE_S2)
                    .py(SPACE_S2)
                    .border_b(STROKE_DIVIDER)
                    .border_color(palette(cx).border)
                    .child(
                        row()
                            .justify_between()
                            .child(TEXT_DETAIL.apply(muted(tr!("特殊版本"), cx)))
                            .child(
                                Button::new(
                                    "resource-special-versions",
                                    if expanded {
                                        tr!("收起")
                                    } else {
                                        tr!("展开")
                                    },
                                )
                                .tile()
                                .size(ControlSize::Small)
                                .variant(ButtonVariant::Ghost)
                                .selected(expanded)
                                .on_click(cx.listener(
                                    move |view, _, _, cx| {
                                        let state = &mut view.resources.remote;
                                        state.expanded_versions = (!expanded).then(|| id.clone());
                                        cx.notify();
                                    },
                                )),
                            ),
                    )
                    .child(TEXT_CAPTION.apply(version_tokens(summary)))
                    .children(expanded.then(|| {
                        column().gap(SPACE_S2).children(display.special.iter().map(
                            |(kind, versions)| {
                                column()
                                    .gap(SPACE_S1)
                                    .child(TEXT_CAPTION.apply(muted(kind.label(), cx)))
                                    .child(TEXT_DETAIL.apply(version_tokens(versions.clone())))
                            },
                        ))
                    }))
            }))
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
