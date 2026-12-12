mod content;
pub(super) mod export;
mod health;
#[cfg(not(target_os = "android"))]
mod incoming;
#[cfg(target_os = "android")]
mod mobile;
mod mods;
mod organize;
mod recovery;
mod safe;
#[cfg(not(target_os = "android"))]
mod shortcut;
mod storage;
mod transfer;

use std::collections::{HashMap, HashSet};

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Context, Div, Entity, FocusHandle, Focusable as _, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, ScrollHandle, StatefulInteractiveElement as _, Styled as _, Window,
    div, px, relative,
};

use crate::design_system::{
    Button, ButtonState, ButtonVariant, Choice, ControlSize, IconName, InputState,
    SelectFieldState, StatusTone, checkbox, choice_mark, icon, palette, search_field_on,
    select_field_on, status, tabs, tokens::*,
};

use super::{
    app_shell::{AppShell, Route},
    catalog::{Loader, ResourceKind},
    instance_icons::IconTarget,
    launch::history::HistoryPage,
    model::{Instance, ItemId},
    page_scaffold::{PageMotion, PageScaffold},
    store,
    widgets::{
        InstanceForm, column, empty, field_row, input, instance_icon_mark, instance_mark,
        instance_meta, labels, loader_tag, muted, reset_scroll, row, runtime_summary, select,
    },
};
use content::ContentPage;
use mods::ModPage;

const INSTANCE_ICON: gpui_kit::Pixels = BUTTON_MEDIUM;
const SELECTION_COLUMN: gpui_kit::Pixels = CONTROL_DESKTOP_MIN_TARGET;
const VERSION_COLUMN: gpui_kit::Pixels = px(112.);
const LOADER_COLUMN: gpui_kit::Pixels = px(112.);
const STATUS_COLUMN: gpui_kit::Pixels = px(144.);

pub(super) struct InstanceList {
    organizer: organize::Organizer,
    query: Entity<InputState>,
    version: Entity<SelectFieldState<Option<String>>>,
    loader: Entity<SelectFieldState<Option<Loader>>>,
    scroll: ScrollHandle,
    pub create_focus: FocusHandle,
    export_focus: FocusHandle,
    row_focus: HashMap<ItemId, FocusHandle>,
    multi_select: bool,
    selected: HashSet<ItemId>,
    #[cfg(any(target_os = "linux", target_os = "android"))]
    deduplicating: bool,
}

impl InstanceList {
    pub(super) fn new(
        instances: &[Instance],
        window: &mut Window,
        cx: &mut Context<AppShell>,
    ) -> Self {
        let query = input(
            "输入实例名称",
            window,
            cx,
            AppShell::instance_filter_changed,
        );
        let version = select(
            version_choices(instances),
            None,
            window,
            cx,
            |view, _, cx| view.instance_filter_changed(cx),
        );
        let loaders = std::iter::once(Choice::localized(None, "全部加载器"))
            .chain(
                Loader::ALL
                    .into_iter()
                    .map(|loader| Choice::localized(Some(loader), loader.source_label())),
            )
            .collect();
        let loader = select(loaders, None, window, cx, |view, _, cx| {
            view.instance_filter_changed(cx);
        });
        Self {
            organizer: organize::Organizer::new(instances, window, cx),
            query,
            version,
            loader,
            scroll: ScrollHandle::new(),
            create_focus: cx.focus_handle(),
            export_focus: cx.focus_handle(),
            multi_select: false,
            selected: HashSet::new(),
            #[cfg(any(target_os = "linux", target_os = "android"))]
            deduplicating: false,
            row_focus: instances
                .iter()
                .map(|item| (item.id, cx.focus_handle()))
                .collect(),
        }
    }

    fn filtered(&self, instance: &Instance, cx: &App) -> bool {
        let query = self.query.read(cx).value().trim().to_lowercase();
        let game = self
            .version
            .read(cx)
            .selected_value()
            .and_then(Option::as_deref);
        let loader = self.loader.read(cx).selected_value().copied().flatten();
        (query.is_empty() || instance.name.to_lowercase().contains(&query))
            && self.organizer.matches(instance.id, cx)
            && game.is_none_or(|game| game == instance.version)
            && loader.is_none_or(|loader| loader == instance.loader)
    }

    pub(super) fn refresh(&mut self, instances: &[Instance], window: &mut Window, cx: &mut App) {
        self.organizer.refresh(instances, window, cx);
        self.row_focus
            .retain(|id, _| instances.iter().any(|item| item.id == *id));
        self.selected.retain(|id| self.row_focus.contains_key(id));
        for item in instances {
            self.row_focus
                .entry(item.id)
                .or_insert_with(|| cx.focus_handle());
        }
        self.version.update(cx, |state, cx| {
            state.set_items(version_choices(instances), window, cx)
        });
        if self.version.read(cx).selected_value().is_none() {
            self.version
                .update(cx, |state, cx| state.set_selected_value(&None, window, cx));
        }
    }

    pub(super) fn filters_active(&self, cx: &App) -> bool {
        self.organizer
            .filter
            .read(cx)
            .selected_value()
            .is_some_and(|v| v != &organize::Filter::All)
            || !self.query.read(cx).value().trim().is_empty()
            || self
                .version
                .read(cx)
                .selected_value()
                .is_some_and(Option::is_some)
            || self
                .loader
                .read(cx)
                .selected_value()
                .is_some_and(Option::is_some)
    }

    pub(super) fn clear(&self, window: &mut Window, cx: &mut App) {
        self.organizer.filter.update(cx, |state, cx| {
            state.set_selected_value(&organize::Filter::All, window, cx)
        });
        self.query
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.version
            .update(cx, |state, cx| state.set_selected_value(&None, window, cx));
        self.loader
            .update(cx, |state, cx| state.set_selected_value(&None, window, cx));
        reset_scroll(&self.scroll);
        if !cfg!(target_os = "android") {
            self.query.focus_handle(cx).focus(window, cx);
        }
    }
}

fn version_choices(instances: &[Instance]) -> Vec<Choice<Option<String>>> {
    let mut versions: Vec<_> = instances.iter().map(|item| item.version.as_str()).collect();
    versions.sort_unstable();
    versions.dedup();
    std::iter::once(Choice::localized(None, "全部版本"))
        .chain(
            versions
                .into_iter()
                .rev()
                .map(|version| Choice::new(Some(version.to_owned()), version.to_owned())),
        )
        .collect()
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum DetailTab {
    #[default]
    Overview,
    Mods,
    Content,
    Settings,
    Logs,
}

impl DetailTab {
    const ALL: [Self; 5] = [
        Self::Overview,
        Self::Mods,
        Self::Content,
        Self::Settings,
        Self::Logs,
    ];
    const LABELS: [&'static str; 5] = ["概览", "模组管理", "内容管理", "实例设置", "日志"];
}

pub(super) struct InstanceDetail {
    instance: Option<ItemId>,
    pub origin: Route,
    origin_focus: Option<FocusHandle>,
    back_focus: FocusHandle,
    pub(super) pack_update_focus: FocusHandle,
    pub(super) tab: DetailTab,
    pub(super) scroll: ScrollHandle,
    mods: ModPage,
    health: Option<health::State>,
    safe_launch: Option<crate::minecraft::launch::safe::Exclusions>,
    #[cfg(any(target_os = "linux", windows))]
    shortcut: Option<shortcut::Draft>,
    recovery: Option<recovery::Page>,
    storage: Option<storage::Page>,
    content: ContentPage,
    pub(super) logs: HistoryPage,
    pub(super) settings: HashMap<ItemId, InstanceForm>,
}

impl InstanceDetail {
    pub(super) fn is_editing(&self, id: ItemId) -> bool {
        self.instance == Some(id) && self.tab == DetailTab::Settings
    }

    pub(super) fn new(window: &mut Window, cx: &mut Context<AppShell>) -> Self {
        Self {
            origin: Route::Instances,
            instance: None,
            origin_focus: None,
            back_focus: cx.focus_handle(),
            pack_update_focus: cx.focus_handle(),
            tab: DetailTab::Overview,
            scroll: ScrollHandle::new(),
            mods: ModPage::new(window, cx),
            health: None,
            safe_launch: None,
            #[cfg(any(target_os = "linux", windows))]
            shortcut: None,
            recovery: None,
            storage: None,
            content: ContentPage::new(window, cx),
            logs: HistoryPage::default(),
            settings: HashMap::new(),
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
        if !list.selected.is_empty() {
            let matching: HashSet<_> = self
                .library
                .instances
                .iter()
                .filter(|item| list.filtered(item, cx))
                .map(|item| item.id)
                .collect();
            list.selected.retain(|id| matching.contains(id));
        }
        reset_scroll(&list.scroll);
        cx.notify();
    }

    pub(super) fn instances_page(
        &self,
        width: gpui_kit::Pixels,
        cx: &Context<Self>,
    ) -> PageScaffold {
        let field_surface = self.appearance.workspace_surface(cx);
        let list = &self.instance_list;
        let colors = palette(cx);
        let compact = self.appearance.compact_instances();
        let icon_size = if compact { BUTTON_SMALL } else { INSTANCE_ICON };
        let list_inset = SPACE_S3 + STROKE_CONTROL;
        let mut visible: Vec<_> = self
            .library
            .instances
            .iter()
            .filter(|item| list.filtered(item, cx))
            .collect();
        list.organizer.sort(&mut visible, cx);
        let selectable: Vec<_> = visible
            .iter()
            .filter(|item| item.directory.is_some())
            .map(|item| item.id)
            .collect();
        let marked = selectable
            .iter()
            .filter(|id| list.selected.contains(id))
            .count();
        let all = !selectable.is_empty() && marked == selectable.len();
        let toolbar = row()
            .items_end()
            .child(div().flex_1().child(search_field_on(
                "instance-query",
                tr!("查询名称"),
                true,
                &list.query,
                field_surface,
                cx,
            )))
            .child(div().w(SPACE_S12 * 3.).child(select_field_on(
                "instance-group-filter",
                tr!("实例分组"),
                tr!("全部实例"),
                &list.organizer.filter,
                field_surface,
                cx,
            )))
            .child(div().w(SPACE_S12 * 3.).child(select_field_on(
                "instance-version-filter",
                tr!("游戏版本"),
                tr!("全部版本"),
                &list.version,
                field_surface,
                cx,
            )))
            .child(div().w(SPACE_S12 * 3.).child(select_field_on(
                "instance-loader-filter",
                tr!("Mod 加载器"),
                tr!("全部加载器"),
                &list.loader,
                field_surface,
                cx,
            )))
            .child(
                Button::new(
                    "instance-multiselect",
                    if list.multi_select {
                        tr!("退出多选")
                    } else {
                        tr!("多选")
                    },
                )
                .tile()
                .variant(ButtonVariant::Outline)
                .selected(list.multi_select)
                .surface_opacity(field_surface.a)
                .state(ButtonState::disabled_if(
                    !list.multi_select && selectable.is_empty(),
                ))
                .on_click(cx.listener(|view, _, _, cx| {
                    view.instance_list.multi_select = !view.instance_list.multi_select;
                    view.instance_list.selected.clear();
                    cx.notify();
                })),
            );
        let page = PageScaffold::new("instances-page", tr!("实例"), DESKTOP_MAIN_PADDING)
            .title_companion(list.multi_select.then(|| {
                TEXT_LABEL.apply(
                    muted(tr_format!("已选 {marked} 项", marked = marked), cx)
                        .id("instance-selection-count")
                        .role(Role::Status)
                        .flex_shrink_0()
                        .whitespace_nowrap(),
                )
            }))
            .actions(if list.multi_select || self.instance_export.is_some() {
                let actions = row();
                #[cfg(any(target_os = "linux", target_os = "android"))]
                let actions = actions.children(list.multi_select.then(|| {
                    Button::new(
                        "dedup-instance-mods",
                        if list.deduplicating {
                            tr!("正在去重…")
                        } else {
                            tr!("去重模组文件")
                        },
                    )
                    .tile()
                    .variant(ButtonVariant::Outline)
                    .state(ButtonState::disabled_if(
                        list.deduplicating || self.dedup_targets().count() < 2,
                    ))
                    .on_click(cx.listener(|view, _, _, cx| view.deduplicate_mods(cx)))
                }));
                actions.child(
                    Button::new(
                        "export-instances",
                        if self.instance_export.is_some() {
                            tr!("查看导出")
                        } else {
                            tr!("导出整合包")
                        },
                    )
                    .tile()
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
                row()
                    .child(
                        Button::new("import-instance", tr!("导入实例"))
                            .tile()
                            .variant(ButtonVariant::Outline)
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.pick_instance_source(true, window, cx)
                            })),
                    )
                    .child(
                        Button::new("import-modpack", tr!("导入整合包"))
                            .tile()
                            .variant(ButtonVariant::Outline)
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.pick_instance_source(false, window, cx)
                            })),
                    )
                    .child(
                        Button::labeled_icon(
                            "browse-modpacks",
                            tr!("下载整合包"),
                            IconName::Download,
                        )
                        .tile()
                        .variant(ButtonVariant::Outline)
                        .on_click(cx.listener(|view, _, window, cx| {
                            view.browse_resources(ResourceKind::Pack, None, window, cx)
                        })),
                    )
                    .child(
                        self.new_instance_button("new-instance", ButtonVariant::Primary, cx)
                            .track_focus(&list.create_focus),
                    )
            })
            .toolbar(toolbar)
            .track_scroll(&list.scroll);

        if visible.is_empty() {
            let caption = if self.library.instances.is_empty() {
                tr!("还没有实例。可以新建、导入实例或下载整合包。")
            } else {
                tr!("没有匹配的实例，请调整查询或清除筛选。")
            };
            return page.body(empty(caption, cx));
        }

        if self.appearance.instance_grid() && !list.multi_select {
            let cols = (f32::from(width - DESKTOP_MAIN_PADDING * 2.) / 230.)
                .floor()
                .clamp(1., 6.) as u16;
            return page.body(
                div()
                    .id("instance-grid")
                    .role(Role::List)
                    .aria_label(tr!("实例列表"))
                    .grid()
                    .grid_cols(cols)
                    .gap(if compact { SPACE_S2 } else { SPACE_S3 })
                    .children(visible.into_iter().map(|instance| {
                        let id = instance.id;
                        let tile = column()
                            .w_full()
                            .gap(if compact { SPACE_S1 } else { SPACE_S2 })
                            .py(if compact { px(0.) } else { SPACE_S1 })
                            .child(
                                row()
                                    .items_center()
                                    .child(instance_mark(instance, false, icon_size, cx))
                                    .child(
                                        column()
                                            .flex_1()
                                            .gap_0()
                                            .child(TEXT_BODY.apply(
                                                div().text_ellipsis().child(instance.name.clone()),
                                            ))
                                            .child(
                                                TEXT_CAPTION
                                                    .apply(muted(instance.version.clone(), cx)),
                                            ),
                                    )
                                    .child(icon(IconName::ChevronRight)),
                            )
                            .child(
                                row()
                                    .flex_wrap()
                                    .gap(SPACE_S2)
                                    .child(loader_tag(instance.loader, cx))
                                    .child(self.instance_status(instance, cx))
                                    .children(
                                        list.organizer
                                            .labels(id)
                                            .next()
                                            .map(|_| labels(list.organizer.labels(id), cx)),
                                    ),
                            );
                        div()
                            .id(("instance-tile", id))
                            .role(Role::ListItem)
                            .min_w_0()
                            .child(
                                Button::with_content(
                                    ("open-instance", id),
                                    instance.name.clone(),
                                    tile,
                                )
                                .tile()
                                .full_width()
                                .variant(ButtonVariant::Secondary)
                                .surface_opacity(field_surface.a)
                                .track_focus(&list.row_focus[&id])
                                .on_click(cx.listener(
                                    move |view, _, window, cx| view.open_detail(id, window, cx),
                                )),
                            )
                    })),
            );
        }

        let header = TEXT_LABEL.apply(
            row()
                .bg(field_surface)
                .px(list_inset)
                .min_h(TEXT_LABEL.line_height + SPACE_S2 * 2. + STROKE_DIVIDER)
                .border_b(STROKE_DIVIDER)
                .border_color(colors.border)
                .text_color(colors.text_muted)
                .children(list.multi_select.then(|| {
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
                }))
                .child(div().w(icon_size))
                .child(div().flex_1().child(tr!("名称")))
                .child(div().w(VERSION_COLUMN).child(tr!("游戏版本")))
                .child(div().w(LOADER_COLUMN).child(tr!("Mod 加载器")))
                .child(div().w(STATUS_COLUMN).child(tr!("状态")))
                .child(div().w(ICON_MEDIUM)),
        );
        page.body(
            div()
                .id("instance-list")
                .role(Role::List)
                .aria_label(tr!("实例列表"))
                .child(header)
                .children(visible.into_iter().map(|instance| {
                    let id = instance.id;
                    let checked = list.selected.contains(&id);
                    let content =
                        row()
                            .w_full()
                            .py(if compact { px(0.) } else { SPACE_S1 })
                            .children(list.multi_select.then(|| {
                                div()
                                    .w(SELECTION_COLUMN)
                                    .flex_shrink_0()
                                    .flex()
                                    .justify_center()
                                    .child(
                                        choice_mark(checked, cx)
                                            .border(STROKE_CONTROL)
                                            .border_color(colors.border_control),
                                    )
                            }))
                            .child(instance_mark(instance, false, icon_size, cx))
                            .child(
                                column()
                                    .flex_1()
                                    .gap(if compact { px(0.) } else { SPACE_S1 })
                                    // Reserve the same wrapping width as in multi-select.
                                    .when(!list.multi_select, |name| {
                                        name.pr(SELECTION_COLUMN + SPACE_S3)
                                    })
                                    .child(TEXT_BODY.apply(div().child(instance.name.clone())))
                                    .child(labels(
                                        instance.labels().chain(list.organizer.labels(id)),
                                        cx,
                                    )),
                            )
                            .child(
                                div()
                                    .w(VERSION_COLUMN)
                                    .flex_shrink_0()
                                    .child(instance.version.clone()),
                            )
                            .child(
                                div()
                                    .w(LOADER_COLUMN)
                                    .flex_shrink_0()
                                    .child(div().flex().child(loader_tag(instance.loader, cx))),
                            )
                            .child(
                                div()
                                    .w(STATUS_COLUMN)
                                    .flex_shrink_0()
                                    .child(self.instance_status(instance, cx)),
                            )
                            .child(div().w(ICON_MEDIUM).children(
                                (!list.multi_select).then(|| icon(IconName::ChevronRight)),
                            ));
                    let label = if list.multi_select {
                        tr_format!("选择实例 {}", instance.name)
                    } else {
                        tr_format!(
                            "查看{}，{}，{}",
                            instance.name,
                            instance.version,
                            instance.loader.label()
                        )
                    };
                    let button = Button::with_content(("open-instance", id), label, content)
                        .tile()
                        .full_width()
                        .variant(ButtonVariant::Ghost)
                        .surface_opacity(field_surface.a)
                        .track_focus(&list.row_focus[&id]);
                    let button = if list.multi_select {
                        button
                            .selected_row(checked)
                            .padding(list_inset, SPACE_S1 + STROKE_CONTROL)
                            .state(ButtonState::disabled_if(instance.directory.is_none()))
                    } else {
                        button
                    };
                    div()
                        .id(("instance-row", id))
                        .role(Role::ListItem)
                        .border_b(STROKE_DIVIDER)
                        .border_color(colors.border)
                        .child(button.on_click(cx.listener(move |view, _, window, cx| {
                            let list = &mut view.instance_list;
                            if list.multi_select {
                                if !list.selected.remove(&id) {
                                    list.selected.insert(id);
                                }
                                cx.notify();
                            } else {
                                view.open_detail(id, window, cx);
                            }
                        })))
                })),
        )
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
            .is_some_and(|instance| !self.instance_list.filtered(instance, cx))
        {
            self.instance_list.clear(window, cx);
        }
        reset_scroll(&self.instance_list.scroll);
    }

    pub(super) fn open_detail(&mut self, id: ItemId, window: &mut Window, cx: &mut Context<Self>) {
        let origin = if self.route == Route::Home {
            Route::Home
        } else {
            Route::Instances
        };
        let source = match origin {
            Route::Home => Some(self.home_details_focus.clone()),
            Route::Instances => self.instance_list.row_focus.get(&id).cloned(),
            _ => None,
        };
        self.show_detail(id, origin, DetailTab::Overview, window, cx);
        self.detail.origin_focus = source;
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
        self.detail.origin_focus = (origin == Route::Instances)
            .then(|| self.instance_list.row_focus.get(&id).cloned())
            .flatten();
        self.detail.tab = tab;
        self.detail.mods.reset(window, cx);
        self.detail.health = None;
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
        if self.detail.instance == Some(id) {
            self.navigate(Route::Detail(id), window, cx);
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

    fn leave_detail(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.navigate_back(self.detail.origin, window, cx);
        if let Some(focus) = &self.detail.origin_focus {
            focus.focus(window, cx);
        }
    }

    fn set_detail_tab(&mut self, tab: DetailTab, window: &mut Window, cx: &mut Context<Self>) {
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
        self.detail.health = None;
        self.detail.safe_launch = None;
        #[cfg(any(target_os = "linux", windows))]
        {
            self.detail.shortcut = None;
        }
        self.detail.recovery = None;
        self.detail.storage = None;
        self.detail.tab = tab;
        if let Route::Detail(id) = self.route {
            if tab == DetailTab::Settings {
                self.prepare_instance_settings(id, window, cx);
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
        compact_header: bool,
        safe_height: gpui_kit::Pixels,
        cx: &Context<Self>,
    ) -> PageScaffold {
        let Some(instance) = self.library.instance(id) else {
            return PageScaffold::new("missing-instance", tr!("实例"), DESKTOP_MAIN_PADDING)
                .body(empty(tr!("此实例已删除。"), cx));
        };
        let detail = &self.detail;
        let settings = detail
            .settings
            .get(&id)
            .filter(|_| detail.tab == DetailTab::Settings);
        let header_icon = settings.map_or(&instance.icon, |form| &form.icon.selected);
        let back = if detail.origin == Route::Home {
            tr!("返回首页")
        } else {
            tr!("返回实例")
        };
        let busy = self.instance_busy(id);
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
        let instance_actions =
            row()
                .child(
                    Button::new("remove-instance", tr!("删除实例"))
                        .footer_action()
                        .variant(ButtonVariant::DangerOutline)
                        .state(ButtonState::disabled_if(busy))
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.confirm_remove_instance(id, window, cx)
                        })),
                )
                .child(
                    Button::new("copy-instance", tr!("复制实例"))
                        .footer_action()
                        .variant(ButtonVariant::Outline)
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
                .children((detail.tab == DetailTab::Settings).then(|| {
                    let can_save = settings.is_some_and(|form| {
                        let name = form.name.read(cx).value();
                        let name = name.trim();
                        !busy
                            && instance.directory.is_some()
                            && !name.is_empty()
                            && form.game.error(&self.game_settings, cx).is_none()
                            && (name != instance.name
                                || form.game.values(cx) != instance.options
                                || form.icon.selected != instance.icon)
                    });
                    Button::new("save-instance-settings", tr!("保存设置"))
                        .footer_action()
                        .variant(ButtonVariant::Outline)
                        .state(ButtonState::disabled_if(!can_save))
                        .on_click(
                            cx.listener(move |view, _, _, cx| view.save_instance_settings(id, cx)),
                        )
                }));
        let launch = row().children(self.instance_download_button(id, cx));
        let launch = launch.children(self.launch_error_button(id, cx));
        let footer = row()
            .justify_between()
            .child(instance_actions)
            .child(launch.child(self.launch_button("detail-launch", id, cx)));

        let mut page = PageScaffold::new(
            ("instance-detail", id),
            instance.name.clone(),
            DESKTOP_MAIN_PADDING,
        );
        let back = Button::back("back-from-instance", back)
            .track_focus(&detail.back_focus)
            .on_click(cx.listener(|view, _, window, cx| view.leave_detail(window, cx)));
        let mut metadata = instance_meta(instance, cx);
        if let Some(back) = page.place_back(back, compact_header) {
            page = page.leading(
                row()
                    .justify_between()
                    .child(back)
                    .child(self.instance_status(instance, cx)),
            );
        } else {
            metadata = metadata
                .flex_wrap()
                .child(self.instance_status(instance, cx));
        }
        let page = page
            .identity(
                instance_icon_mark(instance, header_icon, true, SPACE_S12, cx),
                metadata,
            )
            .toolbar(tab)
            .separated()
            .track_scroll(&detail.scroll)
            .instance_footer(footer);

        match detail.tab {
            DetailTab::Overview => {
                let page = if compact_header {
                    page.actions(
                        self.instance_configuration_actions(instance, cx)
                            .flex_shrink_0(),
                    )
                } else {
                    page
                };
                page.body(self.instance_overview(instance, compact_header, cx))
            }
            DetailTab::Mods => {
                let short = safe_height < DESKTOP_MIN_CLIENT.height + MODS_ROW_MIN_HEIGHT * 2.;
                self.mods_page(page, instance, short, cx)
            }
            DetailTab::Content => self.content_page(page, instance, cx),
            DetailTab::Logs => page.body(self.instance_logs(id, compact_header, cx)),
            DetailTab::Settings => page.body(div().w_full().children(settings.map(|form| {
                let no_name = form.name.read(cx).value().trim().is_empty();
                column()
                    .child(self.instance_icon_entry(
                        instance,
                        &form.icon,
                        IconTarget::Instance(id),
                        cx,
                    ))
                    .child(form.fields(
                        no_name.then_some(tr!("请输入实例名称。")),
                        &self.game_settings,
                        self.appearance.workspace_surface(cx),
                        cx,
                    ))
            }))),
        }
    }

    fn instance_configuration_actions(&self, instance: &Instance, cx: &Context<Self>) -> Div {
        let id = instance.id;
        let busy = self.instance_busy(id);
        let pack_update =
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
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.open_pack_update(id, window, cx)
                        }))
                });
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

    fn instance_overview(
        &self,
        instance: &Instance,
        compact_header: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let enabled = instance.mods.iter().filter(|item| item.enabled).count();
        row()
            .items_start()
            .gap(if compact_header { SPACE_S3 } else { SPACE_S6 })
            .child(
                column()
                    .flex_1()
                    .min_w_0()
                    .gap(if compact_header { SPACE_S3 } else { SPACE_S6 })
                    .child(
                        self.workspace_panel(cx)
                            .child(
                                row()
                                    .justify_between()
                                    .child(TEXT_H3.apply(div().child(tr!("运行配置"))))
                                    .children((!compact_header).then(|| {
                                        self.instance_configuration_actions(instance, cx)
                                    })),
                            )
                            .child(runtime_summary(instance, Some(&self.game_settings), cx)),
                    )
                    .child(self.health_panel(instance.id, cx))
                    .child(self.safe_launch_panel(instance.id, cx))
                    .child(self.recovery_panel(instance.id, cx))
                    .child(self.storage_panel(instance.id, cx)),
            )
            .child(
                column()
                    .w(DESKTOP_INSPECTOR_WIDTH + SPACE_S12)
                    .when(compact_header, |sidebar| {
                        sidebar
                            .w(relative(0.42))
                            .max_w(DESKTOP_INSPECTOR_WIDTH + SPACE_S12)
                    })
                    .flex_shrink_0()
                    .gap(SPACE_S4)
                    .child(
                        self.workspace_panel(cx)
                            .items_start()
                            .child(TEXT_H3.apply(div().child(tr!("模组"))))
                            .child(TEXT_DETAIL.apply(muted(
                                {
                                    let count = instance.available_mod_updates();
                                    let updates = if count == 0 {
                                        String::new()
                                    } else {
                                        tr_format!(" - {count} 个可更新", count = count)
                                    };
                                    tr_format!(
                                        "已启用 {enabled} 个，共 {} 个{updates}",
                                        instance.mods.len(),
                                        enabled = enabled,
                                        updates = updates
                                    )
                                },
                                cx,
                            )))
                            .child(
                                Button::new("overview-mods", tr!("管理模组"))
                                    .tile()
                                    .variant(ButtonVariant::Outline)
                                    .on_click(cx.listener(|view, _, window, cx| {
                                        view.set_detail_tab(DetailTab::Mods, window, cx)
                                    })),
                            ),
                    )
                    .child(
                        self.workspace_panel(cx)
                            .items_start()
                            .child(TEXT_H3.apply(div().child(tr!("内容"))))
                            .child(div().w_full().children(ResourceKind::CONTENT.chunks(2).map(
                                |kinds| {
                                    row().gap(SPACE_S4).children(kinds.iter().map(|&kind| {
                                        div().flex_1().child(field_row(
                                            kind.label(),
                                            instance.content_count(kind).to_string(),
                                            cx,
                                        ))
                                    }))
                                },
                            )))
                            .child(
                                Button::new("overview-content", tr!("内容管理"))
                                    .tile()
                                    .variant(ButtonVariant::Outline)
                                    .on_click(cx.listener(|view, _, window, cx| {
                                        view.set_detail_tab(DetailTab::Content, window, cx)
                                    })),
                            ),
                    )
                    .child(self.organization_panel(instance.id, cx))
                    .map(|column| {
                        #[cfg(any(target_os = "linux", windows))]
                        let column = column.child(self.shortcut_panel(instance.id, cx));
                        column
                    }),
            )
    }

    fn save_instance_settings(&mut self, id: ItemId, cx: &mut Context<Self>) {
        if self.route != Route::Detail(id) || !self.detail.is_editing(id) || self.instance_busy(id)
        {
            return;
        }
        let (Some(form), Some(instance)) =
            (self.detail.settings.get(&id), self.library.instance_mut(id))
        else {
            return;
        };
        let name = form.name.read(cx).value().trim().to_owned();
        let options = form.game.values(cx);
        if !name.is_empty() && form.game.error(&self.game_settings, cx).is_none() {
            if let Err(error) = store::save_settings(instance, &name, &options, &form.icon.selected)
            {
                self.notify_error(tr_format!("保存实例设置失败：{error:#}", error = error), cx);
                return;
            }
            instance.name = name;
            instance.options = options;
            instance.icon = form.icon.selected.clone();
            self.notify_success(tr!("已保存实例设置"), cx);
        }
    }

    fn confirm_remove_instance(&mut self, id: ItemId, window: &mut Window, cx: &mut Context<Self>) {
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
                    view.instance_list.query.focus_handle(cx).focus(window, cx);
                }
                view.notify_success(tr!("已删除实例"), cx);
            },
        );
    }

    pub(super) fn instance_status(&self, instance: &Instance, cx: &App) -> Div {
        if let Some((label, tone)) = self.game_launch.status(instance.id) {
            return status(label, tone, cx);
        }
        let (label, tone) = self
            .instance_install_state(instance.id)
            .unwrap_or((tr!("已安装"), StatusTone::Success));
        status(label, tone, cx)
    }
}
