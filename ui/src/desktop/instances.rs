mod content;
mod desk;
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
mod preferences;
mod recovery;
mod rows;
mod safe;
#[cfg(not(target_os = "android"))]
mod shortcut;
mod stage;
pub(super) mod storage;
mod tools;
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
    Button, ButtonState, ButtonVariant, Choice, ControlSize, IconName, Indicator, InputState,
    StatusTone, checkbox, checkbox_mark, icon, palette, status, tabs, tokens::*,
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
        InstanceForm, column, empty, field_row, input, instance_icon_mark, instance_mark, muted,
        reset_scroll, row, runtime_summary, select,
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

pub(super) use bamboo_ui_instances::InstanceList;
use bamboo_ui_instances::{Order, Scope, version_choices};
pub(super) fn new_list(
    instances: &[Instance],
    window: &mut Window,
    cx: &mut Context<AppShell>,
) -> InstanceList {
    let query = input("搜索实例", window, cx, AppShell::instance_filter_changed);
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

    let order = select(
        vec![
            Choice::localized(Order::Default, "默认排序"),
            Choice::localized(Order::Name, "实例名称"),
            Choice::localized(Order::Recent, "最近游玩"),
            Choice::localized(Order::Version, "游戏版本"),
        ],
        Order::Default,
        window,
        cx,
        |view, _, cx| view.instance_filter_changed(cx),
    );

    InstanceList {
        order,
        scope: Scope::All,
        organizer: organize::new_organizer(instances, window, cx),
        query,
        version,
        loader,
        grid_scroll: gpui_kit::UniformListScrollHandle::new(),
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

pub(super) use bamboo_ui_model::DetailTab;

pub(super) struct InstanceDetail {
    instance: Option<ItemId>,
    pub origin: Route,
    origin_focus: Option<FocusHandle>,
    back_focus: FocusHandle,
    pub(super) pack_update_focus: FocusHandle,
    pub(super) tab: DetailTab,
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

    fn instance_filters(list: &InstanceList, narrow: bool, cx: &App) -> Div {
        use crate::design_system::menu_field;
        let field = || div().min_w_0().flex_1();

        row()
            .gap(SPACE_S2)
            .children(narrow.then(|| field().child(Self::instance_group(list, cx))))
            .child(field().child(menu_field(
                "instance-version-filter",
                tr!("游戏版本"),
                &list.version,
                tr!("全部版本"),
                None,
                cx,
            )))
            .child(field().child(menu_field(
                "instance-loader-filter",
                tr!("Mod 加载器"),
                &list.loader,
                tr!("全部加载器"),
                None,
                cx,
            )))
            .child(field().child(menu_field(
                "instance-order",
                tr!("排序"),
                &list.order,
                tr!("默认排序"),
                None,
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
                        .child(icon(IconName::Download))
                        .child(tr!("导入")),
                )
                .tile()
                .variant(ButtonVariant::Ghost)
                .into_any_element()
            })
            .content(move |_, _, cx| {
                let popup = cx.weak_entity();

                column()
                    .w(px(180.))
                    .gap_0()
                    .bg(colors.surface)
                    .rounded(RADIUS_CONTROL)
                    .border(STROKE_CONTROL)
                    .border_color(colors.border_control)
                    .children(
                        [
                            ("import-instance", tr!("导入实例"), Some(true)),
                            ("import-modpack", tr!("导入整合包"), Some(false)),
                            ("browse-modpacks", tr!("下载整合包"), None),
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
                                        if let Some(import) = instance {
                                            view.pick_instance_source(import, window, cx)
                                        } else {
                                            let kind = ResourceKind::Pack;
                                            view.browse_resources(kind, None, window, cx)
                                        }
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
        height: gpui_kit::Pixels,
        window: &Window,
        cx: &Context<Self>,
    ) -> PageScaffold {
        let list = &self.instance_list;
        let colors = super::home::palette(cx);
        let compact = self.appearance.compact_instances();
        let scale = self.appearance.ui_scale();
        let layout = rows::Shelf::new(width, height, scale, compact);
        let narrow = width < px(660.) * scale;
        let snug = layout.short || width < px(800.) * scale;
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

        let count = if list.multi_select {
            tr_format!("已选 {marked} 项", marked = marked)
        } else {
            visible.len().to_string()
        };
        let title = row()
            .child(
                muted(count, cx)
                    .id("instance-result-count")
                    .role(Role::Status)
                    .text_size(ui_length(px(if layout.short { 14. } else { 16. }))),
            )
            .when(!narrow, |row| {
                row.child(div().ml(SPACE_S2).h(px(18.)).w(px(1.)).bg(colors.border))
                    .child(Self::instance_group(list, cx))
            });
        let updates = self
            .library
            .instances
            .iter()
            .filter(|instance| {
                list.organizer
                    .matches(instance.id, list.organizer.filter.read(cx).selected_value())
                    && instance.available_mod_updates() > 0
            })
            .count();
        let underline = Indicator::new(
            "instance-scope-marker",
            list.scope as usize,
            true,
            colors.accent,
        );
        let scopes = row()
            .relative()
            .gap(if snug { SPACE_S3 } else { px(28.) })
            .child(underline.clone())
            .children(
                [
                    (Scope::All, tr!("全部")),
                    (Scope::Favorites, tr!("已收藏")),
                    (Scope::Updates, tr!("可更新")),
                ]
                .map(|(scope, label)| {
                    let selected = list.scope == scope;
                    let line = underline.clone();
                    Button::animated(("instance-scope", scope as usize), label, 180, move |f| {
                        row()
                            .gap(SPACE_S1)
                            .h(ui_length(if snug { px(40.) } else { px(51.) }))
                            .pb(if snug { SPACE_S1 } else { SPACE_S2 })
                            .text_size(ui_length(if snug { px(14.) } else { px(16.) }))
                            .text_color(if selected {
                                colors.accent
                            } else {
                                colors.text_muted.blend(colors.text.opacity(f.hover))
                            })
                            .relative()
                            .when(selected, |bar| bar.child(line.target()))
                            .child(label)
                            .when(scope == Scope::Updates && updates != 0, |bar| {
                                bar.child(
                                    TEXT_CAPTION.apply(
                                        div()
                                            .px(SPACE_S1)
                                            .rounded(SPACE_S1)
                                            .bg(colors.surface_selected)
                                            .text_color(colors.accent)
                                            .child(updates.to_string()),
                                    ),
                                )
                            })
                    })
                    .selected_in_content(selected)
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.instance_list.scope = scope;
                        view.instance_filter_changed(cx);
                    }))
                }),
            );
        let slider = Indicator::new(
            "instance-view-marker",
            usize::from(grid),
            false,
            colors.surface,
        );
        let views = row()
            .relative()
            .gap_0()
            .p(px(2.))
            .rounded(px(10.))
            .border(STROKE_DIVIDER)
            .border_color(colors.border)
            .bg(colors.surface_hover)
            .g2(Curve::Control)
            .child(slider.clone())
            .children(
                [
                    (true, tr!("网格"), IconName::LayoutGrid),
                    (false, tr!("列表"), IconName::List),
                ]
                .map(|(is_grid, label, glyph)| {
                    let active = is_grid == grid;
                    let thumb = slider.clone();
                    Button::animated(
                        ("instance-view", usize::from(is_grid)),
                        label,
                        160,
                        move |f| {
                            row()
                                .justify_center()
                                .w(px(35.))
                                .h(px(30.))
                                .rounded(px(7.))
                                .relative()
                                .when(active, |tab| tab.child(thumb.target()))
                                .when(!active, |tab| {
                                    tab.bg(colors.surface.opacity(f.hover * 0.5))
                                        .g2(Curve::Chip)
                                })
                                .text_color(if active {
                                    colors.text
                                } else {
                                    colors.text_muted
                                })
                                .child(super::home::effects::glyph(glyph, 17., 0., 1.))
                        },
                    )
                    .layout_scale(0.8)
                    .selected_in_content(active)
                    .on_click(
                        cx.listener(move |view, _, _, cx| view.set_instance_grid(is_grid, cx)),
                    )
                }),
            );
        let tools = row()
            .gap(if snug { SPACE_S1 } else { px(10.) })
            .when(narrow, |tools| tools.w_full())
            .child(
                div()
                    .when_else(
                        narrow,
                        |el| el.flex_1().min_w_0(),
                        |el| el.w((width * 0.17).clamp(px(155.), px(286.))),
                    )
                    .child(self.instance_search(window, cx)),
            )
            .child(
                Button::icon_only(
                    "instance-filter-disclosure",
                    if list.filters_expanded {
                        tr!("收起筛选")
                    } else {
                        tr!("展开筛选")
                    },
                    IconName::Funnel,
                )
                .variant(ButtonVariant::Ghost)
                .selected(list.filters_expanded)
                .on_click(cx.listener(|view, _, _, cx| {
                    let list = &mut view.instance_list;
                    list.filters_expanded = !list.filters_expanded;
                    cx.notify();
                })),
            )
            .child(views)
            .child(
                Button::new(
                    "instance-multiselect",
                    if list.multi_select {
                        tr!("完成")
                    } else {
                        tr!("选择")
                    },
                )
                .variant(ButtonVariant::AccentGhost)
                .padding(SPACE_S1, SPACE_S1)
                .state(ButtonState::disabled_if(
                    !list.multi_select && !has_selectable,
                ))
                .on_click(cx.listener(|view, _, _, cx| {
                    view.instance_list.multi_select = !view.instance_list.multi_select;
                    view.instance_list.selected.clear();
                    cx.notify();
                })),
            );
        let toolbar = if narrow {
            column().gap_0().child(tools).child(scopes)
        } else {
            row()
                .justify_between()
                .child(scopes)
                .child(tools.mb(if snug { px(0.) } else { SPACE_S2 }))
        };
        let page = PageScaffold::new("instances-page", tr!("实例管理"), layout.padding)
            .large_title(!layout.short && !snug)
            .header_padding(
                if layout.short {
                    px(5.)
                } else {
                    (height * 0.048).clamp(px(24.), px(48.))
                },
                px(0.),
            )
            .title_companion(Some(title))
            .actions(if list.multi_select || self.instance_export.is_some() {
                let actions = row().gap(SPACE_S2).children(select_all);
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
                    .child(self.create_instance_action(layout.short, cx))
            })
            .toolbar(
                column()
                    .gap(SPACE_S2)
                    .when(!layout.short, |el| {
                        el.pt((height * 0.032).clamp(px(20.), px(40.)) - SPACE_S3)
                    })
                    .child(toolbar.border_b(STROKE_DIVIDER).border_color(colors.border))
                    .children(
                        list.filters_expanded
                            .then(|| Self::instance_filters(list, narrow, cx)),
                    ),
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
            return page.fixed_body().body(self.card_grid(visible, layout, cx));
        }

        let list = &mut self.instance_list;
        let owner = cx.weak_entity();
        let rows = list.rows.render(
            &visible,
            &list.row_focus,
            layout.row_height(),
            move |index, cx| {
                let Some(shell) = owner.upgrade() else {
                    return div().into_any_element();
                };

                let view = shell.read(cx);
                let order = &view.instance_list.rows.order;

                let Some(&(slot, id)) = order.get(index) else {
                    return div().into_any_element();
                };

                let Some(instance) = view.library.instances.get(slot).filter(|i| i.id == id) else {
                    return div().into_any_element();
                };

                view.instance_row(instance, layout, owner.clone(), cx)
            },
        );

        page.fixed_body().body(rows)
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
        // The overview lives beside the panel when both fit.
        let moddable = self
            .library
            .instance(id)
            .is_some_and(|item| item.loader != Loader::Vanilla || !item.mods.is_empty());
        let tab = if moddable && self.fits_stage(window) {
            DetailTab::Mods
        } else {
            DetailTab::Overview
        };
        self.show_detail(id, origin, tab, window, cx);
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

        let tab = if tab == DetailTab::Overview && self.fits_stage(window) {
            DetailTab::Settings
        } else {
            tab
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
        let compact_header = layout.compact;
        let detail = &self.detail;
        let parent = match detail.origin {
            Route::Settings => tr!("游戏目录"),
            origin => origin.title(),
        };
        let back = Button::back("back-from-instance", parent)
            .track_focus(&detail.back_focus)
            .on_click(cx.listener(|view, _, window, cx| view.leave_detail(window, cx)));
        let Some(instance) = self.library.instance(id) else {
            let mut page =
                PageScaffold::new("missing-instance", tr!("实例详情"), DESKTOP_MAIN_PADDING);
            page.place_back(back);
            return page.body(empty(tr!("此实例已删除。"), cx));
        };

        let settings = detail
            .settings
            .get(&id)
            .filter(|_| detail.tab == DetailTab::Settings);
        let header_icon = settings.map_or(&instance.icon, |form| &form.icon.selected);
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
                layout.stack_overview(self.appearance.ui_scale()),
                spacious,
                cx,
            )),
            DetailTab::Mods => self.mods_page(page, instance, short, cx),
            DetailTab::Content => self.content_page(page, instance, short, cx),
            DetailTab::Tools => self.tools_page(page, id, layout, spacious, cx),
            DetailTab::Logs => self.instance_logs(page, id, compact_header, short, cx),
            DetailTab::Settings => page.body(self.instance_settings(instance, compact_header, cx)),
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

        let save = if self.appearance.staged {
            Button::new("save-instance-settings", tr!("保存"))
        } else {
            Button::labeled_icon("save-instance-settings", tr!("保存设置"), IconName::Save)
                .footer_action()
        };

        save.variant(ButtonVariant::Outline)
            .state(ButtonState::disabled_if(!can_save))
            .on_click(cx.listener(move |view, _, _, cx| view.save_instance_settings(id, cx)))
    }

    fn instance_settings(&self, instance: &Instance, compact: bool, cx: &Context<Self>) -> Div {
        let id = instance.id;
        let form = self.detail.settings.get(&id);

        div().w_full().children(form.map(|form| {
            let no_name = form.name.read(cx).value().trim().is_empty();
            let surface = self.appearance.workspace_surface(cx);
            let icon = self.instance_icon_entry(instance, &form.icon, IconTarget::Instance(id), cx);
            let name = form.name_field(no_name.then_some(tr!("请输入实例名称。")), surface, cx);

            let identity = if compact {
                column().child(icon).child(name)
            } else {
                row()
                    .gap(SPACE_S4)
                    .child(div().flex_1().min_w_0().child(name))
                    .child(div().w(DESKTOP_INSPECTOR_WIDTH + SPACE_S12).child(icon))
            };

            column()
                .gap(if compact { SPACE_S3 } else { SPACE_S6 })
                .child(
                    self.detail_tile(compact, cx)
                        .gap(SPACE_S3)
                        .child(self.detail_section(IconName::Settings, tr!("基本设置"), cx))
                        .child(identity),
                )
                .child(
                    self.detail_tile(compact, cx)
                        .child(self.detail_section(IconName::Cpu, tr!("实例游戏设置"), cx))
                        .child(form.game.detail_panel(&self.game_settings, cx)),
                )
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
                    view.instance_list.query.focus_handle(cx).focus(window, cx);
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

    pub(super) fn instance_status(&self, instance: &Instance, cx: &App) -> Div {
        let (label, tone) = self.instance_status_info(instance);
        status(label, tone, cx)
    }
}
