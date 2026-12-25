//! Resources on a scene: results on the left, one project on the right.
use super::actions::Project;
use super::*;
use crate::design_system::{Continuous as _, StatusTone, loading_spinner, scrollable, sized_icon};
use crate::design_system::{search_field_on, status};
use crate::desktop::staging::{
    BOTTOM, RESOURCE_HEAD as HEAD, TOP, chip, choose, field_face as filter_face, filter_menu,
    stage_panel, stage_title, units,
};
use crate::desktop::{home::Wings, widgets::empty};
use crate::i18n::Locale;
use bamboo_ui_home::layout::Layout;
use bamboo_ui_resources::modrinth_browser::Remote;
use gpui_kit::WeakEntity;
use gpui_kit::component::tooltip::Tooltip;

const PAD: f32 = 22.;
const ROW: f32 = 69.;

/// What a row knows about its project beyond the search result.
pub(super) struct RowState {
    downloads: Option<u64>,
    installed: bool,
    loading: bool,
}

/// One project from either source, ready for the right panel.
struct Sheet {
    title: String,
    author: String,
    icon: Option<String>,
    bundled: Option<&'static str>,
    tags: Vec<String>,
    summary: String,
    source: &'static str,
    downloads: Option<u64>,
    releases: Remote<Vec<Line>>,
    picked: Option<Picked>,
}

struct Line {
    id: String,
    name: String,
    games: String,
    date: String,
}

struct Picked {
    id: String,
    games: Vec<String>,
    size: Option<u64>,
    shader: Option<String>,
    hint: Option<&'static str>,
    issue: Option<super::install::InstallIssue>,
    job: Option<ItemId>,
}

fn count_label(count: u64) -> String {
    let scaled = |unit: f64| {
        let value = count as f64 / unit;
        let digits = usize::from(value < 10.);
        format!("{value:.digits$}")
    };

    match (Locale::current(), count) {
        (Locale::Chinese, 10_000..) => format!("{} 万", scaled(1e4)),
        (Locale::English, 1_000_000..) => format!("{}M", scaled(1e6)),
        (Locale::English, 1_000..) => format!("{}K", scaled(1e3)),
        _ => count.to_string(),
    }
}

fn span(mut games: Vec<String>) -> String {
    games.sort_by_cached_key(|game| version_order(game));

    match games.as_slice() {
        [] => "—".to_owned(),
        [only] => only.clone(),
        [first, .., last] => format!("{first} – {last}"),
    }
}

fn day(date: &str) -> String {
    date.split('T').next().unwrap_or_default().to_owned()
}

/// File tags mix game versions with loaders and environments.
fn is_game(tag: &str) -> bool {
    tag.starts_with(|c: char| c.is_ascii_digit())
}

fn joined(loaders: &[String], games: Vec<String>) -> String {
    let loaders: Vec<_> = loaders
        .iter()
        .take(2)
        .map(|name| {
            Loader::ALL
                .into_iter()
                .map(Loader::label)
                .find(|label| label.eq_ignore_ascii_case(name))
                .unwrap_or(name)
        })
        .collect();

    [loaders.join(" / "), span(games)]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

pub(super) fn result_row(
    item: ResourceRow<'_>,
    state: RowState,
    cx: &App,
    owner: WeakEntity<AppShell>,
    project: Project,
) -> gpui_kit::Stateful<Div> {
    let c = palette(cx);
    let tags = item.labels.iter().take(2).map(|label| {
        chip(cx)
            .flex_shrink_0()
            .max_w(units(96.))
            .truncate()
            .child((*label).to_owned())
    });
    let content = row()
        .w_full()
        .h(units(ROW - 1.))
        .gap(units(13.))
        .child(resource_mark(item.remote_icon, item.icon, px(46.), cx).flex_shrink_0())
        .child(
            column()
                .flex_1()
                .min_w_0()
                .gap(units(3.))
                .pr(units(96.))
                .child(
                    row()
                        .gap(units(6.))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .mr(units(4.))
                                .text_size(units(15.))
                                .line_height(units(21.))
                                .font_weight(FontWeight::MEDIUM)
                                .child(item.title.to_owned()),
                        )
                        .children(tags),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(units(13.))
                        .line_height(units(18.))
                        .text_color(c.text_muted)
                        .child(item.summary.replace('\n', " ")),
                ),
        );
    let label = tr_format!("安装 {}", item.title);
    let install = Button::animated(format!("quick-install-{}", item.id), label, 180, {
        let loading = state.loading;

        move |f| {
            row()
                .relative()
                .top(px(f.depth))
                .justify_center()
                .w(units(56.))
                .h(units(28.))
                .bg(c.surface_pressed.blend(c.text.opacity(f.hover)))
                .g2(Curve::Chip)
                .text_size(units(13.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(c.text.blend(c.canvas.opacity(f.hover)))
                .map(|face| {
                    if loading {
                        face.child(sized_icon(IconName::Ellipsis, ICON_SMALL))
                    } else {
                        face.child(tr!("安装"))
                    }
                })
        }
    })
    .state(ButtonState::disabled_if(state.loading))
    .on_click({
        let owner = owner.clone();
        let project = project.clone();

        move |_, window, cx| {
            let _ = owner.update(cx, |view, cx| project.install(view, window, cx));
        }
    });
    let done = row()
        .h(units(28.))
        .gap(units(5.))
        .text_size(units(13.))
        .text_color(c.accent)
        .child(sized_icon(IconName::Check, ICON_INLINE))
        .child(tr!("已安装"));
    let side = column()
        .absolute()
        .right(units(12.))
        .top_0()
        .h(units(ROW - 1.))
        .justify_center()
        .items_end()
        .gap(units(2.))
        .map(|side| {
            if state.installed {
                side.child(done)
            } else {
                // The row below must not take the same click as a selection.
                side.child(div().block_mouse_except_scroll().child(install))
            }
        })
        .children(state.downloads.map(|count| {
            row()
                .gap(units(5.))
                .text_size(units(12.))
                .line_height(units(16.))
                .text_color(c.text_muted)
                .child(sized_icon(IconName::Download, px(12.)))
                .child(count_label(count))
        }));

    div()
        .id(item.id.to_owned())
        .relative()
        .w_full()
        .role(Role::ListItem)
        .border_b(STROKE_DIVIDER)
        .border_color(c.border.opacity(if item.selected { 0. } else { 1. }))
        .child(project.wrap(owner, &item, content, 1., Some(px(10.))))
        .child(side)
}

impl AppShell {
    pub(super) fn stage_row_state(
        &self,
        id: &str,
        downloads: Option<u64>,
        selected: bool,
        cx: &App,
    ) -> Option<RowState> {
        self.appearance.staged.then(|| RowState {
            downloads,
            installed: self.resource_installed(id, cx),
            loading: selected && self.resources.quick,
        })
    }

    fn resource_installed(&self, id: &str, cx: &App) -> bool {
        let state = &self.resources;
        if id.is_empty() {
            return false;
        }

        if state.kind == ResourceKind::Pack {
            return self
                .library
                .instances
                .iter()
                .filter_map(|instance| instance.pack.as_ref())
                .any(|pack| pack.record.project_id == id);
        }

        let Some(target) = state.target(&self.library, cx) else {
            return false;
        };

        if state.kind == ResourceKind::Mod {
            return target.mods.iter().any(|item| item.record.project_id == id);
        }

        target.assets.iter().any(|item| {
            Some(item.record.kind) == state.kind.downloadable_content()
                && item
                    .record
                    .release
                    .as_ref()
                    .is_some_and(|release| release.project_id == id)
        })
    }

    /// Runs after a row asked to install and the versions have arrived.
    pub(super) fn finish_quick_install(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let curseforge = self.resources.source() == ResourceSource::CurseForge;
        let (pending, ready) = if curseforge {
            let versions = &self.resources.curseforge.versions;
            (versions.pending(), matches!(versions, Remote::Ready(_)))
        } else {
            let versions = &self.resources.remote.versions;
            (versions.pending(), matches!(versions, Remote::Ready(_)))
        };
        if !self.resources.quick || pending {
            return;
        }

        self.resources.quick = false;
        cx.notify();
        if self.route != Route::Resources || !ready {
            return;
        }

        let picked = self.resource_sheet(cx).and_then(|sheet| sheet.picked);
        let Some(picked) = picked else {
            let label = self.resources.kind.label();
            self.notify_warning(
                tr_format!("这个{label}没有匹配当前筛选的可安装版本。", label = label),
                cx,
            );
            return;
        };

        if let Some(issue) = picked.issue {
            self.notify_warning(issue.message(), cx);
        } else if let Some(job) = picked.job {
            self.open_download(job, window, cx);
        } else if curseforge {
            self.install_curseforge_selection(window, cx);
        } else {
            self.install_modrinth_selection(window, cx);
        }
    }

    fn resource_sheet(&self, cx: &App) -> Option<Sheet> {
        match self.resources.source() {
            ResourceSource::Modrinth => self.modrinth_sheet(cx),
            ResourceSource::CurseForge => self.curseforge_sheet(cx),
        }
    }

    fn modrinth_sheet(&self, cx: &App) -> Option<Sheet> {
        use crate::minecraft::modrinth::{ContentKind, ProjectType};
        use bamboo_ui_resources::modrinth_browser::*;

        let state = &self.resources.remote;
        let project = state.project()?;
        let kind = self.resources.kind.modrinth()?;
        let releases = match &state.versions {
            Remote::Idle => Remote::Idle,
            Remote::Loading => Remote::Loading,
            Remote::Failed(error) => Remote::Failed(error.clone()),
            Remote::Ready(versions) => Remote::Ready(
                versions
                    .iter()
                    .take(self.resources.shown_versions)
                    .map(|version| Line {
                        id: version.id.clone(),
                        name: version.version_number.clone(),
                        games: joined(&version.loaders, version.game_versions.clone()),
                        date: day(&version.date_published),
                    })
                    .collect(),
            ),
        };
        let shader = kind == ProjectType::Content(ContentKind::Shader);
        let picked = self.picked_modrinth_version(cx).map(|version| Picked {
            id: version.id.clone(),
            games: version.game_versions.clone(),
            size: version.download_file(kind).map(|file| file.size),
            shader: shader.then(|| shader_requirement(version)),
            hint: shader.then(|| shader_hint(version)),
            issue: self.modrinth_issue(kind, version, cx),
            job: (kind == ProjectType::Pack)
                .then(|| self.pack_download(&version.id))
                .flatten(),
        });

        Some(Sheet {
            title: project.title.clone(),
            author: project.author.clone().unwrap_or_default(),
            icon: project.icon_url.clone(),
            bundled: project_icon(&project.slug),
            tags: project_labels(project, kind)
                .into_iter()
                .map(str::to_owned)
                .collect(),
            summary: project.description.clone(),
            source: "Modrinth",
            downloads: project.downloads,
            releases,
            picked,
        })
    }

    fn curseforge_sheet(&self, cx: &App) -> Option<Sheet> {
        let state = &self.resources.curseforge;
        let project = state.project()?;
        let releases = match &state.versions {
            Remote::Idle => Remote::Idle,
            Remote::Loading => Remote::Loading,
            Remote::Failed(error) => Remote::Failed(error.clone()),
            Remote::Ready(files) => Remote::Ready(
                files
                    .iter()
                    .take(self.resources.shown_versions)
                    .map(|file| {
                        let (games, rest): (Vec<_>, Vec<_>) = file
                            .game_versions
                            .iter()
                            .cloned()
                            .partition(|tag| is_game(tag));
                        let loaders: Vec<_> = rest
                            .into_iter()
                            .filter(|tag| Loader::ALL.iter().any(|loader| loader.label() == tag))
                            .collect();

                        Line {
                            id: file.id.to_string(),
                            name: file.name.clone(),
                            games: joined(&loaders, games),
                            date: day(&file.file_date),
                        }
                    })
                    .collect(),
            ),
        };
        let kind = self.resources.kind;
        let picked = self.curseforge_release(cx).map(|file| Picked {
            id: file.id.to_string(),
            games: file
                .game_versions
                .iter()
                .filter(|tag| is_game(tag))
                .cloned()
                .collect(),
            size: Some(file.size),
            shader: (kind == ResourceKind::Shader)
                .then(|| super::curseforge_browser::shader_requirement(file)),
            hint: None,
            issue: self.curseforge_issue(project, file, cx),
            job: (kind == ResourceKind::Pack)
                .then(|| self.curseforge_pack_download(file.id))
                .flatten(),
        });
        let authors: Vec<_> = project
            .authors
            .iter()
            .map(|author| author.name.trim())
            .filter(|name| !name.is_empty())
            .collect();

        Some(Sheet {
            title: project.name.clone(),
            author: authors.join(tr!("、")),
            icon: None,
            bundled: None,
            tags: project
                .categories
                .iter()
                .map(|category| category.name.clone())
                .collect(),
            summary: project.summary.clone(),
            source: state.label(),
            downloads: project.download_count,
            releases,
            picked,
        })
    }

    pub(in crate::desktop) fn resources_stage(
        &self,
        wings: Wings,
        chrome: Layout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let room = (chrome.height - chrome.header) / wings.scale - TOP - BOTTOM;
        let height = room - HEAD;
        self.resources.animate_wheel(window, cx);
        let head = self.resource_heading(cx);
        let results = self.resource_results_panel(cx);
        let detail = self.resource_detail_panel(cx);
        let place = |panel: Div, width: f32| {
            panel
                .absolute()
                .top(units(TOP + HEAD))
                .w(px(width))
                .h(units(height))
                .overflow_hidden()
        };
        let left = div()
            .absolute()
            .inset_0()
            .child(
                head.absolute()
                    .left(px(wings.inset))
                    .top(units(TOP - 7.))
                    .h(units(HEAD)),
            )
            .child(place(results, wings.left).left(px(wings.inset)));
        let right = div()
            .absolute()
            .inset_0()
            .child(place(detail, wings.right).right(px(wings.inset)));

        div()
            .relative()
            .size_full()
            .child(self.enter_from(left, -1., cx))
            .child(self.enter_from(right, 1., cx))
    }

    fn resource_heading(&self, cx: &Context<Self>) -> Div {
        let state = &self.resources;
        let c = palette(cx);
        let back = state.origin.map(|origin| {
            let parent = if origin.tab == DetailTab::Mods {
                tr!("模组管理")
            } else {
                tr!("内容管理")
            };

            Button::animated("resource-back", parent, 200, move |f| {
                row()
                    .justify_center()
                    .size(units(38.))
                    .mr(units(10.))
                    .bg(c.surface.blend(c.surface_pressed.opacity(f.hover)))
                    .g2(Curve::Control)
                    .text_color(c.text)
                    .child(sized_icon(IconName::ArrowLeft, ICON_SMALL))
            })
            .on_click(cx.listener(|view, _, window, cx| {
                view.leave_resources_origin(window, cx);
            }))
        });
        let kinds = ResourceKind::ALL.into_iter().map(|kind| {
            let active = kind == state.kind;

            Button::animated(
                ("resource-kind", kind as usize),
                kind.label(),
                200,
                move |f| {
                    row()
                        .relative()
                        .top(px(f.depth))
                        .h(units(38.))
                        .px(units(12.))
                        .gap(units(7.))
                        .bg(if active {
                            c.text
                        } else {
                            c.canvas.opacity(0.5 * f.hover)
                        })
                        .g2(Curve::Control)
                        .text_size(units(15.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(if active { c.canvas } else { c.text })
                        .child(sized_icon(kind_icon(kind), ICON_SMALL))
                        .child(kind.label())
                },
            )
            .selected_in_content(active)
            .on_click(cx.listener(move |view, _, window, cx| {
                view.change_resource_kind(kind, window, cx);
            }))
        });

        row()
            .gap_0()
            .children(back)
            .child(stage_title(tr!("资源"), cx).mr(units(20.)))
            .child(
                row()
                    .id("resource-category-strip")
                    .role(Role::Group)
                    .aria_label(tr!("资源类型"))
                    .gap(units(2.))
                    .children(kinds),
            )
    }

    fn resource_results_panel(&self, cx: &Context<Self>) -> Div {
        let state = &self.resources;
        let c = palette(cx);
        let search = row()
            .gap(SPACE_S2)
            .child(div().flex_1().min_w_0().child(search_field_on(
                "resource-query",
                tr!("搜索"),
                false,
                &state.query,
                c.surface_raised,
                cx,
            )))
            .children((state.kind != ResourceKind::Pack).then(|| self.resource_target_chip(cx)));
        let edge = units(PAD).to_pixels(px(16.));
        let (mut pager, body) = if state.source() == ResourceSource::CurseForge {
            self.curseforge_results(false, edge, cx)
        } else {
            self.modrinth_results(false, edge, cx)
        };
        let hint = pager.as_mut().and_then(|pager| pager.hint.take());
        let feedback = self.pack_game_retry(cx);

        stage_panel(cx)
            .flex()
            .flex_col()
            .px(units(PAD))
            .pt(units(PAD - 2.))
            .child(search)
            .child(self.resource_filter_bar(cx).py(units(12.)))
            .children(hint.map(|hint| hint.pb(SPACE_S2)))
            .children(feedback.map(|feedback| div().pb(SPACE_S2).child(feedback)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .mx(units(-10.))
                    .child(state_feedback(state.results_shown, body)),
            )
            .children(pager.map(|pager| self.resource_pages(&pager, cx)))
    }

    fn resource_target_chip(&self, cx: &Context<Self>) -> AnyElement {
        let state = &self.resources;
        let current = state.target_id(cx);
        let name = state
            .target(&self.library, cx)
            .map_or_else(|| tr!("无可选实例").to_owned(), |item| item.name.clone());
        let label = tr_format!("安装到 {name}", name = name);
        let options = state.menu_items.targets.borrow().clone();

        filter_menu(
            "resource-target",
            tr!("目标实例"),
            chip_face("resource-target-chip", label, false, cx),
            options,
            current,
            &state.target,
        )
        .max_w(units(214.))
        .into_any_element()
    }

    fn resource_filter_bar(&self, cx: &Context<Self>) -> Div {
        let state = &self.resources;
        let library = &self.library;
        let curseforge = state.source() == ResourceSource::CurseForge;
        let game = state.search_game(library, cx);
        let loader = state.search_loader(library, cx);
        let sort = state.sort.read(cx).selected_value().copied();
        let sort = sort.unwrap_or_default();
        let source = if curseforge {
            state.curseforge.label()
        } else {
            "Modrinth"
        };
        let source = filter_menu(
            "resource-source",
            tr!("下载源"),
            chip_face("resource-source-chip", source, false, cx),
            state.menu_items.sources.borrow().clone(),
            state.source(),
            &state.source,
        );
        let games = state.menu_items.games.borrow().clone();
        let all_games = games
            .iter()
            .take(2)
            .any(|item| item.value == GameFilter::All);
        let has_game = game.is_some();
        let game = filter_menu(
            "resource-game",
            tr!("游戏版本"),
            filter_face(
                "resource-game-chip",
                game.unwrap_or_else(|| tr!("全部版本").to_owned()),
                has_game,
                has_game,
                cx,
            ),
            games,
            state.game_filter(cx),
            &state.game,
        );
        let loaders = state.menu_items.loaders.borrow().clone();
        let all_loaders = loaders.iter().any(|item| item.value == LoaderFilter::All);
        let loader_chip = matches!(state.kind, ResourceKind::Pack | ResourceKind::Mod).then(|| {
            let label = loader.map_or(tr!("全部加载器"), Loader::label);
            let menu = filter_menu(
                "resource-loader",
                tr!("目标模组加载器"),
                filter_face(
                    "resource-loader-chip",
                    label,
                    loader.is_some(),
                    loader.is_some(),
                    cx,
                ),
                loaders,
                state.loader_filter(cx),
                &state.loader,
            );
            let reset = if all_loaders {
                LoaderFilter::All
            } else {
                LoaderFilter::Follow
            };

            clearable(
                "clear-resource-loader",
                tr!("清除加载器筛选"),
                menu,
                loader.is_some(),
                &state.loader,
                reset,
                cx,
            )
        });
        let reset = if all_games {
            GameFilter::All
        } else {
            GameFilter::Follow
        };
        let game = clearable(
            "clear-resource-game",
            tr!("清除版本筛选"),
            game,
            has_game,
            &state.game,
            reset,
            cx,
        );
        let category = if curseforge {
            let kind = bamboo_ui_resources::curseforge_browser::project_type(state.kind);
            let options = state.curseforge.choices(kind);
            self.category_menu(options, &state.curseforge.category, cx)
        } else {
            let options = state.menu_items.categories.borrow().clone();
            self.category_menu(options, &state.category, cx)
        };
        let order = filter_menu(
            "resource-sort",
            tr!("排序"),
            chip_face(
                "resource-sort-chip",
                tr!(sort.label()),
                sort != Sort::Relevance,
                cx,
            ),
            Sort::choices(&Sort::MODRINTH),
            sort,
            &state.sort,
        );

        row()
            .flex_wrap()
            .gap(units(8.))
            .child(source)
            .child(game)
            .children(loader_chip)
            .child(category)
            .children((state.kind == ResourceKind::World).then(|| self.world_import_menu(cx)))
            .child(div().flex_1())
            .child(order)
    }

    fn category_menu<T: Clone + PartialEq + 'static>(
        &self,
        options: impl AsRef<[Choice<Option<T>>]> + 'static,
        field: &Entity<SelectFieldState<Option<T>>>,
        cx: &Context<Self>,
    ) -> Div {
        let current = field.read(cx).selected_value().cloned().flatten();
        let label = options
            .as_ref()
            .iter()
            .find(|item| item.value == current && current.is_some())
            .map_or_else(|| tr!("全部分类").into(), Choice::text);
        let active = current.is_some();

        filter_menu(
            "resource-category",
            tr!("分类"),
            chip_face("resource-category-chip", label, active, cx),
            options,
            current,
            field,
        )
        .max_w(units(150.))
    }

    fn resource_pages(&self, pager: &ResourcePager, cx: &Context<Self>) -> Div {
        let c = palette(cx);
        let size = pager.page_size;
        let last = pager.total.div_ceil(size).max(1);
        let page = pager.offset / size + 1;
        let end = (pager.offset + size).min(pager.total);
        let step = |id: &'static str, label: &'static str, glyph, target: Option<usize>| {
            let face = move |hover: f32| {
                row()
                    .justify_center()
                    .size(units(28.))
                    .bg(c.surface_pressed.opacity(hover))
                    .g2(Curve::Chip)
                    .text_color(c.text.opacity(if target.is_some() { 1. } else { 0.3 }))
                    .child(sized_icon(glyph, ICON_SMALL))
            };
            let Some(target) = target else {
                return face(0.).into_any_element();
            };

            Button::animated(id, label, 160, move |f| face(f.hover))
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.turn_resource_page(target, window, cx);
                }))
                .into_any_element()
        };
        let start = page.saturating_sub(1).max(1);
        let numbers = (start..=last).take(3).map(|number| {
            let active = number == page;
            let label = tr_format!("第 {number} 页", number = number);

            Button::animated(("resource-page", number), label, 160, move |f| {
                row()
                    .justify_center()
                    .min_w(units(28.))
                    .h(units(28.))
                    .px(units(6.))
                    .bg(c.surface_pressed.opacity(if active { 1. } else { f.hover }))
                    .g2(Curve::Chip)
                    .text_size(units(13.))
                    .text_color(if active { c.text } else { c.text_muted })
                    .child(number.to_string())
            })
            .selected_in_content(active)
            .on_click(cx.listener(move |view, _, window, cx| {
                view.turn_resource_page((number - 1) * size, window, cx);
            }))
        });
        let summary = tr_format!(
            "第 {}–{} 个，共 {} 个",
            (pager.offset + 1).min(end),
            end,
            group_digits(pager.total as u64)
        );

        row()
            .flex_shrink_0()
            .h(units(50.))
            .gap(units(2.))
            .border_t(STROKE_DIVIDER)
            .border_color(c.border)
            .child(TEXT_CAPTION.apply(muted(summary, cx)).flex_1())
            .child(step(
                "resource-prev",
                tr!("上一页"),
                IconName::ChevronLeft,
                (page > 1).then(|| pager.offset.saturating_sub(size)),
            ))
            .children(numbers)
            .child(step(
                "resource-next",
                tr!("下一页"),
                IconName::ChevronRight,
                (page < last).then_some(pager.offset + size),
            ))
    }

    fn resource_detail_panel(&self, cx: &Context<Self>) -> Div {
        let state = &self.resources;
        let panel = stage_panel(cx).flex().flex_col();
        if state.searching() {
            return panel.child(div().p(units(PAD)).child(skeleton::detail(cx)));
        }

        let Some(sheet) = self.resource_sheet(cx) else {
            let label = state.kind.label();
            return panel.p(units(PAD)).child(empty(
                tr_format!("选择{label}查看可用版本。", label = label),
                cx,
            ));
        };
        let download_only = state.kind == ResourceKind::Data && state.world_id(cx).is_none();
        let footer = sheet.picked.as_ref().map(|picked| {
            self.resource_install_footer(
                picked.issue.as_ref(),
                picked.job,
                download_only,
                cx,
                |view, window, cx| match view.resources.source() {
                    ResourceSource::Modrinth => view.install_modrinth_selection(window, cx),
                    ResourceSource::CurseForge => view.install_curseforge_selection(window, cx),
                },
            )
        });

        panel
            .child(
                scrollable(
                    "resource-inspector-scroll",
                    &state.inspector_scroll,
                    state_feedback(state.detail_changed, self.resource_sheet_body(sheet, cx)),
                )
                .flex_1(),
            )
            .children(footer)
    }

    fn resource_sheet_body(&self, sheet: Sheet, cx: &Context<Self>) -> Div {
        let state = &self.resources;
        let c = palette(cx);
        let icon = resource_mark(sheet.icon.as_deref(), sheet.bundled, px(72.), cx);
        let mut facts = Vec::new();
        if let Some(count) = sheet.downloads {
            facts.push(fact("downloads", tr!("下载"), count_label(count), None, cx));
        }

        if let Remote::Ready(lines) = &sheet.releases
            && let Some(line) = lines.iter().max_by(|a, b| a.date.cmp(&b.date))
        {
            facts.push(fact("updated", tr!("更新于"), line.date.clone(), None, cx));
        }

        if let Some(picked) = &sheet.picked {
            let full = picked.games.join(tr!("、"));
            facts.push(fact(
                "games",
                "Minecraft",
                span(picked.games.clone()),
                (picked.games.len() > 2).then_some(full),
                cx,
            ));
            if let Some(shader) = &picked.shader {
                facts.push(fact("shader", tr!("光影加载器"), shader.clone(), None, cx));
            }

            if let Some(size) = picked.size {
                let size = format!("{:.1} MiB", size as f64 / 1_048_576.);
                facts.push(fact("size", tr!("文件大小"), size, None, cx));
            }
        }

        facts.push(fact(
            "source",
            tr!("下载源"),
            sheet.source.to_owned(),
            None,
            cx,
        ));
        let hint = sheet.picked.as_ref().and_then(|picked| picked.hint);
        let world = (state.kind == ResourceKind::Data).then(|| {
            div().pt(units(12.)).child(select_field_on(
                "resource-world",
                tr!("目标存档"),
                tr!("选择存档"),
                &state.world,
                c.surface_raised,
                cx,
            ))
        });
        let picked = sheet.picked.as_ref().map(|picked| picked.id.clone());

        column()
            .gap_0()
            .p(units(PAD))
            .child(
                row().gap(units(15.)).child(icon.flex_shrink_0()).child(
                    column()
                        .gap(units(3.))
                        .min_w_0()
                        .child(
                            div()
                                .line_clamp(3)
                                .text_size(units(20.))
                                .line_height(units(25.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(sheet.title),
                        )
                        .child(TEXT_CAPTION.apply(muted(sheet.author, cx).truncate())),
                ),
            )
            .child(
                row()
                    .flex_wrap()
                    .gap(units(6.))
                    .pt(units(15.))
                    .children(sheet.tags.into_iter().map(|tag| chip(cx).child(tag))),
            )
            .child(
                div()
                    .py(units(12.))
                    .text_size(units(14.))
                    .line_height(units(22.))
                    .child(sheet.summary),
            )
            .children(facts)
            .children(hint.map(|hint| TEXT_CAPTION.apply(muted(hint, cx)).pt(SPACE_S2)))
            .children(world)
            .child(
                div()
                    .pt(units(18.))
                    .pb(units(8.))
                    .text_size(units(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr!("版本")),
            )
            .child(self.resource_releases(sheet.releases, picked, cx))
    }

    fn resource_releases(
        &self,
        releases: Remote<Vec<Line>>,
        picked: Option<String>,
        cx: &Context<Self>,
    ) -> Div {
        let label = self.resources.kind.label();
        let lines = match releases {
            Remote::Idle | Remote::Loading => {
                return row()
                    .gap(SPACE_S2)
                    .py(SPACE_S3)
                    .child(loading_spinner(ICON_SMALL, cx))
                    .child(muted(tr!("正在读取版本…"), cx));
            }
            Remote::Failed(error) => {
                return column()
                    .gap(SPACE_S2)
                    .items_start()
                    .child(status(
                        tr_format!("读取{label}版本失败", label = label),
                        StatusTone::Danger,
                        cx,
                    ))
                    .child(TEXT_CAPTION.apply(muted(error, cx)))
                    .child(
                        Button::new("retry-resource-versions", tr!("重试"))
                            .tile()
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.retry_resource_versions(window, cx);
                            })),
                    );
            }
            Remote::Ready(lines) if lines.is_empty() => {
                return div().child(empty(
                    tr_format!("这个{label}没有匹配当前筛选的可安装版本。", label = label),
                    cx,
                ));
            }
            Remote::Ready(lines) => lines,
        };
        let total = match self.resources.source() {
            ResourceSource::Modrinth => match &self.resources.remote.versions {
                Remote::Ready(versions) => versions.len(),
                _ => 0,
            },
            ResourceSource::CurseForge => match &self.resources.curseforge.versions {
                Remote::Ready(files) => files.len(),
                _ => 0,
            },
        };
        let rest = total.saturating_sub(lines.len());

        column()
            .gap_0()
            .mx(units(-10.))
            .children(lines.into_iter().map(|line| {
                let active = picked.as_deref() == Some(line.id.as_str());
                self.release_line(line, active, cx)
            }))
            .children((rest != 0).then(|| {
                Button::new(
                    "more-releases",
                    tr_format!("还有 {rest} 个版本", rest = rest),
                )
                .tile()
                .full_width()
                .variant(ButtonVariant::Ghost)
                .on_click(cx.listener(|view, _, _, cx| {
                    view.resources.shown_versions += VERSION_STEP * 2;
                    cx.notify();
                }))
            }))
    }

    fn release_line(&self, line: Line, active: bool, cx: &Context<Self>) -> Button {
        let c = palette(cx);
        let id = line.id;
        let label = format!("{} · {} · {}", line.name, line.games, line.date);

        Button::animated(format!("release-{id}"), label, 160, move |f| {
            let fill = if active {
                c.surface_selected
            } else {
                c.surface_hover.opacity(f.hover)
            };

            row()
                .w_full()
                .h(units(46.))
                .px(units(10.))
                .gap(units(10.))
                .bg(fill)
                .g2(Curve::Control)
                .child(
                    column()
                        .gap_0()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .truncate()
                                .text_size(units(14.))
                                .line_height(units(19.))
                                .font_weight(FontWeight::MEDIUM)
                                .child(line.name),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_size(units(12.))
                                .line_height(units(16.))
                                .text_color(c.text_muted)
                                .child(line.games),
                        ),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .text_size(units(12.))
                        .text_color(c.text_muted)
                        .child(line.date),
                )
                .children(active.then(|| {
                    div()
                        .flex_shrink_0()
                        .text_color(c.accent)
                        .child(sized_icon(IconName::Check, ICON_SMALL))
                }))
        })
        .full_width()
        .selected_in_content(active)
        .on_click(cx.listener(move |view, _, window, cx| {
            let value = Some(id.clone());
            view.resources.release.update(cx, |field, cx| {
                field.set_selected_value(&value, window, cx);
            });
            cx.notify();
        }))
    }

    fn retry_resource_versions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.resources.source() == ResourceSource::CurseForge {
            if let Some(id) = self.resources.curseforge.project {
                self.select_curseforge_project(id, true, window, cx);
            }
        } else if let Some(id) = self.resources.remote.project.clone() {
            self.select_modrinth_project(id, true, window, cx);
        }
    }
}

fn fact(
    id: &'static str,
    label: &'static str,
    value: String,
    full: Option<String>,
    cx: &App,
) -> gpui_kit::Stateful<Div> {
    row()
        .id((
            "resource-fact",
            id.len() * 31 + usize::from(id.as_bytes()[0]),
        ))
        .justify_between()
        .gap(SPACE_S3)
        .h(units(30.))
        .text_size(units(14.))
        .child(
            div()
                .flex_shrink_0()
                .text_color(palette(cx).text_muted)
                .child(label),
        )
        .child(div().min_w_0().truncate().child(value))
        .when_some(full, |line, full| {
            line.tooltip(move |window, cx| Tooltip::new(full.clone()).build(window, cx))
        })
}

pub(super) fn chip_face(
    id: &'static str,
    label: impl Into<SharedString>,
    active: bool,
    cx: &App,
) -> impl FnOnce(bool) -> Button + 'static {
    filter_face(id, label, active, false, cx)
}

/// An active filter can be dropped without opening its menu.
fn clearable<T: Clone + PartialEq + 'static>(
    id: &'static str,
    label: &'static str,
    menu: Div,
    active: bool,
    field: &Entity<SelectFieldState<T>>,
    reset: T,
    cx: &App,
) -> Div {
    let c = palette(cx);
    let field = field.clone();

    if !active {
        return menu;
    }

    row()
        .gap_0()
        .bg(c.surface_selected)
        .g2(Curve::Control)
        .child(menu)
        .child(
            Button::animated(id, label, 160, move |f| {
                row()
                    .justify_center()
                    .w(units(28.))
                    .h(units(36.))
                    .pr(units(5.))
                    .text_color(c.on_selected.opacity(0.7 + 0.3 * f.hover))
                    .child(sized_icon(IconName::X, ICON_INLINE))
            })
            .on_click(move |_, window, cx| choose(&field, &reset, window, cx)),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_read_as_a_range() {
        let games = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect();

        assert_eq!(span(games(&["1.21.4", "1.9", "1.20.1"])), "1.9 – 1.21.4");
        assert_eq!(span(games(&["26.3"])), "26.3");
        assert_eq!(span(Vec::new()), "—");
    }

    #[test]
    fn file_tags_keep_only_games_and_known_loaders() {
        assert!(is_game("1.20.1"));
        assert!(!is_game("Fabric"));
        let line = joined(&["fabric".into()], vec!["1.20.1".into()]);
        assert_eq!(line, "Fabric · 1.20.1");
    }
}
