//! Keep the market, catalog controls and project dialogs in one resource workspace.
mod categories;
mod compact;
mod detail;
pub(super) use detail::ProjectDialog;
mod filters;
mod market;
mod row;

pub(super) use row::{latest_game, result_row};

use super::actions::Project;
use super::*;
use crate::design_system::{Continuous as _, StatusTone};
use crate::desktop::home::Wings;
use crate::desktop::staging::{FilterPlacement, FilterSheet, filter_menu_with, sheet_face};
use crate::desktop::staging::{
    LIST_TRACK, ToolbarSearch, clearable_filter, filter_menu, segmented_tabs, stage_bottom,
    stage_top, units,
};
use crate::desktop::widgets::menu::{Mark, Presentation};
use crate::i18n::Locale;
use bamboo_ui_home::layout::Layout;
use bamboo_ui_resources::modrinth_browser::Remote;
use bamboo_ui_widgets::list::{self, ListRow, QuickAction};
use bamboo_ui_widgets::pagination::Pagination;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::{Focusable as _, WeakEntity, base::GlobalState};

// The scrollbar occupies the trailing padding. Keep both edges of each row symmetric.
const ROW_INSET: f32 = logical::SPACE_S4.max(LIST_TRACK);

struct Filters {
    source: Option<Div>,
    game: Div,
    loader: Option<Div>,
    category: Div,
    order: Div,
}

#[derive(Clone, Copy)]
pub(super) struct ListLayout {
    short: bool,
    inner: f32,
    viewport: f32,
}

/// Only whole collapsed rows appear between the controls and the pager. The
/// viewport comes from the list itself, after hints and the footer take their space.
fn result_height(viewport: f32, short: bool) -> f32 {
    let minimum = if short {
        logical::METRIC_RESOURCE_ROW - logical::SPACE_TIGHT
    } else {
        logical::METRIC_RESOURCE_ROW + logical::SPACE_MICRO
    };
    let rows = (viewport / minimum).floor().max(1.);
    (viewport / rows).max(minimum)
}

// Without a scene, the filter sheet also owns the instance selector.
fn dock_filters(staged: bool, width: f32, height: f32) -> bool {
    staged && width >= BREAKPOINT_FILTER_TWO_COLUMNS && height > BREAKPOINT_RESOURCE_HEIGHT
}

impl ListLayout {
    fn row(self) -> f32 {
        result_height(self.viewport, self.short)
    }

    fn visible_rows(self) -> usize {
        (self.viewport / self.row()).round().max(1.) as usize
    }
}

pub(super) struct RowState {
    scale: f32,
    downloads: Option<u64>,
    action: QuickAction,
    layout: ListLayout,
    game: Option<String>,
    loader: Option<&'static str>,
}

/// Borrow display data from the selected project; only visible controls need owned labels.
struct Sheet<'a> {
    author: String,
    tags: Vec<String>,
    source: &'static str,
    releases: Remote<Vec<Line<'a>>>,
    picked: Option<Picked>,
}

struct Line<'a> {
    id: std::borrow::Cow<'a, str>,
    name: &'a str,
    games: &'a [String],
    date: &'a str,
    channel: Option<&'static str>,
    usable: bool,
}

struct Picked {
    id: String,
    compatibility: String,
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
        (Locale::Chinese, 100_000_000..) => format!("{} 亿", scaled(1e8)),
        (Locale::Chinese, 10_000..) => format!("{} 万", scaled(1e4)),
        (Locale::English, 1_000_000..) => format!("{}M", scaled(1e6)),
        (Locale::English, 1_000..) => format!("{}K", scaled(1e3)),
        _ => count.to_string(),
    }
}

fn release_lines<'a, T>(
    versions: &'a Remote<Vec<T>>,
    line: impl Fn(&'a T) -> Line<'a>,
) -> Remote<Vec<Line<'a>>> {
    match versions {
        Remote::Idle => Remote::Idle,
        Remote::Loading => Remote::Loading,
        Remote::Failed(error) => Remote::Failed(error.clone()),
        Remote::Ready(items) => Remote::Ready(items.iter().map(line).collect()),
    }
}

fn span<'a>(games: impl IntoIterator<Item = &'a str>) -> String {
    let mut entries = games
        .into_iter()
        .map(|game| (version_order(game), game))
        .peekable();
    let Some(mut first) = entries.next() else {
        return "—".to_owned();
    };
    if entries.peek().is_none() {
        return first.1.to_owned();
    }

    // Keep the first minimum and last maximum, including labels with equal version keys.
    let mut last = first;
    for entry in entries {
        if entry.0 < first.0 {
            first = entry;
        }
        if entry.0 >= last.0 {
            last = entry;
        }
    }

    format!("{} – {}", first.1, last.1)
}

fn day(date: &str) -> String {
    date.split('T').next().unwrap_or_default().to_owned()
}

/// File tags mix game versions with loaders and environments.
fn is_game(tag: &str) -> bool {
    tag.starts_with(|c: char| c.is_ascii_digit())
}

fn file_games(tags: &[String]) -> impl Iterator<Item = &str> {
    tags.iter().map(String::as_str).filter(|tag| is_game(tag))
}

fn file_label(tags: &[String]) -> String {
    let loaders = tags
        .iter()
        .map(String::as_str)
        .filter(|&tag| !is_game(tag) && Loader::ALL.iter().any(|loader| loader.label() == tag));

    joined(loaders, file_games(tags))
}

fn joined<'a>(
    loaders: impl IntoIterator<Item = &'a str>,
    games: impl IntoIterator<Item = &'a str>,
) -> String {
    let loaders: Vec<_> = loaders
        .into_iter()
        .take(2)
        .map(|name| {
            Loader::ALL
                .into_iter()
                .map(Loader::label)
                .find(|label| label.eq_ignore_ascii_case(name))
                .unwrap_or(name)
        })
        .collect();

    [loaders.join(" / "), format!("Minecraft {}", span(games))]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

impl ResourcesView {
    pub(super) fn stage_row_state(
        &self,
        layout: ListLayout,
        id: &str,
        downloads: Option<u64>,
        fit: (Option<String>, Option<&'static str>),
        cx: &App,
    ) -> RowState {
        RowState {
            scale: self.scale,
            downloads,
            action: if !self.resource_installed(id, cx) {
                QuickAction::Ready(tr!("安装"))
            } else if self.resources.kind == ResourceKind::Data
                && self.resources.world_id(cx).is_none()
            {
                QuickAction::Done(tr!("已下载"))
            } else {
                QuickAction::Done(tr!("已安装"))
            },
            layout,
            game: fit.0,
            loader: fit.1,
        }
    }

    fn resource_installed(&self, id: &str, cx: &App) -> bool {
        let state = &self.resources;
        if id.is_empty() {
            return false;
        }

        if state.kind == ResourceKind::Pack {
            return self.installed_packs.contains(id);
        }

        let Some(target) = state.target(&self.library, cx) else {
            return false;
        };

        if state.kind == ResourceKind::Mod {
            return target.mods.iter().any(|item| item.record.project_id == id);
        }

        let Some(kind) = state.kind.downloadable_content() else {
            return false;
        };
        let Ok(world) = self.resource_install_world(kind, target, cx) else {
            return false;
        };
        super::install::installed_content(target, kind, id, world)
    }

    fn resource_sheet(&self, cx: &App) -> Option<Sheet<'_>> {
        match self.resources.source() {
            ResourceSource::Modrinth => self.modrinth_sheet(cx),
            ResourceSource::CurseForge => self.curseforge_sheet(cx),
        }
    }

    fn modrinth_sheet(&self, cx: &App) -> Option<Sheet<'_>> {
        use crate::minecraft::modrinth::{ContentKind, ProjectType};
        use bamboo_ui_resources::modrinth_browser::*;

        let state = &self.resources.remote;
        let project = state.project()?;
        let kind = self.resources.kind.modrinth()?;
        let releases = release_lines(&state.versions, |version| Line {
            id: version.id.as_str().into(),
            name: &version.version_number,
            games: &version.game_versions,
            date: &version.date_published,
            channel: match version.version_type.as_str() {
                "beta" => Some("Beta"),
                "alpha" => Some("Alpha"),
                _ => None,
            },
            usable: true,
        });
        let shader = kind == ProjectType::Content(ContentKind::Shader);
        let picked = self.picked_modrinth_version().map(|version| Picked {
            id: version.id.clone(),
            compatibility: joined(
                version.loaders.iter().map(String::as_str),
                version.game_versions.iter().map(String::as_str),
            ),
            size: version.download_file(kind).map(|file| file.size),
            shader: shader.then(|| shader_requirement(version)),
            hint: shader.then(|| shader_hint(version)),
            issue: self.modrinth_issue(kind, version, cx),
            job: (kind == ProjectType::Pack)
                .then(|| self.pack_download(&version.id))
                .flatten(),
        });

        Some(Sheet {
            author: project.author.clone().unwrap_or_default(),
            tags: project_labels(project, kind)
                .into_iter()
                .map(str::to_owned)
                .collect(),
            source: "Modrinth",
            releases,
            picked,
        })
    }

    fn curseforge_sheet(&self, cx: &App) -> Option<Sheet<'_>> {
        let state = &self.resources.curseforge;
        let project = state.project()?;
        let releases = release_lines(&state.versions, |file| Line {
            id: file.id.to_string().into(),
            name: &file.name,
            games: &file.game_versions,
            date: &file.file_date,
            channel: None,
            usable: file.usable(),
        });
        let kind = self.resources.kind;
        let picked = self.curseforge_release().map(|file| Picked {
            id: file.id.to_string(),
            compatibility: file_label(&file.game_versions),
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
            author: authors.join(tr!("、")),
            tags: project
                .categories
                .iter()
                .map(|category| category.name.clone())
                .collect(),
            source: state.label(),
            releases,
            picked,
        })
    }

    pub(in crate::desktop) fn resource_keys(
        &mut self,
        event: &gpui_kit::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.detail.is_some()
            || event.is_held
            || event.keystroke.modifiers != Default::default()
            || self.frame.is_none()
            || self.blocked
            || GlobalState::is_in_deferred_context(cx)
        {
            return;
        }

        match event.keystroke.key.as_str() {
            "escape" if self.resources.filters_expanded => {
                self.resources.filters_expanded = false;
                self.page_focus.focus(window, cx);
                cx.notify();
            }
            _ if self.resources.filters_expanded
                || self.resources.query.focus_handle(cx).is_focused(window) =>
            {
                return;
            }
            "/" => self.resources.query.focus_handle(cx).focus(window, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    pub(in crate::desktop) fn resources_stage(
        &mut self,
        wings: Wings,
        chrome: Layout,
        exposure: crate::desktop::page_scaffold::PageExposure,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let scale = self.scale;
        let staged = self.staged;
        let (inset, span) = if staged {
            (wings.inset, wings.right)
        } else {
            (chrome.inset, chrome.inner())
        };
        let width = span / scale;
        let height = (chrome.height - chrome.header) / scale;
        let short = short_resource_page(chrome.height, scale);
        let docked = dock_filters(staged, width, height);
        if docked {
            self.resources.filters_expanded = false;
        }

        let gap = if short { SPACE_S1 } else { SPACE_S2 };
        let viewport = window.use_keyed_state("resource-results-viewport", cx, |_, _| {
            std::cell::Cell::new(None::<f32>)
        });
        let available = viewport.read(cx).get().unwrap_or(height);
        let layout = self.list_layout(width, available, short, scale, window, cx);
        let tabs = self.resource_categories(width, height, window, cx);
        let (title, title_width) =
            self.stage_title
                .slot(Route::Resources.title(), self.active, window, cx);
        let title_span = title_width + logical::SPACE_S2;
        let (show_title, search) = self.resource_search(
            width,
            (!staged).then_some(title_width),
            tabs.is_none(),
            docked,
            window,
            cx,
        );
        let sheet = FilterSheet::frame(
            "resource-filter-motion",
            self.resources.filters_expanded,
            window,
            cx,
        )
        .filter(|_| !docked)
        .map(|frame| self.resource_filter_sheet(frame, window, cx));
        let (panel, pages) = self.resource_results_panel(layout, viewport, cx);
        let plain = !staged && self.backdrop;
        let results = panel.when(plain, |el| el.bg(palette(cx).paper()).g2(Curve::Panel));
        let top = stage_top(chrome.compact);
        let bottom = stage_bottom(chrome.compact);
        let (inline, scene_title) = if staged {
            (None, Some(title))
        } else {
            (show_title.then_some(title), None)
        };
        let search = row()
            .gap(ui_length(SPACE_S2))
            .h(ui_length(BUTTON_LARGE))
            .children(inline)
            .child(search.flex_1().min_w_0().opacity(exposure.controls));
        let rise = if staged {
            exposure.rise()
        } else {
            ui_length(SPACE_S0)
        };
        let controls = column()
            .absolute()
            .right(px(inset))
            .w(px(span))
            .top(units(top) + rise)
            .bottom(units(bottom) - rise)
            .occlude()
            .gap(ui_length(gap))
            .child(search.flex_none())
            .children(tabs.map(|tabs| tabs.flex_none().opacity(exposure.controls)))
            .children(docked.then(|| {
                self.resource_filter_bar(width, window, cx)
                    .flex_none()
                    .opacity(exposure.controls)
            }))
            .child(results.opacity(exposure.controls))
            .children(pages.map(|pages| pages.opacity(exposure.controls)));

        let area = wings.scene_slot(chrome);
        let scene = staged.then(|| self.resource_market(area, cx).opacity(exposure.scene));
        let heading = staged.then(|| {
            row()
                .absolute()
                .left(px(area.x))
                .top(units(top))
                .w(px(area.width))
                .h(ui_length(BUTTON_LARGE))
                .justify_between()
                .gap(ui_length(SPACE_S2))
                .children(scene_title)
                .child(
                    self.market_target(area.width / scale - title_span, cx)
                        .opacity(exposure.scene),
                )
        });

        div()
            .relative()
            .size_full()
            .children(scene)
            .children(heading)
            .child(controls)
            .children(sheet)
    }

    fn list_layout(
        &self,
        width: f32,
        viewport: f32,
        short: bool,
        scale: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> ListLayout {
        let scroll = &self.resources.results_scroll;
        let layout = ListLayout {
            short,
            inner: width - 2. * ROW_INSET,
            viewport,
        };
        let measured = window.use_keyed_state("resource-row-height", cx, |_, _| 0_f32);
        let row_height = layout.row() * scale;
        if (row_height - measured.read(cx)).abs() > 0.01 {
            measured.update(cx, |value, _| *value = row_height);
            scroll.remeasure_items(0..scroll.item_count());
        }
        layout
    }

    fn resource_back(&self, cx: &Context<Self>) -> Option<Button> {
        let c = palette(cx);
        self.resources.origin.map(|origin| {
            let parent = if origin.tab == DetailTab::Mods {
                tr!("模组管理")
            } else {
                tr!("内容管理")
            };

            list::back("resource-back", parent, c).on_click(cx.listener(|_, _, _, cx| {
                cx.emit(ResourcesEvent::LeaveOrigin);
            }))
        })
    }

    fn resource_results_panel(
        &self,
        layout: ListLayout,
        viewport: Entity<std::cell::Cell<Option<f32>>>,
        cx: &Context<Self>,
    ) -> (Div, Option<Div>) {
        let state = &self.resources;
        let (mut pager, body) = if state.source() == ResourceSource::CurseForge {
            self.curseforge_results(layout, cx)
        } else {
            self.modrinth_results(layout, cx)
        };
        let body = if pager.is_none() && !state.searching() {
            div()
                .id("resource-notice")
                .flex_1()
                .min_h_0()
                .p(units(ROW_INSET))
                .child(body)
                .map(crate::design_system::elastic_viewport)
                .into_any_element()
        } else {
            state_feedback(state.results_shown, body).into_any_element()
        };
        // Keep the previous page while waiting. The accepted response determines
        // direction, so cancelled searches never advance the visible page.
        let page = pager.as_ref().map_or(Pagination::new(0, 0), |p| {
            Pagination::new(state.offset / p.page_size, p.total.div_ceil(p.page_size))
        });
        let page_id = format!(
            "results-{}-{}",
            state.kind as usize,
            state.source() as usize
        );
        let body = page.content(page_id, column().flex_1().min_h_0().gap_0().child(body));
        let hint = pager.as_mut().and_then(|pager| pager.hint.take());
        let feedback = self.pack_game_retry(cx);

        let scale = self.scale;
        let panel = column()
            .flex_1()
            .min_h_0()
            .gap_0()
            .occlude()
            .overflow_hidden()
            .children(hint.map(|hint| hint.p(units(ROW_INSET))))
            .children(feedback.map(|feedback| div().p(units(ROW_INSET)).child(feedback)))
            .child(body)
            // The last child is the list slot, even while a search or empty notice replaces it.
            .on_children_prepainted(move |children, window, cx| {
                if let Some(slot) = children.last() {
                    let height = f32::from(slot.size.height) / scale;
                    if viewport.read(cx).replace(Some(height)) != Some(height) {
                        window.request_animation_frame();
                    }
                }
            });
        let pages = if state.searching() {
            let controls = match state.pending_page {
                Some(page) => page
                    .pending("resource-page", false, cx)
                    .gap(ui_length(SPACE_S3)),
                None => skeleton::pagination(cx),
            };
            Some(filters::page_slot(layout.short, controls))
        } else {
            pager
                .filter(|p| p.total > p.page_size)
                .map(|pager| self.resource_pages(&pager, layout.short, cx))
        };
        (panel, pages)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn docking_requires_a_separate_instance_selector_and_room_for_the_bar() {
        let w = BREAKPOINT_FILTER_TWO_COLUMNS;
        let h = BREAKPOINT_RESOURCE_HEIGHT;
        assert!(!dock_filters(false, w, h + 1.));
        assert!(!dock_filters(true, w - 1., h + 1.));
        assert!(!dock_filters(true, w, h));
        assert!(dock_filters(true, w, h + 1.));
    }

    #[test]
    fn list_uses_complete_rows_above_the_pager() {
        for (height, short, rows) in [(246., true, 4.), (632., false, 9.)] {
            assert!((result_height(height, short) * rows - height).abs() < 0.001);
        }
        for short in [true, false] {
            let minimum = result_height(0., short);
            for height in 80..=1200 {
                let viewport = height as f32 + 0.25;
                let row = result_height(viewport, short);
                let count = viewport / row;
                assert!(row >= minimum);
                assert!((count - count.round()).abs() < 0.001);
            }
        }
    }

    #[test]
    fn rows_prioritize_the_filter_then_numeric_game_order() {
        let games = ["1.9", "26.1", "1.21.4", "1.21.11", "Forge"];
        let pick = |filter| latest_game(games.into_iter(), filter);
        assert_eq!(pick(None).as_deref(), Some("26.1"));
        assert_eq!(pick(Some("1.21.4")).as_deref(), Some("1.21.4"));
        assert_eq!(pick(Some("1.13")).as_deref(), Some("26.1"));
        assert_eq!(latest_game(["Client"].into_iter(), None), None);
    }

    #[test]
    fn versions_read_as_a_range() {
        assert_eq!(span(["1.21.4", "1.9", "1.20.1"]), "1.9 – 1.21.4");
        assert_eq!(span(["26.3"]), "26.3");
        assert_eq!(span([]), "—");
        assert_eq!(span(["1.20", "1.20"]), "1.20 – 1.20");
        assert_eq!(span(["1.20", "1.20-rc", "1.20.0"]), "1.20-rc – 1.20.0");
        assert_eq!(span(["24w40a", "24w39a", "24w40b"]), "24w40a – 24w40b");
    }

    #[test]
    fn file_tags_keep_only_games_and_known_loaders() {
        let tags = ["Client", "1.21.1", "fabric", "Quilt", "Server", "1.9"].map(String::from);
        assert_eq!(file_label(&tags), "Quilt · Minecraft 1.9 – 1.21.1");
        assert_eq!(joined(["fabric"], ["1.20.1"]), "Fabric · Minecraft 1.20.1");
        assert_eq!(
            joined(["unknown", "forge", "fabric"], []),
            "unknown / Forge · Minecraft —"
        );
    }
}
