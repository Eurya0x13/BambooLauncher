mod content;
pub(super) mod export;
mod health;
#[cfg(not(target_os = "android"))]
mod incoming;
mod lan;
mod management;
mod menu;
#[cfg(target_os = "android")]
mod mobile;
mod mods;
mod organize;
mod overview;
mod recovery;
mod rows;
mod safe;
#[cfg(not(target_os = "android"))]
mod shortcut;
pub(super) mod storage;
mod tools;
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
    SelectFieldState, StatusTone, checkbox, checkbox_mark, icon, palette, search_field_on,
    select_field_on, status, tabs, tokens::*,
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
        InstanceForm, column, empty, field_row, input, instance_icon_mark, instance_mark, labels,
        muted, reset_scroll, row, runtime_summary, select,
    },
};
use content::ContentPage;
use mods::ModPage;

// Both management tabs reserve the first row for actions and the second
// for mutually exclusive choices. Keep the count visible when space is tight.
fn management_toolbar(
    actions: Div,
    filters: impl IntoElement,
    divider: gpui_kit::Hsla,
    feedback: Option<Div>,
    count: String,
    short: bool,
    cx: &App,
) -> Div {
    column()
        .w_full()
        .when(short, |bar| bar.gap(SPACE_S1))
        .child(actions.items_end().when(short, |bar| bar.gap(SPACE_S1)))
        .child(
            row()
                .when(short, |bar| bar.gap(SPACE_S1))
                .border_b(STROKE_DIVIDER)
                .border_color(divider)
                .child(filters)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .children(feedback),
                )
                .child(TEXT_CAPTION.apply(muted(count, cx)).flex_shrink_0()),
        )
}

const INSTANCE_ICON: gpui_kit::Pixels = BUTTON_MEDIUM;
const SELECTION_COLUMN: gpui_kit::Pixels = CONTROL_DESKTOP_MIN_TARGET;
pub(super) struct InstanceList {
    organizer: organize::Organizer,
    query: Entity<InputState>,
    version: Entity<SelectFieldState<Option<String>>>,
    loader: Entity<SelectFieldState<Option<Loader>>>,
    grid_scroll: ScrollHandle,
    rows: rows::Rows,
    pub create_focus: FocusHandle,
    export_focus: FocusHandle,
    row_focus: HashMap<ItemId, FocusHandle>,
    pub(super) filters_expanded: bool,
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
            grid_scroll: ScrollHandle::new(),
            rows: rows::Rows::default(),
            create_focus: cx.focus_handle(),
            export_focus: cx.focus_handle(),
            filters_expanded: false,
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

    fn reset_scroll(&self) {
        reset_scroll(&self.grid_scroll);
        self.rows.reset_scroll();
    }

    fn filter<'a>(&'a self, cx: &'a App) -> impl Fn(&Instance) -> bool + 'a {
        let query = self.query.read(cx).value().trim().to_lowercase();
        let game = self
            .version
            .read(cx)
            .selected_value()
            .and_then(Option::as_deref);
        let loader = self.loader.read(cx).selected_value().copied().flatten();
        let group = self.organizer.filter.read(cx).selected_value();

        move |instance| {
            game.is_none_or(|game| game == instance.version)
                && loader.is_none_or(|loader| loader == instance.loader)
                && self.organizer.matches(instance.id, group)
                && (query.is_empty() || instance.name.to_lowercase().contains(&query))
        }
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
        self.reset_scroll();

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
    Tools,
    Logs,
}

impl DetailTab {
    const ALL: [Self; 6] = [
        Self::Overview,
        Self::Mods,
        Self::Content,
        Self::Settings,
        Self::Tools,
        Self::Logs,
    ];
    const LABELS: [&'static str; 6] = ["概览", "模组管理", "内容管理", "实例设置", "工具", "日志"];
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

    fn instance_filters(
        list: &InstanceList,
        surface: gpui_kit::Hsla,
        spread: bool,
        cx: &App,
    ) -> Div {
        let field = || {
            div().when_else(
                spread,
                |field| field.flex_1().min_w_0(),
                |field| field.w(SPACE_S12 * 3.),
            )
        };

        row()
            .child(field().child(select_field_on(
                "instance-group-filter",
                tr!("实例分组"),
                tr!("全部实例"),
                &list.organizer.filter,
                surface,
                cx,
            )))
            .child(field().child(select_field_on(
                "instance-version-filter",
                tr!("游戏版本"),
                tr!("全部版本"),
                &list.version,
                surface,
                cx,
            )))
            .child(field().child(select_field_on(
                "instance-loader-filter",
                tr!("Mod 加载器"),
                tr!("全部加载器"),
                &list.loader,
                surface,
                cx,
            )))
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
        let shell = cx.weak_entity();
        let colors = palette(cx);

        gpui_kit::base::Popover::new("instance-import-menu")
            .anchor(gpui_kit::Anchor::TopLeft)
            .offset(SPACE_S1)
            .trigger_with(move |_, _, _| {
                Button::with_content(
                    "instance-import",
                    tr!("导入"),
                    row()
                        .gap(SPACE_S2)
                        .child(tr!("导入"))
                        .child(icon(IconName::ChevronDown)),
                )
                .tile()
                .variant(ButtonVariant::Outline)
                .into_any_element()
            })
            .content(move |_, _, cx| {
                let popup = cx.weak_entity();

                column()
                    .w(px(180.))
                    .gap_0()
                    .bg(colors.surface)
                    .border(STROKE_CONTROL)
                    .border_color(colors.border_control)
                    .children(
                        [
                            ("import-instance", tr!("导入实例"), true),
                            ("import-modpack", tr!("导入整合包"), false),
                        ]
                        .map(|(id, label, instance)| {
                            let shell = shell.clone();
                            let popup = popup.clone();

                            Button::new(id, label)
                                .tile()
                                .full_width()
                                .variant(ButtonVariant::Ghost)
                                .on_click(move |_, window, cx| {
                                    let _ = popup.update(cx, |state, cx| state.dismiss(window, cx));
                                    let _ = shell.update(cx, |view, cx| {
                                        view.pick_instance_source(instance, window, cx)
                                    });
                                })
                        }),
                    )
            })
    }

    pub(super) fn instances_page(
        &mut self,
        width: gpui_kit::Pixels,
        compact_header: bool,
        collapse_filters: bool,
        cx: &Context<Self>,
    ) -> PageScaffold {
        let field_surface = self.appearance.workspace_surface(cx);
        let list = &self.instance_list;
        let colors = palette(cx);
        let compact = self.appearance.compact_instances();
        let icon_size = if compact { BUTTON_SMALL } else { INSTANCE_ICON };

        let list_inset = SPACE_S3 + STROKE_CONTROL;
        let mut visible: Vec<_> = {
            let matches = list.filter(cx);

            self.library
                .instances
                .iter()
                .enumerate()
                .filter(|(_, item)| matches(item))
                .collect()
        };

        list.organizer.sort(&mut visible, cx);
        let selectable: Vec<_> = visible
            .iter()
            .filter(|(_, item)| item.directory.is_some())
            .map(|(_, item)| item.id)
            // Outside multi-select the toolbar only needs to know if any are available.
            .take(if list.multi_select { visible.len() } else { 1 })
            .collect();
        let marked = selectable
            .iter()
            .filter(|id| list.selected.contains(id))
            .count();
        let grid = self.appearance.instance_grid();
        let has_selectable = !selectable.is_empty();
        let all = has_selectable && marked == selectable.len();
        let select_all = list.multi_select.then(|| {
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

        let (grid_select_all, list_select_all) = if grid {
            (select_all, None)
        } else {
            (None, select_all)
        };

        let mobile = cfg!(target_os = "android");
        let toolbar = row()
            .items_end()
            .when(mobile, |r| r.gap(SPACE_S2))
            .child(div().flex_1().min_w_0().child(search_field_on(
                "instance-query",
                tr!("查询名称"),
                !collapse_filters,
                &list.query,
                field_surface,
                cx,
            )))
            .when(!collapse_filters, |toolbar| {
                let filters = Self::instance_filters(list, field_surface, mobile, cx);

                toolbar.child(
                    filters.when(mobile, |r| r.flex_1().flex_grow(2.).min_w_0().gap(SPACE_S2)),
                )
            });
        // Keep the page title readable beside the translated import and create actions.
        let narrow = compact_header && width < px(560.) * self.appearance.ui_scale();
        let count = (list.multi_select || !self.library.instances.is_empty()).then(|| {
            let (id, caption) = if list.multi_select {
                (
                    "instance-selection-count",
                    tr_format!("已选 {marked} 项", marked = marked),
                )
            } else {
                (
                    "instance-result-count",
                    tr_format!("共 {} 项", visible.len()),
                )
            };

            TEXT_LABEL.apply(
                muted(caption, cx)
                    .id(id)
                    .role(Role::Status)
                    .whitespace_nowrap(),
            )
        });
        let (title_count, library_count) = if narrow { (None, count) } else { (count, None) };

        let switcher = row()
            .border_b(STROKE_DIVIDER)
            .border_color(self.appearance.workspace_divider(cx))
            .flex_wrap()
            .gap(SPACE_S2)
            .child(
                row()
                    .flex_1()
                    .min_w(ui_length(px(120.)))
                    .child(TEXT_H3.apply(div().text_color(colors.accent).child("01")))
                    .child(TEXT_H3.apply(div().child(tr!("实例库"))))
                    .children(library_count),
            )
            .child(tabs(
                "instance-view-tabs",
                &[tr!("列表"), tr!("网格")],
                usize::from(grid),
                field_surface.a,
                cx.listener(|view, index, _, cx| view.set_instance_grid(*index == 1, cx)),
                cx,
            ))
            .children(grid_select_all.map(|check| {
                check
                    .min_h(BUTTON_MEDIUM)
                    .gap(SPACE_S1)
                    .child(TEXT_LABEL.centered_label(div(), tr!("全选当前结果"), 1.0))
            }))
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
                    !list.multi_select && !has_selectable,
                ))
                .on_click(cx.listener(|view, _, _, cx| {
                    view.instance_list.multi_select = !view.instance_list.multi_select;
                    view.instance_list.selected.clear();
                    cx.notify();
                })),
            );
        let page = PageScaffold::new("instances-page", tr!("实例"), DESKTOP_MAIN_PADDING)
            .title_companion(title_count)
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
                    .when(compact_header, |actions| {
                        actions.gap(SPACE_S2).flex_wrap().justify_end()
                    })
                    .child(self.instance_import_menu(cx))
                    .child(
                        if narrow {
                            Button::icon_only(
                                "browse-modpacks",
                                tr!("下载整合包"),
                                IconName::Download,
                            )
                        } else {
                            Button::labeled_icon(
                                "browse-modpacks",
                                tr!("下载整合包"),
                                IconName::Download,
                            )
                        }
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
            .toolbar(
                column()
                    .gap(SPACE_S2)
                    .child(toolbar)
                    .children(
                        (collapse_filters && list.filters_expanded)
                            .then(|| Self::instance_filters(list, field_surface, true, cx)),
                    )
                    .child(switcher),
            );

        if visible.is_empty() {
            let caption = if self.library.instances.is_empty() {
                tr!("还没有实例。可以新建、导入实例或下载整合包。")
            } else {
                tr!("没有匹配的实例，请调整查询或清除筛选。")
            };

            return page.body(empty(caption, cx));
        }

        if grid {
            let gap = if compact || mobile { SPACE_S2 } else { px(14.) };
            let min_tile = if mobile {
                px(228.) * self.appearance.ui_scale()
            } else {
                px(220.)
            };

            let cols = (f32::from(width - DESKTOP_MAIN_PADDING * 2. + gap)
                / f32::from(min_tile + gap))
            .floor()
            .clamp(1., 6.) as u16;

            return page.track_scroll(&list.grid_scroll).body(
                div()
                    .id("instance-grid")
                    .role(Role::List)
                    .aria_label(tr!("实例列表"))
                    .grid()
                    .grid_cols(cols)
                    .gap(gap)
                    .children(visible.into_iter().map(|(_, instance)| {
                        let id = instance.id;
                        let checked = list.selected.contains(&id);

                        let tile = if mobile {
                            column()
                                .w_full()
                                .gap(SPACE_S1)
                                .child(
                                    row()
                                        .gap(SPACE_S2)
                                        .child(instance_mark(instance, false, BUTTON_SMALL, cx))
                                        .child(
                                            column()
                                                .flex_1()
                                                .gap_0()
                                                .child(TEXT_LABEL.apply(
                                                    div().truncate().child(instance.name.clone()),
                                                ))
                                                .child(
                                                    TEXT_CAPTION.apply(
                                                        muted(
                                                            format!(
                                                                "{}  /  {}",
                                                                instance.version,
                                                                instance.loader.label()
                                                            ),
                                                            cx,
                                                        )
                                                        .truncate(),
                                                    ),
                                                ),
                                        )
                                        .child(if list.multi_select {
                                            checkbox_mark(checked, cx).into_any_element()
                                        } else {
                                            icon(IconName::ChevronRight).into_any_element()
                                        }),
                                )
                                .child(
                                    row()
                                        .gap(SPACE_S2)
                                        .justify_between()
                                        .child(TEXT_CAPTION.apply(
                                            self.instance_status(instance, cx).min_w_0().truncate(),
                                        ))
                                        .children(list.organizer.labels(id).next().map(|_| {
                                            div().min_w_0().overflow_hidden().child(labels(
                                                list.organizer.labels(id).take(1),
                                                checked,
                                                cx,
                                            ))
                                        })),
                                )
                        } else {
                            column()
                                .w_full()
                                .gap(if compact { SPACE_S2 } else { SPACE_S3 })
                                .child(
                                    row()
                                        .items_start()
                                        .justify_between()
                                        .child(instance_mark(
                                            instance,
                                            false,
                                            if compact { icon_size } else { px(42.) },
                                            cx,
                                        ))
                                        .child(TEXT_CAPTION.apply(
                                            self.instance_status(instance, cx).min_w_0().truncate(),
                                        )),
                                )
                                .child(
                                    TEXT_H3.apply(
                                        div()
                                            .w_full()
                                            .h(ui_length(TEXT_H3.line_height * 2.))
                                            .whitespace_normal()
                                            .line_clamp(2)
                                            .text_ellipsis()
                                            .child(instance.name.clone()),
                                    ),
                                )
                                .children(
                                    list.organizer
                                        .labels(id)
                                        .next()
                                        .map(|_| labels(list.organizer.labels(id), checked, cx)),
                                )
                                .child(
                                    row()
                                        .gap(SPACE_S2)
                                        .child(
                                            TEXT_LABEL.apply(
                                                muted(
                                                    format!(
                                                        "{}  /  {}",
                                                        instance.version,
                                                        instance.loader.label()
                                                    ),
                                                    cx,
                                                )
                                                .flex_1()
                                                .min_w_0()
                                                .truncate(),
                                            ),
                                        )
                                        .child(if list.multi_select {
                                            checkbox_mark(checked, cx).into_any_element()
                                        } else {
                                            icon(IconName::ChevronRight).into_any_element()
                                        }),
                                )
                        };

                        div()
                            .id(("instance-tile", id))
                            .flex()
                            .flex_col()
                            .role(Role::ListItem)
                            .min_w_0()
                            .child(
                                self.instance_menu(
                                    instance,
                                    Button::with_content(
                                        ("open-instance", id),
                                        if list.multi_select {
                                            tr_format!("选择实例 {}", instance.name)
                                        } else {
                                            instance.name.clone()
                                        },
                                        tile,
                                    )
                                    .tile()
                                    .full_width()
                                    .variant(ButtonVariant::Secondary)
                                    .fill_height(if mobile {
                                        if compact { px(68.) } else { px(76.) }
                                    } else if compact {
                                        px(128.)
                                    } else {
                                        px(174.)
                                    })
                                    .padding(
                                        if mobile || compact {
                                            SPACE_S2
                                        } else {
                                            SPACE_S4
                                        },
                                        if mobile || compact {
                                            SPACE_S2
                                        } else {
                                            SPACE_S4
                                        },
                                    )
                                    .surface_opacity(field_surface.a)
                                    .track_focus(&list.row_focus[&id])
                                    .when(list.multi_select, |button| {
                                        button.selected(checked).state(ButtonState::disabled_if(
                                            instance.directory.is_none(),
                                        ))
                                    })
                                    .on_click(cx.listener(
                                        move |view, _, window, cx| {
                                            view.activate_instance(id, window, cx)
                                        },
                                    )),
                                    cx.weak_entity(),
                                ),
                            )
                    })),
            );
        }

        let columns = rows::Columns::for_width(width);
        let divider = self.appearance.workspace_divider(cx);
        let header = column()
            .gap_0()
            .flex_shrink_0()
            .when(!self.appearance.has_backdrop(), |header| {
                header.border_t(STROKE_DIVIDER).border_color(colors.text)
            })
            .child(
                TEXT_LABEL.apply(
                    row()
                        .px(ui_length(list_inset))
                        .min_h(BUTTON_MEDIUM)
                        .border_b(STROKE_DIVIDER)
                        .border_color(divider)
                        .text_color(colors.text_muted)
                        .child(
                            div()
                                .w(SELECTION_COLUMN)
                                .flex_shrink_0()
                                .when(!list.multi_select, |cell| cell.child("#"))
                                .children(list_select_all),
                        )
                        .child(div().flex_1().min_w_0().truncate().child(tr!("实例名称")))
                        .child(
                            div()
                                .w(columns.version)
                                .flex_shrink_0()
                                .child(tr!("游戏版本")),
                        )
                        .child(div().w(columns.loader).flex_shrink_0().child(tr!("加载器")))
                        .child(div().w(columns.status).flex_shrink_0().child(tr!("状态")))
                        .child(div().w(ICON_MEDIUM).flex_shrink_0()),
                ),
            );
        let list = &mut self.instance_list;
        let rows = list.rows.render(
            &visible,
            &list.row_focus,
            columns,
            compact,
            self.appearance.ui_scale(),
            cx,
        );

        page.fixed_body().body(header).body(rows)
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

        self.instance_list.reset_scroll();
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

    pub(super) fn step_back_detail(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.detail.tab == DetailTab::Mods
            && (self.dismiss_mod_audit(cx) || self.clear_mod_selection(cx))
        {
            return;
        }

        if self.detail.tab == DetailTab::Content && self.dismiss_world_backups(cx) {
            return;
        }

        if self.detail.tab == DetailTab::Logs && self.dismiss_history_subview(cx) {
            return;
        }

        self.leave_detail(window, cx);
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
        self.dismiss_tool();
        reset_scroll(&self.detail.lan_scroll);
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
        layout: WorkspaceLayout,
        safe_height: gpui_kit::Pixels,
        cx: &Context<Self>,
    ) -> PageScaffold {
        let compact_header = layout.compact;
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
        let back = match detail.origin {
            Route::Home => tr!("返回首页"),
            Route::Settings => tr!("返回游戏目录"),
            _ => tr!("返回实例"),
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
                .when(compact_header, |actions| actions.flex_wrap().gap(SPACE_S2))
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
                    Button::labeled_icon("copy-instance", tr!("复制实例"), IconName::Copy)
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

                    Button::labeled_icon("save-instance-settings", tr!("保存设置"), IconName::Save)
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

        let page = PageScaffold::new(
            ("instance-detail", id),
            instance.name.clone(),
            DESKTOP_MAIN_PADDING,
        );
        let mut page = page.large_title(!compact_header && safe_height >= px(720.));
        let back = if compact_header {
            Button::back("back-from-instance", back)
        } else {
            Button::new("back-from-instance", back)
                .tile()
                .variant(ButtonVariant::Outline)
        }
        .track_focus(&detail.back_focus)
        .on_click(cx.listener(|view, _, window, cx| view.leave_detail(window, cx)));
        let back = page.place_back(back, compact_header);
        let mark = instance_icon_mark(instance, header_icon, true, SPACE_S12, cx);
        let description = format!(
            "Minecraft {} - {}",
            instance.version,
            instance.loader.label()
        );
        let metadata = TEXT_DETAIL.apply(muted(description, cx));
        let status = self.instance_status(instance, cx);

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
            let actions = row()
                .flex_shrink_0()
                .gap(SPACE_S4)
                .child(status)
                .children(back);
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
                layout.stack_overview(self.appearance.ui_scale()),
                spacious,
                cx,
            )),
            DetailTab::Mods => self.mods_page(page, instance, short, cx),
            DetailTab::Content => self.content_page(page, instance, short, cx),
            DetailTab::Tools => self.tools_page(page, id, layout, spacious, cx),
            DetailTab::Logs => self.instance_logs(page, id, compact_header, short, cx),
            DetailTab::Settings => page.body(div().w_full().children(settings.map(|form| {
                let no_name = form.name.read(cx).value().trim().is_empty();
                let surface = self.appearance.workspace_surface(cx);
                let icon =
                    self.instance_icon_entry(instance, &form.icon, IconTarget::Instance(id), cx);
                let name = form.name_field(no_name.then_some(tr!("请输入实例名称。")), surface, cx);

                let identity = if compact_header {
                    column().child(icon).child(name)
                } else {
                    row()
                        .gap(SPACE_S4)
                        .child(div().flex_1().min_w_0().child(name))
                        .child(div().w(DESKTOP_INSPECTOR_WIDTH + SPACE_S12).child(icon))
                };

                column()
                    .gap(if compact_header { SPACE_S3 } else { SPACE_S6 })
                    .child(
                        self.detail_tile(compact_header, cx)
                            .gap(SPACE_S3)
                            .child(self.detail_section("01", tr!("基本设置"), cx))
                            .child(identity),
                    )
                    .child(
                        self.detail_tile(compact_header, cx)
                            .child(self.detail_section("02", tr!("实例游戏设置"), cx))
                            .child(form.game.detail_panel(&self.game_settings, surface, cx)),
                    )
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
