//! One riverside list. Project versions expand underneath the selected result.
mod categories;
mod compact;
mod detail;

use super::actions::Project;
use super::*;
use crate::design_system::{ButtonMotion, animated_icon, status};
use crate::design_system::{Continuous as _, StatusTone, sized_icon};
use crate::desktop::home::Wings;
use crate::desktop::staging::field_face as filter_face;
use crate::desktop::staging::{
    LIST_TRACK, choose, filter_feedback, filter_menu, icon_duration, icon_ink, stage_title, units,
};
use crate::desktop::staging::{filter_menu_with, sheet_face, stage_hover};
use crate::desktop::widgets::menu::{Mark, Presentation};
use crate::i18n::Locale;
use bamboo_ui_home::layout::Layout;
use bamboo_ui_resources::modrinth_browser::Remote;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::{Focusable as _, WeakEntity, base::GlobalState};

const TOUCH: bool = cfg!(target_os = "android");
pub(super) const LIST_PAD: f32 = logical::SPACE_S2;
pub(super) const TRACK: f32 = LIST_TRACK;

struct Filters {
    source: Div,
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
    amount: f32,
    detail: f32,
}

impl ListLayout {
    fn row(self) -> f32 {
        if self.short { 56. } else { 64. }
    }

    fn inset(self) -> f32 {
        if self.short { 18. } else { 20. }
    }

    fn header(self) -> f32 {
        if self.short { 86. } else { 80. }
    }

    fn height(self) -> f32 {
        self.header() + self.detail + self.inset()
    }
}

pub(super) struct RowState {
    downloads: Option<u64>,
    installed: bool,
    loading: bool,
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

#[derive(Default)]
struct Expansion {
    selected: Option<usize>,
    started: Option<Instant>,
    height: f32,
    from: f32,
    start_height: f32,
    visible_height: f32,
}

// Only the selected item has a variable height. Anchor by its new index,
// so collapsing an earlier row never moves the selected row off screen.
fn row_anchor(index: usize, row: f32, y: f32) -> ListOffset {
    let top = (index as f32 * row - y).max(0.);
    let item_ix = ((top / row) as usize).min(index);
    ListOffset {
        item_ix,
        offset_in_item: px(top - item_ix as f32 * row),
    }
}

pub(super) fn latest_game<'a>(
    versions: impl Iterator<Item = &'a str>,
    filter: Option<&str>,
) -> Option<String> {
    versions
        .filter(|version| is_game(version))
        .max_by_key(|version| (Some(*version) == filter, version_order(version)))
        .map(str::to_owned)
}

pub(super) fn result_row(
    item: ResourceRow<'_>,
    state: RowState,
    cx: &App,
    owner: WeakEntity<AppShell>,
    project: Project,
) -> gpui_kit::Stateful<Div> {
    let c = palette(cx);
    let layout = state.layout;
    let open = item.selected;
    let compact = layout.inner < BREAKPOINT_RESOURCE_WIDTH;
    let tight = layout.inner < 520.;
    let height = if open { layout.header() } else { layout.row() };
    let inset = if open { layout.inset() } else { 12. };
    let side = if compact { 74. } else { 82. };
    let gap = if compact { 8. } else { 16. };
    let edge = if open { 52. } else { 40. };
    let install_width = if Locale::current() == Locale::English {
        84.
    } else {
        60.
    };
    let title_size = if open { 19. } else { 15. };
    let summary = item.summary.replace(['\n', '\r'], " ");
    let title = div()
        .truncate()
        .text_size(units(title_size))
        .line_height(ui_length(if open {
            TEXT_H2.line_height
        } else {
            TEXT_BODY.line_height
        }))
        .text_color(c.text)
        .font_weight(FontWeight::SEMIBOLD)
        .child(item.title.to_owned());
    let text = column()
        .flex_1()
        .min_w_0()
        .gap(ui_length(SPACE_MICRO))
        .child(title)
        .child(
            div()
                .text_size(ui_length(if open {
                    TEXT_BODY.size
                } else {
                    TEXT_LABEL.size
                }))
                .line_height(ui_length(TEXT_BODY.line_height))
                .text_color(c.text_muted)
                .when_else(
                    open,
                    |el| el.line_clamp(2).text_ellipsis(),
                    |el| el.truncate(),
                )
                .child(summary),
        );
    let mark = if item.remote_icon.is_none() && item.icon.is_none() {
        row()
            .size(units(edge))
            .justify_center()
            .bg(c.control_surface().blend(c.accent.opacity(0.08)))
            .g2(Curve::Control)
            .text_color(c.text_muted)
            .font_weight(FontWeight::SEMIBOLD)
            .child(item.title.trim().chars().take(1).collect::<String>())
    } else {
        resource_mark(item.remote_icon, item.icon, px(edge), cx)
    };
    let fit = column()
        .gap_0()
        .w(units(side))
        .flex_none()
        .children(state.game.map(|game| {
            div()
                .truncate()
                .text_color(c.text)
                .font_weight(FontWeight::MEDIUM)
                .text_size(ui_length(TEXT_BODY.size))
                .line_height(ui_length(TEXT_BODY.line_height))
                .child(game)
        }))
        .children(state.loader.map(|label| {
            div()
                .truncate()
                .text_color(c.text_muted)
                .text_size(ui_length(TEXT_CAPTION.size))
                .line_height(ui_length(TEXT_CAPTION.line_height))
                .child(label)
        }));
    let downloads = row()
        .w(units(side))
        .flex_none()
        .gap(ui_length(SPACE_S1))
        .text_size(ui_length(TEXT_LABEL.size))
        .text_color(c.text_muted)
        .children(state.downloads.map(|count| {
            row()
                .gap(ui_length(SPACE_S1))
                .child(sized_icon(IconName::Download, ICON_SMALL))
                .child(count_label(count))
        }));
    let content = row()
        .w_full()
        .h(units(height))
        .gap(units(gap))
        .pl(units(inset))
        .pr(units(if open {
            inset - 8.
        } else {
            12. + gap + install_width
        }))
        .child(mark.flex_none())
        .child(text)
        .when(!open && layout.inner >= 312., |el| el.child(fit))
        .when(!tight || open && layout.inner >= 280., |el| {
            el.child(downloads)
        });
    let quick = (!open).then(|| {
        let done = state.installed;
        let busy = state.loading;
        let owner = owner.clone();
        let project = project.clone();
        let label = tr_format!("安装 {}", item.title);
        let install =
            Button::animated(format!("quick-install-{}", item.id), label, 160, move |f| {
                let bg = c.surface.blend(c.accent.opacity(0.075 + 0.09 * f.hover));
                row()
                    .relative()
                    .top(px(f.depth))
                    .justify_center()
                    .w(units(install_width))
                    .h(ui_length(BUTTON_MEDIUM))
                    .bg(bg)
                    .g2(Curve::Control)
                    .text_size(ui_length(TEXT_BODY.size))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c.accent)
                    .map(|face| {
                        if busy {
                            face.child(sized_icon(IconName::Ellipsis, ICON_SMALL))
                        } else if done {
                            face.child(tr!("已安装"))
                        } else {
                            face.child(tr!("安装"))
                        }
                    })
            })
            .state(ButtonState::disabled_if(busy || done))
            .on_click(move |_, window, cx| {
                let _ = owner.update(cx, |view, cx| project.install(view, window, cx));
            });

        div()
            .absolute()
            .right(units(12.))
            .top(units((height - 36.) * 0.5))
            .block_mouse_except_scroll()
            .child(install)
    });
    let amount = layout.amount;
    let row_height = if open {
        layout.row() + (layout.height() - layout.row()) * amount
    } else {
        layout.row()
    };

    div()
        .id(item.id.to_owned())
        .relative()
        .w_full()
        .role(Role::ListItem)
        .h(units(row_height))
        .overflow_hidden()
        .when(open, |el| {
            el.bg(c.surface.blend(
                c.accent
                    .opacity(if c.canvas.l < 0.5 { 0.17 } else { 0.105 }),
            ))
            .g2(Curve::Panel)
        })
        .child(project.wrap(owner.clone(), &item, content))
        .children(quick)
        .children(open.then(|| {
            div()
                .absolute()
                .left(units(inset))
                .right(units(inset))
                .top(units(height))
                .opacity(amount.clamp(0., 1.))
                .child(Detail { owner, layout })
        }))
}

#[derive(IntoElement)]
struct Detail {
    owner: WeakEntity<AppShell>,
    layout: ListLayout,
}

impl gpui_kit::RenderOnce for Detail {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        self.owner
            .update(cx, |view, cx| view.resource_detail_panel(self.layout, cx))
            .unwrap_or_else(|_| div())
    }
}

impl AppShell {
    pub(super) fn stage_row_state(
        &self,
        layout: ListLayout,
        id: &str,
        downloads: Option<u64>,
        selected: bool,
        fit: (Option<String>, Option<&'static str>),
        cx: &App,
    ) -> RowState {
        RowState {
            downloads,
            installed: self.resource_installed(id, cx),
            loading: selected && self.resources.quick,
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

    // A pocket-height scene cannot display both filter rows, the first release and its action.
    pub(super) fn compact_resources(&self, window: &Window) -> bool {
        let size = window.viewport_size();
        let scale = self.appearance.ui_scale();
        !self.appearance.staged
            || f32::from(size.height) <= BREAKPOINT_RESOURCE_HEIGHT * scale
            || f32::from(size.width) < BREAKPOINT_RESOURCE_WIDTH * scale
    }

    pub(in crate::desktop) fn resource_keys(
        &mut self,
        event: &gpui_kit::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.is_held
            || event.keystroke.modifiers != Default::default()
            || self.overlay.is_some()
            || self.has_appearance_dialog()
            || GlobalState::is_in_deferred_context(cx)
            || self.resources.query.focus_handle(cx).is_focused(window)
        {
            return;
        }

        match event.keystroke.key.as_str() {
            "/" => self.resources.query.focus_handle(cx).focus(window, cx),
            "escape" if self.resources.filters_expanded => {
                self.resources.filters_expanded = false;
                self.page_focus.focus(window, cx);
                cx.notify();
            }
            "escape" if self.resources.source() == ResourceSource::Modrinth => {
                let Some(id) = self.resources.remote.project.clone() else {
                    return;
                };
                self.select_modrinth_project(id, false, window, cx);
                self.page_focus.focus(window, cx);
            }
            "escape" => {
                let Some(id) = self.resources.curseforge.project else {
                    return;
                };
                self.select_curseforge_project(id, false, window, cx);
                self.page_focus.focus(window, cx);
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    pub(in crate::desktop) fn resources_stage(
        &self,
        wings: Wings,
        chrome: Layout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let (inset, span) = if !self.appearance.staged {
            (chrome.inset, chrome.inner())
        } else {
            (wings.inset, wings.left)
        };
        // Compact chrome can shrink independently from content at large text scales.
        let scale = self.appearance.ui_scale();
        let width = span / scale;
        let compact = self.compact_resources(window) || width < BREAKPOINT_RESOURCE_INNER;
        let room = (chrome.height - chrome.header) / scale;
        let short = chrome.height / scale <= 760.;
        let gap = if short { 10. } else { 16. };
        self.resources.animate_wheel(window, cx);
        let layout = self.list_layout(width, short, scale, window, cx);
        let heading = if compact {
            self.compact_resource_bar(width, window, cx)
        } else {
            self.resource_heading(window, cx)
        };

        // Phones open the filters as a card, so the results stay in place.
        #[cfg(target_os = "android")]
        let sheet = (compact && self.resources.filters_expanded)
            .then(|| self.resource_filter_sheet(width, cx));
        #[cfg(not(target_os = "android"))]
        let sheet: Option<Div> = None;
        let show = !compact || !TOUCH && self.resources.filters_expanded;
        let filters_only = compact
            && show
            && (room < BREAKPOINT_FILTER_HEIGHT || width < BREAKPOINT_FILTER_ONE_COLUMN);
        let bar = show.then(|| {
            let bar = self.resource_filter_bar(width, compact, window, cx);
            // The touch top bar has no filter action. Keep the same clear button beside
            // the fields unless the separate Done row already provides it.
            if TOUCH && !filters_only && self.resources.filters_active(cx) {
                row()
                    .child(bar.min_w_0().flex_1())
                    .children(self.header_filters(cx))
            } else {
                bar
            }
        });
        let state = &self.resources;
        let offset = match state.source() {
            ResourceSource::CurseForge => state.curseforge.offset,
            ResourceSource::Modrinth => state.remote.offset,
        };
        let (slide, fade) = crate::desktop::page_scaffold::PageTurn::section(
            "resource-section",
            (state.kind as usize, state.source() as usize, offset),
            window,
            cx,
        );
        let (panel, pages) = if filters_only {
            let clear = state.filters_active(cx);
            let (reset, accept) = (
                Button::new("resource-reset", tr!("清除筛选"))
                    .tile()
                    .variant(ButtonVariant::Outline)
                    .state(ButtonState::disabled_if(!clear)),
                Button::new("resource-done", tr!("完成"))
                    .tile()
                    .variant(ButtonVariant::Primary),
            );
            let done = row()
                .justify_end()
                .child(reset.on_click(cx.listener(|view, _, window, cx| {
                    view.clear_resource_filters(window, cx);
                })))
                .child(accept.on_click(cx.listener(|view, _, window, cx| {
                    view.resources.filters_expanded = false;
                    view.page_focus.focus(window, cx);
                    cx.notify();
                })));
            (done, None)
        } else {
            self.resource_results_panel(layout, cx)
        };
        let panel = panel.children(pages);

        let content = column()
            .absolute()
            .left(px(inset))
            .w(px(span))
            // The scene claims touch drags before GPUI can turn a tap into a button click.
            .when(TOUCH, |column| column.occlude())
            .top(units(if short { 6. } else { 11. }))
            .bottom(units(if TOUCH && short {
                logical::SPACE_S3
            } else if room < BREAKPOINT_FILTER_HEIGHT {
                0.
            } else if short {
                16.
            } else {
                32.
            }))
            .gap(units(gap))
            .child(heading.flex_none())
            .children(bar.map(|bar| {
                if filters_only {
                    div()
                        .id("resource-filter-grid")
                        .min_h_0()
                        .overflow_y_scroll()
                        .child(bar.flex_none())
                        .into_any_element()
                } else {
                    bar.flex_none().into_any_element()
                }
            }))
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .child(panel.when(fade > 0. || slide != 0., |panel| {
                        panel
                            .relative()
                            .left(units(13. * slide))
                            .opacity(1. - 0.28 * fade)
                    }))
                    .children(sheet),
            );

        div()
            .relative()
            .size_full()
            .child(self.enter_from(content, -1., cx))
    }

    fn list_layout(
        &self,
        width: f32,
        short: bool,
        scale: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> ListLayout {
        let mut layout = ListLayout {
            short,
            inner: 0.,
            viewport: 0.,
            amount: 1.,
            detail: 0.,
        };
        layout.inner = width - LIST_PAD - TRACK - 2. * layout.inset();
        let state = &self.resources;
        let selected = match state.source() {
            ResourceSource::Modrinth => match &state.remote.results {
                Remote::Ready(page) => page
                    .hits
                    .iter()
                    .position(|p| Some(p.project_id.as_str()) == state.remote.project.as_deref()),
                _ => None,
            },
            ResourceSource::CurseForge => match &state.curseforge.results {
                Remote::Ready(page) => page
                    .data
                    .iter()
                    .position(|p| Some(p.id) == state.curseforge.project),
                _ => None,
            },
        };
        let scroll = &state.results_scroll;
        let track = window.use_keyed_state("resource-expansion", cx, |_, cx| {
            // Touchpads scroll the native list directly, bypassing our line-wheel animation.
            let track: WeakEntity<Expansion> = cx.weak_entity();
            let wheel = state.wheel.clone();
            scroll.set_scroll_handler(move |_, _, cx| {
                wheel.set(None);
                let _ = track.update(cx, |motion, _| motion.started = None);
            });
            Expansion::default()
        });
        layout.viewport = f32::from(scroll.viewport_bounds().size.height) / scale;
        if selected.is_some() {
            layout.detail = self.resource_detail_height(layout);
        }

        track.update(cx, |track, cx| {
            let changed = selected != track.selected;
            let viewport = scroll.viewport_bounds();
            let y = selected
                .and_then(|index| scroll.bounds_for_item(index))
                .map(|b| f32::from(b.top() - viewport.top()));
            if changed {
                if let Some(previous) = track.selected.filter(|i| *i < scroll.item_count()) {
                    // Escape can collapse a project while its footer is at the top of the list.
                    if selected.is_none() && scroll.logical_scroll_top().item_ix == previous {
                        scroll.scroll_to(ListOffset {
                            item_ix: previous,
                            offset_in_item: px(0.),
                        });
                    }
                    scroll.remeasure_items(previous..previous + 1);
                }
                track.selected = selected;
                track.started = None;
            }
            let Some(index) = selected else {
                return;
            };
            let height = layout.height() * scale;
            if changed || height != track.height {
                track.height = height;
                track.started = y.map(|_| Instant::now());
                track.from = y.unwrap_or(0.);
                track.start_height = if changed {
                    layout.row() * scale
                } else {
                    track.visible_height
                };
                if changed {
                    state.wheel.set(None);
                }
            }

            if scroll.is_scrollbar_dragging() || state.wheel.get().is_some() {
                track.started = None;
            }
            track.visible_height = height;
            if let Some(start) = track.started {
                let t = if cx.reduce_motion() {
                    1.
                } else {
                    crate::design_system::spring_phase(start.elapsed().as_secs_f32() / 0.22)
                };
                let row = layout.row() * scale;
                track.visible_height = track.start_height + (height - track.start_height) * t;
                layout.amount = (track.visible_height - row) / (height - row);
                let bottom = f32::from(viewport.size.height) - height;
                let end = if state.picker.expanded && bottom < 0. {
                    // Reveal both columns, keeping the disclosure button within reach.
                    bottom.max(-scale * (layout.header() - 5.))
                } else {
                    track.from.clamp(0., bottom.max(0.))
                };
                let y = track.from + (end - track.from) * t;
                scroll.scroll_to(row_anchor(index, layout.row() * scale, y));
                if t < 1. {
                    window.request_animation_frame();
                } else {
                    track.started = None;
                }
            }
        });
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

            Button::animated("resource-back", parent, icon_duration(200), move |f| {
                row()
                    .justify_center()
                    .size(ui_length(BUTTON_MEDIUM))
                    .mr(ui_length(SPACE_COMPACT))
                    .bg(c.surface.blend(stage_hover(c, f.hover)))
                    .g2(Curve::Control)
                    .text_color(icon_ink(c, f.hover))
                    .child(animated_icon(IconName::ArrowLeft, ICON_SMALL, f))
            })
            .on_click(cx.listener(|view, _, window, cx| {
                view.leave_resources_origin(window, cx);
            }))
        })
    }

    fn resource_heading(&self, window: &Window, cx: &Context<Self>) -> Div {
        let state = &self.resources;
        let c = palette(cx);
        let back = self.resource_back(cx);
        let kinds = {
            // The landscape can be nearly the same grey as a normal panel hover.
            let mut colors = c;
            colors.surface_hover =
                c.surface_hover
                    .blend(c.text.opacity(if c.canvas.l < 0.5 { 0.20 } else { 0.14 }));

            crate::desktop::staging::category_tabs(
                &self.kind_marker,
                "resource-kind",
                ResourceKind::ALL.map(|kind| (kind, kind.label().into(), kind_icon(kind))),
                state.kind,
                colors,
                if f32::from(window.viewport_size().width) / self.appearance.ui_scale() < 1240. {
                    [13., 6., 4.]
                } else {
                    [14., 13., 7.]
                },
                window,
                cx,
                |kind, button| {
                    button.on_click(cx.listener(move |view, _, window, cx| {
                        view.change_resource_kind(kind, window, cx);
                    }))
                },
            )
        };

        row()
            .gap_0()
            .children(back)
            .children((!self.bar_names_page()).then(|| {
                stage_title(tr!("资源"), cx).mr(ui_length(SPACE_S5)).when(
                    f32::from(window.viewport_size().height) / self.appearance.ui_scale() <= 760.,
                    |el| {
                        el.text_size(ui_length(TEXT_DISPLAY.size))
                            .line_height(ui_length(TEXT_DISPLAY.line_height))
                    },
                )
            }))
            .child(
                kinds
                    .id("resource-category-strip")
                    .role(Role::Group)
                    .aria_label(tr!("资源类型")),
            )
    }

    fn resource_results_panel(&self, layout: ListLayout, cx: &Context<Self>) -> (Div, Option<Div>) {
        let state = &self.resources;
        let c = palette(cx);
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
                .overflow_y_scroll()
                .p(ui_length(SPACE_COMPACT))
                .child(body)
                .into_any_element()
        } else {
            state_feedback(state.results_shown, body).into_any_element()
        };
        let hint = pager.as_mut().and_then(|pager| pager.hint.take());
        let feedback = self.pack_game_retry(cx);

        let panel = column()
            .flex_1()
            .min_h_0()
            .w_full()
            .gap_0()
            .when_else(
                TOUCH,
                |panel| crate::desktop::staging::subtle_material(panel, c.surface, 1., c),
                |panel| {
                    panel
                        .bg(if c.canvas.l < 0.5 {
                            c.surface
                        } else {
                            c.floating_surface()
                        })
                        .g2(Curve::Floating)
                        .shadow(vec![crate::desktop::home::shadow(
                            c.shadow.opacity(0.08),
                            16.,
                            44.,
                            0.,
                        )])
                },
            )
            .occlude()
            .overflow_hidden()
            .children(hint.map(|hint| hint.p(ui_length(SPACE_S3))))
            .children(feedback.map(|feedback| div().p(ui_length(SPACE_S3)).child(feedback)))
            .child(
                column()
                    .gap_0()
                    .flex_1()
                    .min_h_0()
                    .p(units(LIST_PAD))
                    .child(body),
            );
        let pages = pager
            .filter(|p| !layout.short || p.total > p.page_size)
            .map(|pager| self.resource_pages(&pager, layout.short, cx));
        (panel, pages)
    }

    fn resource_target_chip(&self, cx: &Context<Self>) -> AnyElement {
        let state = &self.resources;
        let current = state.target_id(cx);
        let name = state
            .target(&self.library, cx)
            .map_or_else(|| tr!("无可选实例").to_owned(), |item| item.name.clone());
        let label = if !self.appearance.staged {
            name
        } else {
            tr_format!("安装到 {name}", name = name)
        };
        let options = state.menu_items.targets.borrow().clone();
        let face = chip_face("resource-target-chip", label, false, cx);

        filter_menu(
            "resource-target",
            tr!("目标实例"),
            move |open| face(open).state(ButtonState::disabled_if(current.is_none())),
            options,
            current,
            &state.target,
        )
        .w_full()
        .into_any_element()
    }

    fn resource_game_chip(&self, cx: &Context<Self>) -> Div {
        let state = &self.resources;
        let game = state.search_game(&self.library, cx);
        let games = state.menu_items.games.borrow().clone();
        let all_games = games
            .iter()
            .take(2)
            .any(|item| item.value == GameFilter::All);
        let has_game = game.is_some();
        let game = filter_menu_with(
            "resource-game",
            tr!("游戏版本"),
            sheet_face(
                "resource-game-chip",
                game.unwrap_or_else(|| tr!("全部版本").to_owned()),
                has_game,
                has_game,
                cx,
            ),
            games,
            state.game_filter(cx),
            &state.game,
            Presentation::Versions(|filter| match filter {
                GameFilter::Exact(version) => Some(version.as_str()),
                _ => None,
            }),
        );
        let reset = if all_games {
            GameFilter::All
        } else {
            GameFilter::Follow
        };
        clearable(
            "clear-resource-game",
            tr!("清除版本筛选"),
            game,
            has_game,
            &state.game,
            reset,
            cx,
        )
    }

    fn resource_loader_chip(&self, cx: &Context<Self>) -> Div {
        let state = &self.resources;
        let loader = state.search_loader(&self.library, cx);
        let loaders = state.menu_items.loaders.borrow().clone();
        let all_loaders = loaders.iter().any(|item| item.value == LoaderFilter::All);
        let label = loader.map_or(tr!("全部加载器"), Loader::label);
        let menu = filter_menu_with(
            "resource-loader",
            tr!("目标模组加载器"),
            sheet_face(
                "resource-loader-chip",
                label,
                loader.is_some(),
                loader.is_some(),
                cx,
            ),
            loaders,
            state.loader_filter(cx),
            &state.loader,
            Presentation::Icons(|choice| match choice.value {
                LoaderFilter::Exact(loader) => Mark::loader(Some(loader)),
                LoaderFilter::Follow => Mark::Glyph(IconName::Layers),
                _ => Mark::loader(None),
            }),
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
    }

    fn resource_filters(&self, cx: &Context<Self>) -> Filters {
        let state = &self.resources;
        let curseforge = state.source() == ResourceSource::CurseForge;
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
            sheet_face("resource-source-chip", source, false, false, cx),
            state.menu_items.sources.borrow().clone(),
            state.source(),
            &state.source,
        );
        let game = self.resource_game_chip(cx);
        let loader_chip = matches!(state.kind, ResourceKind::Pack | ResourceKind::Mod)
            .then(|| self.resource_loader_chip(cx));
        let category = if curseforge {
            let kind = bamboo_ui_resources::curseforge_browser::project_type(state.kind);
            let options = state.curseforge.choices(kind);
            self.category_menu(
                options,
                &state.curseforge.category,
                categories::curseforge,
                cx,
            )
        } else {
            let options = state.menu_items.categories.borrow().clone();
            self.category_menu(options, &state.category, categories::modrinth, cx)
        };
        let sorted = sort != Sort::Relevance;
        let order = filter_menu(
            "resource-sort",
            tr!("排序"),
            sheet_face("resource-sort-chip", tr!(sort.label()), sorted, sorted, cx),
            Sort::choices(&Sort::MODRINTH),
            sort,
            &state.sort,
        );

        let order = clearable(
            "clear-resource-sort",
            format!("{} · {}", tr!("清除筛选"), tr!("排序")),
            order,
            sorted,
            &state.sort,
            Sort::Relevance,
            cx,
        );

        Filters {
            source,
            game,
            loader: loader_chip,
            category,
            order,
        }
    }

    #[cfg(target_os = "android")]
    fn resource_filter_sheet(&self, width: f32, cx: &Context<Self>) -> Div {
        let state = &self.resources;
        let Filters {
            source,
            game,
            loader,
            category,
            order,
        } = self.resource_filters(cx);
        let target = state.kind != ResourceKind::Pack
            && compact::Toolbar::fit(width, state.origin.is_some(), true).target == 0.;
        let import =
            (state.kind == ResourceKind::World).then(|| div().child(self.world_import_menu(cx)));
        let target = target.then(|| div().child(self.resource_target_chip(cx)));
        let fields = [Some(source), Some(game), loader, Some(category), import]
            .into_iter()
            .chain([Some(order), target])
            .flatten()
            .map(|field| field.w_full());

        crate::desktop::staging::filter_sheet(
            fields,
            state.filter_count(cx) > 0,
            cx.listener(|view, _: &gpui_kit::ClickEvent, window, cx| {
                // Reset the choices counted by the badge. The search is outside this sheet.
                view.resources.set_filter_choices_default(window, cx);
                view.resources.refresh_options(&view.library, window, cx);
                view.refresh_resource_results(SearchAction::Browse, window, cx);
            }),
            cx.listener(|view, _: &gpui_kit::ClickEvent, window, cx| {
                view.resources.filters_expanded = false;
                view.page_focus.focus(window, cx);
                cx.notify();
            }),
            cx,
        )
    }

    fn resource_filter_bar(
        &self,
        width: f32,
        compact: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let Filters {
            source,
            game,
            loader: loader_chip,
            category,
            order,
        } = self.resource_filters(cx);
        let state = &self.resources;
        let world = state.kind == ResourceKind::World;
        let gap = ui_length(SPACE_S2);
        let count = if loader_chip.is_some() || world {
            5.
        } else {
            4.
        };
        let fields = if compact {
            let columns = if width < BREAKPOINT_FILTER_ONE_COLUMN {
                1
            } else if width < BREAKPOINT_FILTER_TWO_COLUMNS {
                2
            } else {
                3
            };
            div().w_full().grid().grid_cols(columns)
        } else {
            row()
        };
        let field = || {
            div().min_w_0().when_else(
                compact,
                |el| el.h(ui_length(BUTTON_MEDIUM)),
                |el| el.flex_1(),
            )
        };
        let filters = fields
            .gap(gap)
            .child(field().child(source.w_full()))
            .child(field().child(game.w_full()))
            .children(loader_chip.map(|menu| field().child(menu.w_full())))
            .child(field().child(category))
            .children(world.then(|| field().child(self.world_import_menu(cx))))
            .child(field().child(order.w_full()));
        if compact {
            let target = state.kind != ResourceKind::Pack
                && compact::Toolbar::fit(width, state.origin.is_some(), true).target == 0.;
            return filters.children(target.then(|| field().child(self.resource_target_chip(cx))));
        }
        let target = (state.kind != ResourceKind::Pack).then(|| self.resource_target_chip(cx));
        let field = if Locale::current() == Locale::English {
            154.
        } else {
            134.
        };
        let space = f32::from(SPACE_S2);
        let target_width = if target.is_some() { 184. + space } else { 0. };
        let filters_width = (field + space) * count - space;
        let stacked = width < filters_width + space + target_width + 160.;
        let search_width = width - target_width - if stacked { 0. } else { filters_width + space };
        let hint = !TOUCH
            && search_width > 215.
            && state.query.read(cx).value().is_empty()
            && !state.query.focus_handle(cx).is_focused(window);
        let c = palette(cx);
        let search = div().relative().flex_1().min_w_0().child(search_field_on(
            "resource-query",
            tr!("搜索"),
            false,
            &state.query,
            c.floating_surface(),
            cx,
        ));
        let search = search.when(hint, |el| {
            el.child(crate::desktop::staging::search_shortcut(c))
        });
        let primary = row()
            .gap(gap)
            .child(search)
            .children(target.map(|menu| div().w(ui_length(METRIC_RESOURCE_TARGET)).child(menu)));

        if stacked {
            column().gap(gap).child(primary).child(filters.w_full())
        } else {
            primary.child(filters.w(units(filters_width)).flex_none())
        }
    }

    fn category_menu<T: Clone + PartialEq + 'static>(
        &self,
        options: impl AsRef<[Choice<Option<T>>]> + 'static,
        field: &Entity<SelectFieldState<Option<T>>>,
        icon: fn(&Choice<Option<T>>) -> Mark,
        cx: &Context<Self>,
    ) -> Div {
        let current = field.read(cx).selected_value().cloned().flatten();
        let label = options
            .as_ref()
            .iter()
            .find(|item| item.value == current && current.is_some())
            .map_or_else(|| tr!("全部分类").into(), Choice::text);
        let active = current.is_some();

        let menu = filter_menu_with(
            "resource-category",
            tr!("分类"),
            sheet_face("resource-category-chip", label, active, active, cx),
            options,
            current,
            field,
            Presentation::Icons(icon),
        );
        let menu = clearable(
            "clear-resource-category",
            format!("{} · {}", tr!("清除筛选"), tr!("分类")),
            menu,
            active,
            field,
            None,
            cx,
        );
        menu.w_full()
    }

    fn resource_pages(&self, pager: &ResourcePager, short: bool, cx: &Context<Self>) -> Div {
        let c = palette(cx);
        let size = pager.page_size;
        let last = pager.total.div_ceil(size).max(1);
        let page = pager.offset / size + 1;
        let end = (pager.offset + size).min(pager.total);
        let curve = Curve::Chip;
        let step = |id: &'static str, label: &'static str, glyph, target: Option<usize>| {
            let face = move |f: ButtonMotion| {
                row()
                    .justify_center()
                    .size(ui_length(METRIC_PAGE_STEP))
                    .bg(stage_hover(c, f.hover))
                    .g2(curve)
                    .text_color(if target.is_some() {
                        icon_ink(c, f.hover)
                    } else {
                        c.text.opacity(0.3)
                    })
                    .child(animated_icon(glyph, ICON_SMALL, f))
            };
            let Some(target) = target else {
                return face(ButtonMotion::default()).into_any_element();
            };

            Button::animated(id, label, icon_duration(160), face)
                .focus_curve(curve)
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.turn_resource_page(target, window, cx);
                }))
                .into_any_element()
        };
        let start = page.saturating_sub(1).min(last.saturating_sub(2)).max(1);
        let numbers = (start..=last).take(3).map(|number| {
            let active = number == page;
            let label = tr_format!("第 {number} 页", number = number);

            Button::animated(("resource-page", number), label, 160, move |f| {
                row()
                    .justify_center()
                    .min_w(ui_length(METRIC_PAGE_STEP))
                    .h(ui_length(METRIC_PAGE_STEP))
                    .px(ui_length(SPACE_TIGHT))
                    .bg(if active {
                        c.surface_selected
                    } else {
                        stage_hover(c, f.hover)
                    })
                    .g2(Curve::Chip)
                    .text_size(ui_length(TEXT_LABEL.size))
                    .text_color(if active { c.accent } else { c.text })
                    .child(number.to_string())
            })
            .focus_curve(Curve::Chip)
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
            .h(ui_length(if TOUCH && short {
                METRIC_LIST_DENSE
            } else if short {
                METRIC_PANEL_ROW
            } else {
                METRIC_RESOURCE_FOOTER
            }))
            .px(ui_length(SPACE_S5))
            .gap(ui_length(SPACE_S1))
            .border_t(STROKE_DIVIDER)
            .border_color(c.border)
            .child(
                TEXT_CAPTION
                    .apply(muted(summary, cx))
                    .flex_1()
                    .min_w_0()
                    .truncate(),
            )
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
    label: impl Into<SharedString>,
    menu: Div,
    active: bool,
    field: &Entity<SelectFieldState<T>>,
    reset: T,
    cx: &Context<AppShell>,
) -> Div {
    let c = palette(cx);
    let field = field.clone();

    if !active {
        return menu;
    }

    let clear = Button::animated(id, label, icon_duration(160), move |f| {
        row()
            .justify_center()
            .h(ui_length(TOOLBAR_FIELD_HEIGHT))
            .w(ui_length(BUTTON_MEDIUM))
            .bg(filter_feedback(c, f.tint, f.depth))
            .g2(Curve::Right)
            .text_color(c.text_muted.blend(c.text.opacity(f.tint)))
            .child(animated_icon(IconName::X, ICON_INLINE, f))
    })
    .focus_inside(Curve::Right)
    .on_click(cx.listener(move |view, event, window, cx| {
        // The clear button disappears. Keep shortcuts routed to the visible page.
        if matches!(event, gpui_kit::ClickEvent::Keyboard(_)) {
            window.focus_prev(cx);
        } else {
            view.page_focus.focus(window, cx);
        }
        choose(&field, &reset, window, cx);
    }));
    row()
        .gap_0()
        .bg(if TOUCH {
            c.surface_selected
        } else {
            c.floating_surface()
        })
        .g2(Curve::Control)
        .child(menu.flex_1())
        .child(clear)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expanded_row_only_scrolls_as_far_as_needed() {
        let anchor = row_anchor(14, 56., 120.);
        assert_eq!(anchor.item_ix, 11);
        assert_eq!(anchor.offset_in_item, px(48.));
        assert_eq!(row_anchor(0, 64., 240.), ListOffset::default());
        assert_eq!(row_anchor(1, 64., 0.).item_ix, 1);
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
