mod autosave;
mod card;
mod content;
mod desk;
pub(super) mod export;
mod health;
#[cfg(not(target_os = "android"))]
mod incoming;
mod lan;

mod library;
mod management;
mod menu;
#[cfg(target_os = "android")]
mod mobile;
mod mods;
mod organize;
mod panel;
mod preferences;
mod preview;
mod recovery;
mod rows;
mod safe;
#[cfg(not(target_os = "android"))]
mod shortcut;

mod stage;
pub(super) mod storage;
mod strip;
mod tools;
use tools::ToolPanel;

mod touch;

mod transfer;

use crate::design_system::{Continuous, Curve};
use std::collections::{HashMap, HashSet};

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Context, Div, Entity, FocusHandle, Focusable as _, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, ScrollHandle, StatefulInteractiveElement as _, Styled as _, Window,
    div, px, relative,
};

use crate::design_system::{
    Button, ButtonState, ButtonVariant, Choice, ControlSize, IconName, InputState, StatusTone,
    palette, status, tokens::*,
};

use bamboo_ui_instances::rows::Grid;

use super::{
    app_shell::{AppShell, Route},
    catalog::{Loader, ResourceKind},
    instance_icons::IconTarget,
    launch::history::HistoryPage,
    model::{Instance, ItemId},
    page_scaffold::{PageMotion, PageScaffold},
    store,
    widgets::{
        InstanceForm, column, empty, input, instance_icon_mark, muted, reset_scroll, row, select,
    },
};
use content::ContentPage;
use mods::ModPage;

pub(super) use bamboo_ui_instances::InstanceList;
use bamboo_ui_instances::{Order, Scope, loader_choices, version_choices};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LibraryBack {
    Filters,
    Selection,
    Search,
}

impl LibraryBack {
    // Selection operates on the filtered list. Keep that list intact until selection ends.
    fn top(filters: bool, selection: bool, search: bool) -> Option<Self> {
        if filters {
            Some(Self::Filters)
        } else if selection {
            Some(Self::Selection)
        } else if search {
            Some(Self::Search)
        } else {
            None
        }
    }
}

pub(super) fn new_list(
    instances: &[Instance],
    window: &mut Window,
    cx: &mut Context<AppShell>,
) -> InstanceList {
    let query = input("搜索实例", window, cx, AppShell::instance_filter_changed);
    let versions = version_choices(instances);
    let loaders = loader_choices(instances);
    let orders = vec![
        Choice::localized(Order::Default, "默认排序"),
        Choice::localized(Order::Name, "实例名称"),
        Choice::localized(Order::Recent, "最近游玩"),
        Choice::localized(Order::Version, "游戏版本"),
    ];
    let choices = bamboo_ui_instances::LibraryChoices {
        versions: versions.clone().into(),
        loaders: loaders.clone().into(),
        orders: orders.clone().into(),
    };

    let version = select(versions, None, window, cx, |view, _, cx| {
        view.instance_filter_changed(cx);
    });
    let loader = select(loaders, None, window, cx, |view, _, cx| {
        view.instance_filter_changed(cx);
    });
    let order = select(orders, Order::Default, window, cx, |view, _, cx| {
        view.instance_filter_changed(cx);
    });

    InstanceList {
        choices,
        order,
        preview: None,
        picked: None,
        result_count: 0,
        reveal_home: false,

        page_anchor: 0,
        scope: Scope::All,
        organizer: organize::new_organizer(instances, window, cx),
        query,
        version,
        loader,
        grid_scroll: ScrollHandle::new(),
        create_focus: cx.focus_handle(),
        export_focus: cx.focus_handle(),
        multi_select: false,
        stroke: None,

        filters_open: false,

        search_open: false,
        selected: HashSet::new(),
        deduplicating: false,
        row_focus: instances
            .iter()
            .map(|item| (item.id, cx.focus_handle()))
            .collect(),
    }
}

pub(super) use bamboo_ui_model::DetailTab;

pub(super) struct PendingSave {
    show_busy: bool,
    #[cfg(not(target_os = "android"))]
    _delay: gpui_kit::Task<()>,
    pub(super) name: String,
    changed: bool,
    pub(super) launch_requested: Option<super::launch::Overrides>,
    #[cfg(not(target_os = "android"))]
    pub(super) task: gpui_kit::Task<()>,
}

pub(super) struct InstanceDetail {
    instance: Option<ItemId>,
    pub origin: Route,
    pub(super) back_focus: FocusHandle,
    pub(super) pack_update_focus: FocusHandle,
    pub(super) tab: DetailTab,
    /// The phone scene is open without its panels. The current view keeps its state.
    tabs: crate::desktop::staging::TabViewport,
    pub(super) scroll: ScrollHandle,
    mods: ModPage,
    tool: Option<tools::Tool>,
    tool_closing: bool,
    tool_list_scroll: ScrollHandle,
    tool_focus: FocusHandle,
    tool_triggers: Vec<FocusHandle>,
    lan_scroll: ScrollHandle,
    health: Option<health::State>,
    lan: Option<lan::Panel>,
    safe_launch: Option<crate::minecraft::launch::safe::Exclusions>,
    #[cfg(any(target_os = "linux", windows))]
    shortcut: Option<shortcut::Draft>,
    recovery: Option<recovery::Page>,
    storage: Option<storage::Page>,
    content: ContentPage,
    pub(super) logs: HistoryPage,
    pub(super) settings: HashMap<ItemId, InstanceForm>,
    pub(super) saving: HashMap<ItemId, PendingSave>,
    pub(super) removing: HashMap<ItemId, gpui_kit::Task<()>>,
    pending_edits: HashMap<ItemId, gpui_kit::Task<()>>,
}

impl InstanceDetail {
    pub(super) fn is_editing(&self, id: ItemId) -> bool {
        self.instance == Some(id) && self.tab == DetailTab::Settings
    }

    pub(super) fn new(window: &mut Window, cx: &mut Context<AppShell>) -> Self {
        Self {
            origin: Route::Instances,
            instance: None,
            back_focus: cx.focus_handle(),
            pack_update_focus: cx.focus_handle(),
            tab: DetailTab::Settings,

            tabs: Default::default(),
            scroll: ScrollHandle::new(),
            mods: ModPage::new(window, cx),
            tool: None,
            tool_closing: false,
            tool_list_scroll: ScrollHandle::new(),
            tool_focus: cx.focus_handle().tab_stop(false),
            tool_triggers: tools::Tool::all().map(|_| cx.focus_handle()).collect(),
            lan_scroll: ScrollHandle::new(),
            health: None,
            lan: None,
            safe_launch: None,
            #[cfg(any(target_os = "linux", windows))]
            shortcut: None,
            recovery: None,
            storage: None,
            content: ContentPage::new(window, cx),
            logs: HistoryPage::default(),
            settings: HashMap::new(),
            saving: HashMap::new(),
            removing: HashMap::new(),
            pending_edits: HashMap::new(),
        }
    }
}

impl AppShell {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    fn dedup_targets(&self) -> impl Iterator<Item = &std::path::PathBuf> {
        self.library.instances.iter().filter_map(|instance| {
            if instance.shared_directory.is_some()
                || !self.instance_list.selected.contains(&instance.id)
            {
                return None;
            }

            instance.directory.as_ref()
        })
    }

    #[cfg(any(target_os = "linux", target_os = "android"))]
    fn deduplicate_mods(&mut self, cx: &mut Context<Self>) {
        let directories: Vec<_> = self.dedup_targets().cloned().collect();
        if self.instance_list.deduplicating || directories.len() < 2 {
            return;
        }

        self.instance_list.deduplicating = true;
        cx.notify();
        cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { store::deduplicate(directories) })
                .await;
            let _ = view.update(cx, |view, cx| {
                view.instance_list.deduplicating = false;
                let (tone, message) = match result {
                    Ok(report) if report.skipped_files > 0 => (
                        StatusTone::Warning,
                        tr_format!(
                            "已共享 {} 个模组文件的数据块，{} 个无法共享",
                            report.shared_files,
                            report.skipped_files
                        ),
                    ),
                    Ok(report) if report.shared_files > 0 => (
                        StatusTone::Success,
                        tr_format!("已共享 {} 个模组文件的数据块", report.shared_files),
                    ),
                    Ok(_) => (
                        StatusTone::Neutral,
                        tr!("所选隔离实例中没有可去重的模组文件").into(),
                    ),
                    Err(error) => (
                        StatusTone::Danger,
                        tr_format!("模组去重未完成：{error:#}", error = error),
                    ),
                };
                view.show_notice(message, tone, cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn clear_instance_filters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.instance_list.clear(window, cx);
        self.instance_filter_changed(cx);
    }

    fn instance_filter_changed(&mut self, cx: &mut Context<Self>) {
        let list = &mut self.instance_list;

        list.stroke = None;
        list.page_anchor = 0;
        if !list.selected.is_empty() {
            let matching: HashSet<_> = {
                let matches = list.filter(cx);

                self.library
                    .instances
                    .iter()
                    .filter(|item| matches(item))
                    .map(|item| item.id)
                    .collect()
            };
            list.selected.retain(|id| matching.contains(id));
        }

        list.reset_scroll();
        cx.notify();
    }

    fn pick_library_instance(&mut self, id: ItemId, cx: &mut Context<Self>) {
        self.instance_list.picked = Some(id);
        self.select_home_instance(id, cx);
        cx.notify();
    }

    fn activate_instance(&mut self, id: ItemId, window: &mut Window, cx: &mut Context<Self>) {
        if !self.instance_list.multi_select {
            // The strip can preview the saved home or a filtered result before the first pick.
            let selects = self.library_measure(window, 0).strip > 0.
                && self.instance_list.picked != Some(id)
                && self
                    .library
                    .instance(id)
                    .is_some_and(|item| super::home::is_playable(&self.library, item));
            if selects {
                self.pick_library_instance(id, cx);
            } else {
                self.open_detail(id, window, cx);
            }
            return;
        }

        if !self
            .library
            .instance(id)
            .is_some_and(|item| item.directory.is_some())
        {
            return;
        }

        let selected = &mut self.instance_list.selected;
        if !selected.remove(&id) {
            selected.insert(id);
        }

        cx.notify();
    }

    /// Each toolbar brings its own trigger. The ways to import are the same everywhere.
    fn instance_import_entries(
        &self,
        cx: &Context<Self>,
    ) -> impl FnOnce(bamboo_ui_widgets::menu::Handle, &App) -> Vec<bamboo_ui_widgets::menu::Item>
    + 'static
    + use<> {
        use crate::desktop::widgets::menu;
        #[derive(Clone, Copy)]
        enum Source {
            Local(bool),
            Lan,
            Browse,
        }
        let owner = cx.weak_entity();

        move |popup, cx| {
            [
                (tr!("导入实例"), IconName::Download, Source::Local(true)),
                (tr!("导入整合包"), IconName::Package, Source::Local(false)),
                (tr!("从局域网接收"), IconName::Network, Source::Lan),
                (tr!("下载整合包"), IconName::Search, Source::Browse),
            ]
            .into_iter()
            .enumerate()
            .map(|(i, (label, glyph, import))| {
                let owner = owner.clone();
                menu::entry(
                    i,
                    label,
                    glyph,
                    false,
                    popup.clone(),
                    cx,
                    move |window, cx| {
                        let _ = owner.update(cx, |view, cx| match import {
                            Source::Local(directory) => {
                                view.pick_instance_source(directory, window, cx)
                            }
                            Source::Lan => view.open_lan_import(window, cx),
                            Source::Browse => {
                                view.browse_resources(ResourceKind::Pack, None, window, cx)
                            }
                        });
                    },
                )
            })
            .collect()
        }
    }

    fn no_instances(&self, height: gpui_kit::Pixels, cx: &Context<Self>) -> Div {
        let import = Button::labeled_icon("empty-import", tr!("导入实例"), IconName::Download)
            .tile()
            .variant(ButtonVariant::Outline)
            .on_click(cx.listener(|view, _, window, cx| {
                view.pick_instance_source(true, window, cx);
            }));
        let browse = Button::labeled_icon("empty-browse", tr!("下载整合包"), IconName::Search)
            .tile()
            .variant(ButtonVariant::Outline)
            .on_click(cx.listener(|view, _, window, cx| {
                view.browse_resources(ResourceKind::Pack, None, window, cx);
            }));

        let scene = (height > COMPACT_HEADER_HEIGHT * self.appearance.ui_scale()).then(|| {
            bamboo_ui_home::thumbnail::Thumbnail {
                card_shadow: false,
                id: "empty-library-scene".into(),
                world: self.library_world(),
                night: super::home::night(cx),
                scale: 1.,
                shift: 0.,
            }
        });

        column()
            .w_full()
            .min_h(height)
            .items_center()
            .justify_center()
            .text_center()
            .gap(SPACE_S3)
            .py(SPACE_S4)
            .children(scene.map(|scene| {
                div()
                    .relative()
                    .w(height * 0.42)
                    .h(height * 0.3)
                    .mb(SPACE_S2)
                    .child(scene)
            }))
            .child(
                div()
                    .text_size(ui_length(TEXT_H2.size))
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .child(tr!("还没有实例")),
            )
            .child(muted(
                tr!("还没有实例。可以新建、导入实例或下载整合包。"),
                cx,
            ))
            .child(
                row()
                    .flex_wrap()
                    .justify_center()
                    .gap(SPACE_S3)
                    .pt(SPACE_S2)
                    .child(
                        self.new_instance_button("empty-create", ButtonVariant::Primary, cx)
                            .track_focus(&self.instance_list.create_focus),
                    )
                    .child(import)
                    .child(
                        Button::labeled_icon("empty-lan", tr!("从局域网接收"), IconName::Network)
                            .tile()
                            .variant(ButtonVariant::Outline)
                            .on_click(
                                cx.listener(|view, _, window, cx| view.open_lan_import(window, cx)),
                            ),
                    )
                    .child(browse),
            )
    }

    /// The number of results, or of selected instances. The phone bar shows it.
    pub(super) fn instance_count_label(&self, _cx: &Context<Self>) -> String {
        let list = &self.instance_list;
        if list.multi_select {
            return tr_format!("已选 {marked} 项", marked = list.selected.len());
        }

        list.result_count.to_string()
    }

    pub(super) fn instances_page(
        &mut self,
        height: gpui_kit::Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PageScaffold {
        let home = self.home_current().map(|item| item.id);
        let list = &mut self.instance_list;
        if !window.is_window_active()
            || self.overlay.is_some()
            || !list.multi_select
            || list.reveal_home
            || list
                .stroke
                .as_ref()
                .is_some_and(|s| s.viewport != window.viewport_size())
        {
            list.stroke = None;
        }
        let reveal = std::mem::take(&mut list.reveal_home);

        // Nothing to search, group or select yet. The page offers its actions once.
        if self.library.instances.is_empty() && self.instance_export.is_none() {
            list.preview = None;
            list.picked = None;
            list.result_count = 0;
            return PageScaffold::new("instances-page", Route::Instances.title(), SPACE_S5)
                .headerless()
                .body_bottom(SPACE_S0)
                .body(
                    self.no_instances(height, cx)
                        .opacity(self.relay.exposure(Route::Instances).scene),
                );
        }

        let mut visible: Vec<_> = {
            let matches = list.filter(cx);

            self.library
                .instances
                .iter()
                .enumerate()
                .filter(|(_, item)| matches(item))
                .collect()
        };

        list.organizer.sort(
            &mut visible,
            list.order
                .read(cx)
                .selected_value()
                .copied()
                .unwrap_or_default(),
        );
        let results = visible.len();
        list.result_count = results;
        // The strip follows the filtered library. Paging only changes the visible islands.
        list.preview = preview::for_results(&visible, home, &self.library);
        list.picked = preview::retained_pick(list.picked, list.preview, self.library.home);
        if reveal && let Some(index) = visible.iter().position(|(_, item)| Some(item.id) == home) {
            list.page_anchor = index;
            list.reset_scroll();
        }

        let group = list.organizer.filter.read(cx).selected_value();
        let updates = self
            .library
            .instances
            .iter()
            .filter(|item| list.organizer.matches(item.id, group) && item.has_mod_updates())
            .count();

        let grid = if let Some(stroke) = &list.stroke {
            stroke.grid
        } else {
            self.library_measure(window, updates)
        };
        let list = &mut self.instance_list;
        let anchor = list.stroke.as_ref().map_or(list.page_anchor, |s| s.anchor);
        let range = grid.range(anchor, results);
        let current = list.picked.filter(|_| grid.strip > 0.);

        // A running export keeps its entry after the selection ends.
        let selecting = list.multi_select || self.instance_export.is_some();
        let mode = library::SelectionMode::frame(list.multi_select, window, cx);
        let actions = selecting.then(|| self.selection_actions(&visible, cx));

        let ids: Vec<_> = visible[range.clone()]
            .iter()
            .map(|(_, item)| item.id)
            .collect();
        if self.route == Route::Instances {
            self.home.sync_island_selection(&ids, current, window, cx);
        }
        let page = self.library_page(
            grid,
            [range.start, results, updates],
            mode,
            actions,
            &visible,
            window,
            cx,
        );
        PageScaffold::new("instances-page", Route::Instances.title(), SPACE_S0)
            .gutter(px(grid.padding))
            .headerless()
            .fixed_body()
            .body_bottom(SPACE_S0)
            .body(page)
    }

    /// Keep the same footprint when selection replaces the regular toolbar actions.
    fn selection_actions(&self, visible: &[(usize, &Instance)], cx: &Context<Self>) -> Div {
        let list = &self.instance_list;
        let selectable: Vec<_> = visible
            .iter()
            .filter(|(_, item)| item.directory.is_some())
            .map(|(_, item)| item.id)
            .collect();
        let marked = selectable
            .iter()
            .filter(|id| list.selected.contains(id))
            .count();
        #[cfg(any(target_os = "linux", target_os = "android"))]
        let dedup_targets = list
            .multi_select
            .then(|| self.dedup_targets().take(2).count());
        #[cfg(not(any(target_os = "linux", target_os = "android")))]
        let dedup_targets = None;
        let selection = bamboo_ui_instances::toolbar::Selection {
            selecting: list.multi_select,
            selectable: selectable.len(),
            marked,
            compact: self.appearance.compact,
            exporting: self.instance_export.is_some(),
            deduplicating: list.deduplicating,
            dedup_targets,
        };

        selection.render(
            &list.export_focus,
            bamboo_ui_widgets::Dispatch::new(cx, Self::toolbar_action),
            cx.listener(move |view, checked, _, cx| {
                if *checked {
                    view.instance_list
                        .selected
                        .extend(selectable.iter().copied());
                } else {
                    view.instance_list.selected.clear();
                }
                cx.notify();
            }),
        )
    }

    fn toolbar_action(
        &mut self,
        action: bamboo_ui_instances::toolbar::Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use bamboo_ui_instances::toolbar::Action;
        match action {
            Action::Search(true) => self.open_instance_search(window, cx),
            Action::Search(false) => {
                self.close_instance_search(window, cx);
            }
            Action::Done => {
                self.exit_instance_multi_select(cx);
            }
            Action::Deduplicate => {
                #[cfg(any(target_os = "linux", target_os = "android"))]
                self.deduplicate_mods(cx);
            }
            Action::Export => self.review_instance_exports(window, cx),
        }
    }

    fn no_matches(&self, cx: &Context<Self>) -> Div {
        let caption = if self.library.instances.is_empty() {
            tr!("还没有实例。可以新建、导入实例或下载整合包。")
        } else {
            tr!("没有匹配的实例，请调整查询或清除筛选。")
        };
        let clear = self.instance_list.filters_active(cx).then(|| {
            Button::new("clear-instance-filters", tr!("清除筛选"))
                .tile()
                .variant(ButtonVariant::Ghost)
                .on_click(cx.listener(|view, _, window, cx| {
                    view.clear_instance_filters(window, cx);
                }))
        });

        column()
            .items_center()
            .pt(ui_length(SPACE_S4))
            .child(empty(caption, cx))
            .children(clear)
    }

    pub(super) fn reveal_created_instance(
        &mut self,
        id: ItemId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .library
            .instance(id)
            .is_some_and(|instance| !self.instance_list.filter(cx)(instance))
        {
            self.instance_list.clear(window, cx);
        }

        self.instance_list.page_anchor = 0;
        self.instance_list.reset_scroll();
    }

    pub(super) fn open_detail(&mut self, id: ItemId, window: &mut Window, cx: &mut Context<Self>) {
        let origin = if self.route == Route::Home {
            Route::Home
        } else {
            Route::Instances
        };

        let tab = {
            let moddable = self
                .library
                .instance(id)
                .is_some_and(|item| item.loader != Loader::Vanilla || !item.mods.is_empty());
            if moddable && self.fits_stage(window) {
                DetailTab::Mods
            } else {
                DetailTab::Settings
            }
        };

        self.show_detail(id, origin, tab, window, cx);
    }

    pub(super) fn show_detail(
        &mut self,
        id: ItemId,
        origin: Route,
        tab: DetailTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(instance) = self.library.instance(id) else {
            return;
        };

        self.instance_list.organizer.begin(id, window, cx);
        self.detail.instance = Some(id);
        self.detail.origin = origin;
        self.detail.tab = tab;

        self.detail.mods.reset(window, cx);
        self.detail.tool = None;
        reset_scroll(&self.detail.tool_list_scroll);
        reset_scroll(&self.detail.lan_scroll);
        self.detail.health = None;
        self.detail.lan = None;
        self.detail.safe_launch = None;
        #[cfg(any(target_os = "linux", windows))]
        {
            self.detail.shortcut = None;
        }
        self.detail.recovery = None;
        self.detail.storage = None;
        self.detail.content.reset(instance, window, cx);
        reset_scroll(&self.detail.scroll);
        self.navigate(Route::Detail(id), window, cx);
        self.detail.back_focus.focus(window, cx);

        self.prepare_detail_tab(id, window, cx);
    }

    fn prepare_detail_tab(&mut self, id: ItemId, window: &mut Window, cx: &mut Context<Self>) {
        match self.detail.tab {
            DetailTab::Settings => self.prepare_instance_settings(id, window, cx),
            DetailTab::Logs => self.refresh_logs_if_visible(id, cx),
            DetailTab::Mods => self.check_visible_mod_updates(id, cx),
            DetailTab::Content | DetailTab::Tools => {}
        }
    }

    fn prepare_instance_settings(
        &mut self,
        id: ItemId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(instance) = self.library.instance(id) {
            self.game_settings.prepare();
            self.detail.settings.entry(id).or_insert_with(|| {
                let form = InstanceForm::new(instance, &self.game_settings, window, cx);
                autosave::watch(id, &form, window, cx);
                form
            });
            self.ensure_java_choices(window, cx);
            self.ensure_graphics_choices(window, cx);
        }
    }

    pub(super) fn restore_detail(
        &mut self,
        id: ItemId,
        origin: Route,
        tab: DetailTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.detail.instance == Some(id) {
            self.navigate_back(Route::Detail(id), window, cx);

            if self.detail.tab != tab {
                self.set_detail_tab(tab, window, cx);
            } else {
                self.check_visible_mod_updates(id, cx);
            }
        } else {
            self.show_detail(id, origin, tab, window, cx);
        }

        if self.route == Route::Detail(id) {
            let busy = self.instance_busy(id);
            let focus = match tab {
                DetailTab::Mods if !busy => &self.detail.mods.browse_focus,
                DetailTab::Content if !busy => &self.detail.content.browse_focus,
                _ => &self.detail.back_focus,
            };
            focus.focus(window, cx);
        }
    }

    pub(super) fn close_instance_filters(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let open = std::mem::take(&mut self.instance_list.filters_open);
        if open {
            self.page_focus.focus(window, cx);
            cx.notify();
        }
        open
    }

    pub(super) fn library_back_layer(&self, cx: &App) -> Option<LibraryBack> {
        if self.route != Route::Instances {
            return None;
        }

        let compact = self.appearance.compact;
        let list = &self.instance_list;
        LibraryBack::top(
            compact && list.filters_open,
            list.multi_select,
            compact && (list.search_open || !list.query.read(cx).value().is_empty()),
        )
    }

    pub(super) fn step_back_library(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match self.library_back_layer(cx) {
            Some(LibraryBack::Filters) => self.close_instance_filters(window, cx),
            Some(LibraryBack::Selection) => self.exit_instance_multi_select(cx),
            Some(LibraryBack::Search) => self.close_instance_search(window, cx),
            None => false,
        }
    }

    pub(super) fn has_instance_multi_select(&self) -> bool {
        self.route == Route::Instances && self.instance_list.multi_select
    }

    pub(super) fn exit_instance_multi_select(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.has_instance_multi_select() {
            return false;
        }

        self.instance_list.multi_select = false;
        self.instance_list.stroke = None;
        self.instance_list.selected.clear();
        cx.notify();
        true
    }

    /// A nested page replaces its trigger. Leave focus on the stable shell so
    /// keyboard navigation still works after the outgoing button is unmounted.
    pub(super) fn move_detail_page(
        &mut self,
        offset: gpui_kit::Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.page_focus.focus(window, cx);
        self.page_motion = Some(PageMotion::slide_from(offset));
    }

    pub(super) fn step_back_detail(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.detail.tab == DetailTab::Mods
            && (self.dismiss_mod_audit(window, cx) || self.clear_mod_selection(cx))
        {
            return;
        }

        if self.detail.tab == DetailTab::Content && self.dismiss_world_backups(window, cx) {
            return;
        }

        if self.detail.tab == DetailTab::Content && self.dismiss_world_data(window, cx) {
            return;
        }

        if self.detail.tab == DetailTab::Logs && self.dismiss_history_subview(window, cx) {
            return;
        }

        self.leave_detail(window, cx);
    }

    /// Back leads to the page that opened the instance.
    pub(super) fn detail_parent(&self) -> &'static str {
        match self.detail.origin {
            Route::Settings => tr!("游戏目录"),
            Route::Instances => tr!("全部实例"),
            origin => origin.title(),
        }
    }

    pub(super) fn leave_detail(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.navigate_back(self.detail.origin, window, cx);

        // The row may have gone away while the user was managing this instance.
        let focus = match self.detail.origin {
            Route::Home => Some(&self.home_details_focus),
            Route::Instances => self
                .detail
                .instance
                .and_then(|id| self.instance_list.row_focus.get(&id)),
            _ => None,
        };
        if let Some(focus) = focus {
            focus.focus(window, cx);
        }
    }

    fn set_detail_tab(&mut self, tab: DetailTab, window: &mut Window, cx: &mut Context<Self>) {
        if self.detail.tab == tab {
            return;
        }

        self.flush_instance_edits(window, cx);
        self.cancel_mod_source_lookup();
        self.icon_picker = None;

        if matches!(self.route, Route::Detail(_)) {
            self.page_motion = Some(PageMotion::between_tabs(
                self.detail.tab as usize,
                tab as usize,
            ));
        }

        self.close_mod_audit();
        self.dismiss_tool();
        reset_scroll(&self.detail.lan_scroll);
        self.detail.tab = tab;

        if let Route::Detail(id) = self.route {
            self.prepare_detail_tab(id, window, cx);
        }

        reset_scroll(&self.detail.scroll);
        cx.notify();
    }

    pub(super) fn check_visible_mod_updates(&mut self, id: ItemId, cx: &mut Context<Self>) {
        if self.route == Route::Detail(id) && self.detail.tab == DetailTab::Mods {
            self.check_mod_updates(id, false, cx);
        }
    }

    fn pack_update_action(&self, instance: &Instance, cx: &Context<Self>) -> Option<Button> {
        let id = instance.id;
        let busy = self.instance_busy(id);
        instance
            .pack
            .as_ref()
            .is_some_and(|pack| crate::minecraft::modrinth::is_modrinth_pack(&pack.record))
            .then(|| {
                Button::new("update-instance-pack", tr!("更新整合包"))
                    .tile()
                    .size(ControlSize::Small)
                    .variant(ButtonVariant::Outline)
                    .track_focus(&self.detail.pack_update_focus)
                    .state(ButtonState::disabled_if(busy))
                    .on_click(
                        cx.listener(move |view, _, window, cx| {
                            view.open_pack_update(id, window, cx)
                        }),
                    )
            })
    }

    // The write lock is immediate. Only its visual indication waits for a slow save.
    fn instance_action_state(&self, id: ItemId, unavailable: bool) -> ButtonState {
        if unavailable || self.content_occupied(id, true) {
            return ButtonState::Disabled;
        }
        match self.detail.saving.get(&id) {
            Some(save) if !save.show_busy => ButtonState::Guarded,
            Some(_) => ButtonState::Disabled,
            None => ButtonState::Ready,
        }
    }

    // The form may have changed or been closed by the time the directory lock
    // and durable write finish. Only commit the fields captured on submission.
    pub(super) fn write_instance_settings<T: Send + 'static>(
        &mut self,
        id: ItemId,
        name: String,
        write: impl FnOnce(&store::SettingsTarget) -> anyhow::Result<T> + Send + 'static,
        commit: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(instance) = self.library.instance(id) else {
            return;
        };
        if !cfg!(target_os = "android")
            && name != instance.name
            && let Some(error) = self
                .detail
                .name_error(&name, &self.library.instances, Some(id))
        {
            self.notify_warning(error, cx);
            return;
        }

        let failed = move |view: &mut Self, error: anyhow::Error, cx: &mut Context<Self>| {
            log::warn!("Could not save instance settings: {error:#}");
            let error = error.to_string();
            let mut message = tr_format!("保存实例设置失败：{error:#}", error = error);
            if view.route != Route::Detail(id)
                && let Some(item) = view.library.instance(id)
            {
                message = format!("{} · {message}", item.name);
            }
            view.notify_error(message, cx);
        };
        let target = match store::SettingsTarget::new(instance) {
            Ok(target) => target,
            Err(error) => return failed(self, error, cx),
        };

        #[cfg(target_os = "android")]
        match write(&target) {
            Ok(value) => commit(self, value, window, cx),
            Err(error) => failed(self, error, cx),
        }

        #[cfg(not(target_os = "android"))]
        {
            let job = cx.background_executor().spawn(async move {
                let result = write(&target);
                (target, result)
            });
            let task = cx.spawn_in(window, async move |view, cx| {
                let (target, result) = job.await;
                let _ = view.update_in(cx, |view, window, cx| {
                    let (changed, launch_requested) = view
                        .detail
                        .saving
                        .remove(&id)
                        .map(|save| (save.changed, save.launch_requested))
                        .unwrap_or_default();
                    cx.notify();

                    let current = view
                        .library
                        .instance(id)
                        .and_then(|instance| store::SettingsTarget::new(instance).ok());
                    if current.as_ref() != Some(&target) {
                        view.close_after_save = false;
                        return;
                    }
                    let launch =
                        launch_requested.filter(|_| result.is_ok() && !view.close_after_save);
                    match result {
                        Ok(value) => commit(view, value, window, cx),
                        Err(error) => {
                            view.close_after_save = false;
                            failed(view, error, cx);
                        }
                    }

                    if changed {
                        view.persist_instance_edits(id, window, cx);
                    }
                    // A newer write inherits the single click. Never launch an old snapshot.
                    if let Some(options) = launch
                        && view.route == Route::Detail(id)
                    {
                        view.launch_configured(id, view.route, options, window, cx);
                    }
                    view.finish_pending_close(window, cx);
                });
            });
            // Removing the save drops its timer, including on a chained write.
            let delay = cx.spawn_in(window, async move |view, cx| {
                // These actions are unrelated to the save. Only dim them if the
                // lock outlasts a full loading feedback cycle.
                let grace = MOTION_LOADING_DELAY + MOTION_LOADING_MIN_SHOWN;
                cx.background_executor().timer(grace).await;
                let _ = view.update(cx, |view, cx| {
                    if let Some(save) = view.detail.saving.get_mut(&id) {
                        save.show_busy = true;
                        cx.notify();
                    }
                });
            });
            self.detail.saving.insert(
                id,
                PendingSave {
                    show_busy: false,
                    _delay: delay,
                    name,
                    task,
                    changed: false,
                    launch_requested: None,
                },
            );
            cx.notify();
        }
    }

    pub(super) fn confirm_remove_instance(
        &mut self,
        id: ItemId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(instance) = self.library.instance(id) else {
            return;
        };

        if self.instance_busy(id) {
            return;
        }

        let target = match store::RemovalTarget::new(instance) {
            Ok(target) => target,
            Err(error) => {
                self.notify_error(error.to_string(), cx);
                return;
            }
        };
        let shared = instance.shared_directory.is_some();
        let caption = if shared {
            tr_format!(
                "删除「{}」的实例设置？共享目录中的游戏文件、模组和存档会保留。",
                instance.name
            )
        } else {
            tr_format!(
                "删除「{}」的游戏目录和设置？实例目录中的模组及存档也会删除。",
                instance.name
            )
        };

        self.confirm(
            tr!("删除实例"),
            caption,
            Vec::new(),
            tr!("删除实例"),
            ButtonVariant::Danger,
            window,
            cx,
            move |view, window, cx| {
                if view.instance_busy(id)
                    || !view
                        .library
                        .instance(id)
                        .is_some_and(|item| target.matches(item))
                {
                    return;
                }

                view.repairing.insert(target.content().to_owned());
                let job = cx.background_executor().spawn(async move {
                    let result = target.remove();
                    (target, result)
                });
                let task = cx.spawn_in(window, async move |view, cx| {
                    let (target, result) = job.await;
                    let _ = view.update_in(cx, |view, window, cx| {
                        view.detail.removing.remove(&id);
                        view.repairing.remove(target.content());
                        cx.notify();

                        if let Err(error) = result {
                            view.close_after_save = false;
                            view.notify_error(
                                tr_format!("删除实例失败：{error:#}", error = error),
                                cx,
                            );
                            return;
                        }

                        if view
                            .library
                            .instance(id)
                            .is_some_and(|item| target.matches(item))
                        {
                            view.finish_instance_removal(id, window, cx);
                        }
                        view.finish_pending_close(window, cx);
                    });
                });
                view.detail.removing.insert(id, task);
                cx.notify();
            },
        );
    }

    fn finish_instance_removal(&mut self, id: ItemId, window: &mut Window, cx: &mut Context<Self>) {
        self.forget_failed_download(id);
        self.library.instances.retain(|item| item.id != id);
        self.detail.settings.remove(&id);
        self.detail.pending_edits.remove(&id);
        self.instance_list.selected.remove(&id);

        if self.library.home == Some(id) {
            self.library.home = self
                .library
                .instances
                .iter()
                .find(|item| item.directory.is_some())
                .map(|item| item.id);
        }

        self.instance_list
            .refresh(&self.library.instances, window, cx);
        match self.route {
            Route::Detail(active) | Route::Download(active) | Route::PackUpdate(active)
                if active == id =>
            {
                self.navigate(Route::Instances, window, cx);
            }
            Route::Resources => self.sync_resources(window, cx),
            _ => {}
        }

        self.notify_success(tr!("已删除实例"), cx);
    }

    pub(super) fn instance_status_info(&self, instance: &Instance) -> (&'static str, StatusTone) {
        self.game_launch
            .status(instance.id)
            .or_else(|| self.instance_install_state(instance.id))
            .unwrap_or((tr!("已安装"), StatusTone::Success))
    }
}

#[cfg(test)]
mod tests {
    use super::LibraryBack;

    #[test]
    fn back_dismisses_selection_before_its_search() {
        use LibraryBack::{Filters, Search, Selection};

        assert_eq!(LibraryBack::top(true, true, true), Some(Filters));
        assert_eq!(LibraryBack::top(false, true, true), Some(Selection));
        assert_eq!(LibraryBack::top(false, true, false), Some(Selection));
        assert_eq!(LibraryBack::top(false, false, true), Some(Search));
        assert_eq!(LibraryBack::top(false, false, false), None);
    }
}
