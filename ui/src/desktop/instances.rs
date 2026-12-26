mod content;
mod desk;
pub(super) mod export;
mod health;
#[cfg(not(target_os = "android"))]
mod incoming;
mod lan;
#[cfg(not(target_os = "android"))]
mod library;
mod management;
mod menu;
#[cfg(target_os = "android")]
mod mobile;
mod mods;
mod organize;
mod overview;
mod panel;
mod preferences;
mod recovery;
mod rows;
mod safe;
#[cfg(not(target_os = "android"))]
mod shortcut;
#[cfg(not(target_os = "android"))]
mod stage;
pub(super) mod storage;
mod tools;
#[cfg(target_os = "android")]
mod touch;
// Keep phone geometry covered by ordinary host tests without a device or renderer.
#[cfg(all(test, not(target_os = "android")))]
#[path = "instances/touch/layout.rs"]
mod touch_layout;
mod transfer;

use crate::design_system::{Continuous, Curve};
use std::collections::{HashMap, HashSet};

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Context, Div, Entity, FocusHandle, Focusable as _, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, ScrollHandle, StatefulInteractiveElement as _, Styled as _, Window,
    div, px, relative,
};

#[cfg(any(target_os = "linux", windows))]
use crate::design_system::select_field_on;
use crate::design_system::{
    Button, ButtonState, ButtonVariant, Choice, ControlSize, IconName, InputState, StatusTone,
    checkbox, checkbox_mark, icon, palette, status, tabs, tokens::*,
};

use super::{
    app_shell::{AppShell, Route},
    catalog::{Loader, ResourceKind},
    instance_icons::IconTarget,
    launch::history::HistoryPage,
    model::{Instance, ItemId},
    page_scaffold::{PageMotion, PageScaffold, WorkspaceLayout},
    store,
    widgets::{
        InstanceForm, column, empty, field_row, input, instance_icon_mark, muted, reset_scroll,
        row, runtime_summary, select,
    },
};
use content::ContentPage;
use mods::ModPage;

fn tool_option(
    id: &'static str,
    label: &'static str,
    checked: bool,
    disabled: bool,
    change: impl Fn(&bool, &mut Window, &mut App) + 'static,
) -> gpui_kit::AnyElement {
    if cfg!(target_os = "android") {
        return crate::design_system::labeled_checkbox(id, label, checked, disabled, change)
            .into_any_element();
    }

    checkbox(id, label, checked, false, disabled, change)
        .tile()
        .child(TEXT_LABEL.apply(div().min_w_0().child(label)))
        .into_any_element()
}

pub(super) fn detail_shadow(c: Palette) -> Vec<gpui_kit::BoxShadow> {
    vec![super::home::shadow(c.shadow.opacity(0.18), 1., 9., 0.)]
}

pub(super) use bamboo_ui_instances::InstanceList;
use bamboo_ui_instances::{Order, Scope, version_choices};
pub(super) fn new_list(
    instances: &[Instance],
    window: &mut Window,
    cx: &mut Context<AppShell>,
) -> InstanceList {
    let query = input("搜索实例", window, cx, AppShell::instance_filter_changed);
    let versions = version_choices(instances);
    let loaders: Vec<_> = std::iter::once(Choice::localized(None, "加载器"))
        .chain(
            Loader::ALL
                .into_iter()
                .map(|loader| Choice::localized(Some(loader), loader.source_label())),
        )
        .collect();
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
        #[cfg(not(target_os = "android"))]
        page_anchor: 0,
        scope: Scope::All,
        organizer: organize::new_organizer(instances, window, cx),
        query,
        version,
        loader,
        grid_scroll: gpui_kit::UniformListScrollHandle::new(),
        create_focus: cx.focus_handle(),
        export_focus: cx.focus_handle(),
        multi_select: false,
        #[cfg(target_os = "android")]
        filters_open: false,
        selected: HashSet::new(),
        #[cfg(any(target_os = "linux", target_os = "android"))]
        deduplicating: false,
        row_focus: instances
            .iter()
            .map(|item| (item.id, cx.focus_handle()))
            .collect(),
    }
}

pub(super) use bamboo_ui_model::DetailTab;

// The scene already contains the overview. Its default panel is editable settings.
fn entry_tab(requested: DetailTab, staged: bool) -> DetailTab {
    match requested {
        DetailTab::Overview if staged => DetailTab::Settings,
        tab => tab,
    }
}

pub(super) struct PendingSave {
    pub(super) name: String,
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
    #[cfg(target_os = "android")]
    pub(super) preview: bool,
    section_marker: crate::design_system::NavigationMarker,
    pub(super) scroll: ScrollHandle,
    mods: ModPage,
    tool: Option<tools::Tool>,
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
            tab: DetailTab::Overview,
            #[cfg(target_os = "android")]
            preview: false,
            section_marker: Default::default(),
            scroll: ScrollHandle::new(),
            mods: ModPage::new(window, cx),
            tool: None,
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
        #[cfg(not(target_os = "android"))]
        {
            list.page_anchor = 0;
        }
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

    fn begin_selection(&mut self, id: ItemId, cx: &mut Context<Self>) {
        if self.route != Route::Instances
            || self.instance_list.multi_select
            || self.overlay.is_some()
            || !self
                .library
                .instance(id)
                .is_some_and(|item| item.directory.is_some() && self.instance_list.filter(cx)(item))
        {
            return;
        }

        let list = &mut self.instance_list;
        list.multi_select = true;
        list.selected.clear();
        list.selected.insert(id);
        cx.notify();
    }

    fn activate_instance(&mut self, id: ItemId, window: &mut Window, cx: &mut Context<Self>) {
        if !self.instance_list.multi_select {
            self.open_detail(id, window, cx);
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

    fn instance_import_menu(&self, cx: &Context<Self>) -> impl IntoElement {
        use crate::desktop::widgets::menu;

        let owner = cx.weak_entity();
        let trigger = Button::labeled_icon("instance-import", tr!("导入"), IconName::Download)
            .variant(ButtonVariant::Ghost);

        menu::attach(
            "instance-import-menu",
            trigger,
            gpui_kit::MouseButton::Left,
            tr!("导入").to_owned(),
            move |popup, cx| {
                [
                    (tr!("导入实例"), IconName::Download, Some(true)),
                    (tr!("导入整合包"), IconName::Package, Some(false)),
                    (tr!("下载整合包"), IconName::Search, None),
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
                            let _ = owner.update(cx, |view, cx| {
                                if let Some(instance) = import {
                                    view.pick_instance_source(instance, window, cx);
                                } else {
                                    view.browse_resources(ResourceKind::Pack, None, window, cx);
                                }
                            });
                        },
                    )
                })
                .collect()
            },
        )
    }

    #[cfg(not(target_os = "android"))]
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

        let scene = bamboo_ui_home::thumbnail::Thumbnail {
            card_shadow: false,
            id: "empty-library-scene".into(),
            world: self.home_world(),
            night: super::home::night(cx),
            scale: 1.,
            shift: 0.,
        };

        column()
            .w_full()
            .items_center()
            .gap(SPACE_S3)
            .pt(height * 0.07)
            .pb(SPACE_S4)
            .child(
                div()
                    .relative()
                    .w(height * 0.42)
                    .h(height * 0.3)
                    .mb(SPACE_S2)
                    .child(scene),
            )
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
                    .child(browse),
            )
    }

    /// The number of results, or of selected instances. The phone bar shows it.
    pub(super) fn instance_count_label(&self, cx: &Context<Self>) -> String {
        let list = &self.instance_list;
        if list.multi_select {
            return tr_format!("已选 {marked} 项", marked = list.selected.len());
        }

        let matches = list.filter(cx);
        self.library
            .instances
            .iter()
            .filter(|item| matches(item))
            .count()
            .to_string()
    }

    pub(super) fn instances_page(
        &mut self,
        width: gpui_kit::Pixels,
        compact_header: bool,
        height: gpui_kit::Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PageScaffold {
        let list = &self.instance_list;
        #[cfg(target_os = "android")]
        let compact = self.appearance.compact_instances();
        #[cfg(not(target_os = "android"))]
        let compact = false;
        let scale = self.appearance.ui_scale();
        let layout = rows::Shelf::new(width, height, scale, compact);
        #[cfg(target_os = "android")]
        let metrics = self.mobile_library_metrics(window);
        #[cfg(target_os = "android")]
        let layout = rows::Shelf {
            padding: px(0.),
            gap: px(touch::Library::GAP) * scale,
            top: px(0.),
            columns: metrics.columns,
            card: px(metrics.card) * scale,
            ..layout
        };
        let snug = layout.short || width < px(800.) * scale;
        #[cfg(not(target_os = "android"))]
        let header_top = if layout.short {
            px(5.)
        } else {
            (height * 0.048).clamp(px(24.), px(48.))
        };

        // Nothing to search, group or select yet. The page offers its actions once.
        #[cfg(not(target_os = "android"))]
        if self.library.instances.is_empty() && self.instance_export.is_none() {
            return PageScaffold::new("instances-page", tr!("实例管理"), layout.padding)
                .large_title(!layout.short && !snug)
                .header_padding(header_top, SPACE_S0)
                .body(self.no_instances(height, cx));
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
        let mut marked = 0;
        let select_all = list.multi_select.then(|| {
            let selectable: Vec<_> = visible
                .iter()
                .filter(|(_, item)| item.directory.is_some())
                .map(|(_, item)| item.id)
                .collect();
            marked = selectable
                .iter()
                .filter(|id| list.selected.contains(id))
                .count();
            let all = !selectable.is_empty() && marked == selectable.len();

            checkbox(
                "select-all-instances",
                tr!("全选当前结果中的已安装实例"),
                all,
                marked != 0 && !all,
                selectable.is_empty(),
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
        });

        let count = if list.multi_select {
            tr_format!("已选 {marked} 项", marked = marked)
        } else {
            visible.len().to_string()
        };
        let actions = if list.multi_select || self.instance_export.is_some() {
            let done = list.multi_select.then(|| {
                Button::labeled_icon("finish-instance-selection", tr!("完成"), IconName::Check)
                    .variant(ButtonVariant::AccentGhost)
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.exit_instance_multi_select(cx);
                    }))
            });
            let actions = row()
                .gap(ui_length(SPACE_S2))
                .children(done)
                .children(select_all);
            let compact_actions = cfg!(target_os = "android") || width < px(750.) * scale;
            let action = |id: &'static str, label: &'static str, icon| {
                if compact_actions {
                    Button::icon_only(id, label, icon)
                } else {
                    Button::new(id, label).tile()
                }
            };
            #[cfg(any(target_os = "linux", target_os = "android"))]
            let actions = actions.children(list.multi_select.then(|| {
                action(
                    "dedup-instance-mods",
                    if list.deduplicating {
                        tr!("正在去重…")
                    } else {
                        tr!("去重模组文件")
                    },
                    IconName::Layers2,
                )
                .variant(if cfg!(target_os = "android") {
                    ButtonVariant::Outline
                } else {
                    ButtonVariant::Ghost
                })
                .state(ButtonState::disabled_if(
                    list.deduplicating || self.dedup_targets().count() < 2,
                ))
                .on_click(cx.listener(|view, _, _, cx| view.deduplicate_mods(cx)))
            }));

            actions.child(
                action(
                    "export-instances",
                    if self.instance_export.is_some() {
                        tr!("查看导出")
                    } else {
                        tr!("导出整合包")
                    },
                    IconName::Upload,
                )
                .variant(ButtonVariant::Primary)
                .track_focus(&list.export_focus)
                .state(ButtonState::disabled_if(
                    marked == 0 && self.instance_export.is_none(),
                ))
                .on_click(
                    cx.listener(|view, _, window, cx| view.review_instance_exports(window, cx)),
                ),
            )
        } else {
            let create = self
                .new_instance_button("new-instance", ButtonVariant::Primary, cx)
                .track_focus(&list.create_focus);

            row()
                .gap(ui_length(SPACE_S2))
                .when(compact_header && !cfg!(target_os = "android"), |actions| {
                    actions.flex_wrap().justify_end()
                })
                .child(self.instance_import_menu(cx))
                .child(create)
        };
        #[cfg(not(target_os = "android"))]
        let metrics = library::Grid::new(width, height, scale, layout);
        let group = list.organizer.filter.read(cx).selected_value();
        let updates = self
            .library
            .instances
            .iter()
            .filter(|item| list.organizer.matches(item.id, group) && item.has_mod_updates())
            .count();
        // Android uses the short name that its top bar shows. It fits above the island.
        let title = if cfg!(target_os = "android") || width < px(580.) * scale {
            Route::Instances.title()
        } else {
            tr!("实例管理")
        };
        let page = PageScaffold::new("instances-page", title, layout.padding)
            .large_title(!layout.short && !snug);
        #[cfg(not(target_os = "android"))]
        let page = self.library_header(page, metrics, count, updates, actions, window, cx);
        #[cfg(target_os = "android")]
        let page = self.mobile_library_header(page, metrics, count, updates, actions, window, cx);

        #[cfg(not(target_os = "android"))]
        if self.library.instances.is_empty() {
            return page.body(self.no_instances(height, cx));
        }

        if visible.is_empty() {
            let caption = if self.library.instances.is_empty() {
                tr!("还没有实例。可以新建、导入实例或下载整合包。")
            } else {
                tr!("没有匹配的实例，请调整查询或清除筛选。")
            };

            let body = column().items_center().child(empty(caption, cx)).when(
                list.filters_active(cx),
                |body| {
                    body.child(
                        Button::new("clear-instance-filters", tr!("清除筛选"))
                            .tile()
                            .variant(ButtonVariant::Ghost)
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.clear_instance_filters(window, cx);
                            })),
                    )
                },
            );
            #[cfg(target_os = "android")]
            let page = page
                .fixed_body()
                .body(self.mobile_library_body(metrics, updates, body, cx));
            #[cfg(not(target_os = "android"))]
            let page = page.body(body.pl(metrics.left).pt(SPACE_S4));

            return page;
        }

        #[cfg(not(target_os = "android"))]
        {
            let total = visible.len();
            let range = metrics.range(list.page_anchor, total);
            let paged = total > metrics.size;
            let body = self.library_grid(&visible[range.clone()], metrics, window, cx);
            let pager = paged.then(|| self.library_pager(range.start, total, metrics, cx));

            page.fixed_body().body(body.relative().children(pager))
        }
        #[cfg(target_os = "android")]
        {
            let layout = rows::Shelf {
                top: px(metrics.lead(visible.len())) * scale,
                ..layout
            };
            let cards = self.card_grid(visible, layout, cx);
            page.fixed_body()
                .body(self.mobile_library_body(metrics, updates, cards, cx))
        }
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

        #[cfg(not(target_os = "android"))]
        {
            self.instance_list.page_anchor = 0;
        }
        self.instance_list.reset_scroll();
    }

    pub(super) fn open_detail(&mut self, id: ItemId, window: &mut Window, cx: &mut Context<Self>) {
        let origin = if self.route == Route::Home {
            Route::Home
        } else {
            Route::Instances
        };

        #[cfg(not(target_os = "android"))]
        let tab = {
            let moddable = self
                .library
                .instance(id)
                .is_some_and(|item| item.loader != Loader::Vanilla || !item.mods.is_empty());
            if moddable && self.fits_stage(window) {
                DetailTab::Mods
            } else {
                DetailTab::Overview
            }
        };
        #[cfg(target_os = "android")]
        let tab = DetailTab::Overview;
        self.show_detail(id, origin, tab, window, cx);
    }

    fn detail_entry_tab(&self, tab: DetailTab, window: &Window) -> DetailTab {
        #[cfg(target_os = "android")]
        let staged = self.mobile_detail_fits(window);
        #[cfg(not(target_os = "android"))]
        let staged = self.fits_stage(window);

        entry_tab(tab, staged)
    }

    pub(super) fn sync_detail_layout(
        &mut self,
        id: ItemId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tab = entry_tab(self.detail.tab, true);
        if self.detail.instance != Some(id) || self.detail.tab == tab {
            return;
        }

        self.detail.tab = tab;
        self.prepare_instance_settings(id, window, cx);
        reset_scroll(&self.detail.scroll);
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

        let tab = self.detail_entry_tab(tab, window);

        self.instance_list.organizer.begin(id, window, cx);
        self.detail.instance = Some(id);
        self.detail.origin = origin;
        self.detail.tab = tab;
        #[cfg(target_os = "android")]
        {
            self.detail.preview = false;
        }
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

        if tab == DetailTab::Settings {
            self.prepare_instance_settings(id, window, cx);
        } else if tab == DetailTab::Tools && self.fits_stage(window) {
            self.check_health(id, false, cx);
        }

        self.refresh_logs_if_visible(id, cx);
        self.check_visible_mod_updates(id, cx);
    }

    fn prepare_instance_settings(
        &mut self,
        id: ItemId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(instance) = self.library.instance(id) {
            self.game_settings.prepare();
            self.detail
                .settings
                .entry(id)
                .or_insert_with(|| InstanceForm::new(instance, &self.game_settings, window, cx));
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
        let tab = self.detail_entry_tab(tab, window);
        #[cfg(target_os = "android")]
        {
            self.detail.preview = false;
        }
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

    #[cfg(target_os = "android")]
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

    pub(super) fn has_instance_multi_select(&self) -> bool {
        self.route == Route::Instances && self.instance_list.multi_select
    }

    pub(super) fn exit_instance_multi_select(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.has_instance_multi_select() {
            return false;
        }

        self.instance_list.multi_select = false;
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

    /// Returns to the view behind the preview. A deleted instance has no view to show.
    #[cfg(target_os = "android")]
    fn close_detail_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !std::mem::take(&mut self.detail.preview)
            || !self
                .detail
                .instance
                .is_some_and(|id| self.library.instance(id).is_some())
        {
            return false;
        }

        self.page_motion = None;
        self.page_focus.focus(window, cx);
        cx.notify();
        true
    }

    pub(super) fn step_back_detail(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The preview covers every nested view, so it closes first.
        #[cfg(target_os = "android")]
        if self.close_detail_preview(window, cx) {
            return;
        }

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

    /// Where Back leads: the view behind the preview, or the page that opened the instance.
    /// The phone bar and the column share this label.
    pub(super) fn detail_parent(&self) -> &'static str {
        #[cfg(target_os = "android")]
        if self.detail.preview {
            return self.detail_view_title();
        }

        match self.detail.origin {
            Route::Settings => tr!("游戏目录"),
            Route::Instances => tr!("全部实例"),
            origin => origin.title(),
        }
    }

    pub(super) fn leave_detail(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(target_os = "android")]
        if self.close_detail_preview(window, cx) {
            return;
        }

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
        // A request for a view must show it, even when it is already selected.
        #[cfg(target_os = "android")]
        if std::mem::take(&mut self.detail.preview) {
            cx.notify();
        }

        if self.detail.tab == tab {
            return;
        }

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
            if tab == DetailTab::Settings {
                self.prepare_instance_settings(id, window, cx);
            } else if tab == DetailTab::Tools && self.fits_stage(window) {
                self.check_health(id, false, cx);
            }

            self.refresh_logs_if_visible(id, cx);
            self.check_visible_mod_updates(id, cx);
        }

        reset_scroll(&self.detail.scroll);
        cx.notify();
    }

    pub(super) fn check_visible_mod_updates(&mut self, id: ItemId, cx: &mut Context<Self>) {
        if self.route == Route::Detail(id) && self.detail.tab == DetailTab::Mods {
            self.check_mod_updates(id, false, cx);
        }
    }

    pub(super) fn instance_detail(
        &self,
        id: ItemId,
        layout: WorkspaceLayout,
        safe_height: gpui_kit::Pixels,
        cx: &Context<Self>,
    ) -> PageScaffold {
        let detail = &self.detail;
        let back = Button::back("back-from-instance", self.detail_parent())
            .track_focus(&detail.back_focus)
            .on_click(cx.listener(|view, _, window, cx| view.leave_detail(window, cx)));
        let Some(instance) = self.library.instance(id) else {
            let mut page =
                PageScaffold::new("missing-instance", tr!("实例详情"), DESKTOP_MAIN_PADDING);
            if !self.bar_names_page() {
                page.place_back(back);
            }
            return page.body(empty(tr!("此实例已删除。"), cx));
        };

        let labels = DetailTab::LABELS.map(crate::i18n::text);
        let tab = tabs(
            "instance-tabs",
            &labels,
            detail.tab as usize,
            self.appearance.workspace_surface_opacity(),
            cx.listener(|view, index, window, cx| {
                view.set_detail_tab(DetailTab::ALL[*index], window, cx)
            }),
            cx,
        );
        #[cfg(target_os = "android")]
        {
            self.mobile_inline_detail(instance, layout, safe_height, back, tab, cx)
        }
        #[cfg(not(target_os = "android"))]
        {
            self.desktop_inline_detail(instance, layout, safe_height, back, tab, cx)
        }
    }

    #[cfg(not(target_os = "android"))]
    fn desktop_inline_detail(
        &self,
        instance: &Instance,
        layout: WorkspaceLayout,
        safe_height: gpui_kit::Pixels,
        back: Button,
        tab: impl IntoElement,
        cx: &Context<Self>,
    ) -> PageScaffold {
        let compact_header = layout.compact;
        let detail = &self.detail;
        let id = instance.id;
        let settings = detail
            .settings
            .get(&id)
            .filter(|_| detail.tab == DetailTab::Settings);
        let header_icon = settings.map_or(&instance.icon, |form| &form.icon.selected);
        let busy = self.instance_busy(id);
        let scale = self.appearance.ui_scale();
        let narrow_actions = layout.width < px(680.) * scale;
        let (remove, copy) = if narrow_actions {
            (
                Button::icon_only("remove-instance", tr!("删除实例"), IconName::Trash),
                Button::icon_only("copy-instance", tr!("复制实例"), IconName::Copy),
            )
        } else {
            (
                Button::new("remove-instance", tr!("删除实例")).footer_action(),
                Button::labeled_icon("copy-instance", tr!("复制实例"), IconName::Copy)
                    .footer_action(),
            )
        };
        let instance_actions =
            row()
                .when(compact_header, |actions| actions.flex_wrap().gap(SPACE_S2))
                .child(
                    remove
                        .variant(ButtonVariant::DangerOutline)
                        .state(ButtonState::disabled_if(busy))
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.confirm_remove_instance(id, window, cx)
                        })),
                )
                .child(
                    copy.variant(ButtonVariant::Outline)
                        .state(ButtonState::disabled_if(
                            busy || instance.directory.is_none(),
                        ))
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.choose_instance_copy(id, window, cx)
                        })),
                )
                .when(
                    !busy && self.library.home != Some(id) && detail.tab != DetailTab::Settings,
                    |actions| {
                        actions.child(
                            Button::new("use-instance-home", tr!("在首页使用"))
                                .footer_action()
                                .variant(ButtonVariant::Outline)
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    view.select_home_instance(id, cx)
                                })),
                        )
                    },
                )
                .children(
                    (detail.tab == DetailTab::Settings)
                        .then(|| self.save_settings_button(instance, cx)),
                );
        let launch = row().children(self.instance_download_button(id, cx));
        let launch = launch.children(self.launch_error_button(id, cx));
        let footer = row()
            .justify_between()
            .child(instance_actions)
            .child(launch.child(self.launch_button("detail-launch", id, cx)));

        let page = PageScaffold::new(
            ("instance-detail", id),
            instance.name.clone(),
            DESKTOP_MAIN_PADDING,
        );
        let mut page = page.large_title(!compact_header && safe_height >= px(720.));
        page.place_back(back);
        let mark = instance_icon_mark(instance, header_icon, SPACE_S12, cx);
        let loader = instance.loader.label();
        let description = if narrow_actions {
            format!("{} · {}", instance.version, loader)
        } else {
            format!("Minecraft {} - {}", instance.version, loader)
        };
        let metadata = TEXT_DETAIL
            .apply(muted(description, cx))
            .min_w_0()
            .truncate();
        let (label, tone) = self.instance_status_info(instance);
        let status = status(label, tone, cx);

        let (page, metadata) = if compact_header {
            (
                page,
                row()
                    .flex_wrap()
                    .gap(SPACE_S2)
                    .child(metadata)
                    .child(status),
            )
        } else {
            let actions = row().flex_shrink_0().child(status);
            (page.actions(actions), metadata)
        };

        let page = page
            .header_padding(SPACE_S4, SPACE_S4)
            .identity(mark, metadata)
            .toolbar(tab)
            .separated()
            .track_scroll(&detail.scroll)
            .instance_footer(footer);

        let short = safe_height < DESKTOP_MIN_CLIENT.height + MODS_ROW_MIN_HEIGHT * 2.;

        // Keep the compact summary intact when the full rows would push content below the fold.
        let spacious = !compact_header && safe_height >= px(720.);

        match detail.tab {
            DetailTab::Overview => page.body_bottom(SPACE_S4).body(self.instance_overview(
                instance,
                layout.stack_overview(scale) || layout.width < px(770.) * scale,
                spacious,
                cx,
            )),
            DetailTab::Mods => self.mod_workspace(
                page,
                instance,
                None,
                layout.width < px(820.) * scale || safe_height < px(510.) * scale,
                cx,
            ),
            DetailTab::Content => {
                let compact = safe_height < px(435.) * scale || layout.width < px(680.) * scale;
                self.content_page(page, instance, compact, cx)
            }
            DetailTab::Tools => self.tools_page(page, id, layout, spacious, cx),
            DetailTab::Logs => self.instance_logs(page, id, compact_header, short, cx),
            DetailTab::Settings => self.stage_preferences(page, compact_header, instance, cx),
        }
    }

    fn save_settings_button(&self, instance: &Instance, cx: &Context<Self>) -> Button {
        let id = instance.id;
        let can_save = self.detail.settings.get(&id).is_some_and(|form| {
            let name = form.name.read(cx).value();
            let name = name.trim();

            !self.instance_busy(id)
                && instance.directory.is_some()
                && !name.is_empty()
                && form.game.error(&self.game_settings, cx).is_none()
                && (name != instance.name
                    || form.game.values(cx) != instance.options
                    || form.icon.selected != instance.icon)
        });

        let saving = self.detail.saving.contains_key(&id);
        let key = "save-instance-settings";
        let save = if self.appearance.staged && saving {
            use gpui_kit::component::{Icon, Sizable as _, spinner::Spinner};

            let progress = Spinner::new()
                .icon(Icon::new(IconName::LoaderCircle))
                .with_size(ICON_INLINE)
                .color(palette(cx).on_accent);
            Button::with_content(key, tr!("保存"), progress)
        } else if self.appearance.staged {
            Button::new(key, tr!("保存"))
        } else if saving {
            let progress = crate::design_system::loading_spinner(ICON_INLINE, cx);
            Button::labeled_glyph(key, tr!("保存设置"), progress, ICON_INLINE).footer_action()
        } else {
            Button::labeled_icon(key, tr!("保存设置"), IconName::Save).footer_action()
        };

        save.variant(ButtonVariant::Outline)
            .state(if saving {
                ButtonState::Loading
            } else {
                ButtonState::disabled_if(!can_save)
            })
            .on_click(cx.listener(move |view, _, window, cx| {
                view.save_instance_settings(id, window, cx);
            }))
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

    fn instance_configuration_actions(&self, instance: &Instance, cx: &Context<Self>) -> Div {
        let id = instance.id;
        let busy = self.instance_busy(id);
        let pack_update = self.pack_update_action(instance, cx);
        row().gap(SPACE_S2).children(pack_update).child(
            Button::new("change-instance-loader", tr!("更换加载器"))
                .tile()
                .size(ControlSize::Small)
                .variant(ButtonVariant::Outline)
                .state(ButtonState::disabled_if(
                    instance.directory.is_none() || busy,
                ))
                .on_click(
                    cx.listener(move |view, _, window, cx| view.open_loader_change(id, window, cx)),
                ),
        )
    }

    fn save_instance_settings(&mut self, id: ItemId, window: &mut Window, cx: &mut Context<Self>) {
        if self.route != Route::Detail(id) || !self.detail.is_editing(id) || self.instance_busy(id)
        {
            return;
        }

        let Some(form) = self.detail.settings.get(&id) else {
            return;
        };
        let name = form.name.read(cx).value().trim().to_owned();
        if name.is_empty() || form.game.error(&self.game_settings, cx).is_some() {
            return;
        }

        let options = form.game.values(cx);
        let icon = form.icon.selected.clone();
        self.write_instance_settings(
            id,
            name.clone(),
            move |target| {
                target.save(&name, &options, &icon)?;
                Ok((name, options, icon))
            },
            move |view, (name, options, icon), _, cx| {
                if let Some(instance) = view.library.instance_mut(id) {
                    instance.name = name;
                    instance.options = options;
                    instance.icon = icon;

                    if view.route == Route::Detail(id) && view.detail.is_editing(id) {
                        view.notify_success(tr!("已保存实例设置"), cx);
                    }
                }
            },
            window,
            cx,
        );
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
                    view.detail.saving.remove(&id);
                    cx.notify();

                    let current = view
                        .library
                        .instance(id)
                        .and_then(|instance| store::SettingsTarget::new(instance).ok());
                    if current.as_ref() != Some(&target) {
                        view.close_after_save = false;
                        return;
                    }
                    match result {
                        Ok(value) => commit(view, value, window, cx),
                        Err(error) => {
                            view.close_after_save = false;
                            failed(view, error, cx);
                        }
                    }

                    if view.close_after_save && view.detail.saving.is_empty() {
                        window.remove_window();
                    }
                });
            });
            self.detail.saving.insert(id, PendingSave { name, task });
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
                if view.instance_busy(id) {
                    return;
                }

                let Some(instance) = view.library.instance(id) else {
                    return;
                };

                if let Err(error) = store::remove(instance) {
                    view.notify_error(tr_format!("删除实例失败：{error:#}", error = error), cx);
                    return;
                }

                view.forget_failed_download(id);
                view.library.instances.retain(|item| item.id != id);
                view.detail.settings.remove(&id);

                if view.library.home == Some(id) {
                    view.library.home = view
                        .library
                        .instances
                        .iter()
                        .find(|item| item.directory.is_some())
                        .map(|item| item.id);
                }

                view.instance_list
                    .refresh(&view.library.instances, window, cx);
                view.navigate(Route::Instances, window, cx);

                if !cfg!(target_os = "android") {
                    let list = &view.instance_list;
                    let focus = if view.library.instances.is_empty() {
                        list.create_focus.clone()
                    } else {
                        list.query.focus_handle(cx)
                    };
                    focus.focus(window, cx);
                }

                view.notify_success(tr!("已删除实例"), cx);
            },
        );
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
    use super::{DetailTab, entry_tab};

    #[test]
    fn returning_from_a_pack_update_keeps_the_form_that_opened_it() {
        for staged in [false, true] {
            assert!(entry_tab(DetailTab::Settings, staged) == DetailTab::Settings);
        }
        assert!(entry_tab(DetailTab::Overview, false) == DetailTab::Overview);
    }

    #[test]
    fn widening_a_detail_page_selects_settings_once_without_changing_other_tabs() {
        for tab in DetailTab::ALL {
            let wide = entry_tab(tab, true);
            let expected = if tab == DetailTab::Overview {
                DetailTab::Settings
            } else {
                tab
            };
            assert!(wide == expected);
            assert!(entry_tab(wide, true) == wide);
            assert!(entry_tab(wide, false) == wide);
        }
    }
}
