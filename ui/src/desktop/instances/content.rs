mod backups;
use super::management::Target;
use crate::design_system::{Continuous, Curve};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{App, Context, Entity, FocusHandle, ParentElement as _, Styled as _, Window, div};
use gpui_kit::{InteractiveElement as _, px};

use crate::design_system::{
    Button, ButtonState, ButtonVariant, Choice, ControlSize, IconName, InputState,
    SelectFieldState, palette, search_field_on, select_field_on, tokens::*,
};

use crate::desktop::{
    app_shell::AppShell,
    catalog::ResourceKind,
    model::{Instance, ItemId},
    page_scaffold::PageScaffold,
    store,
    widgets::{column, empty, input, mark, muted, reset_scroll, row, select},
};

pub(super) struct ContentPage {
    pub(super) browse_focus: FocusHandle,
    query: Entity<InputState>,
    pub(super) kind: ResourceKind,
    backups: Option<backups::Page>,
    world: Entity<SelectFieldState<Option<ItemId>>>,
}

impl ContentPage {
    pub(super) fn new(window: &mut Window, cx: &mut Context<AppShell>) -> Self {
        let query = input("按名称搜索", window, cx, |view, _| {
            reset_scroll(&view.detail.scroll)
        });
        let world = select(Vec::new(), None, window, cx, |view, _, _| {
            reset_scroll(&view.detail.scroll)
        });

        Self {
            browse_focus: cx.focus_handle(),
            query,
            world,
            kind: ResourceKind::Texture,
            backups: None,
        }
    }

    pub(super) fn reset(&mut self, instance: &Instance, window: &mut Window, cx: &mut App) {
        self.query
            .update(cx, |query, cx| query.set_value("", window, cx));
        self.kind = ResourceKind::Texture;
        self.backups = None;
        self.refresh_worlds(instance, None, window, cx);
    }

    pub(super) fn refresh_worlds(
        &self,
        instance: &Instance,
        selected: Option<ItemId>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let choices = std::iter::once(Choice::localized(None, "无（实例已下载）"))
            .chain(
                instance
                    .worlds
                    .iter()
                    .map(|world| Choice::new(Some(world.id), world.record.name.clone())),
            )
            .collect();
        let selected = selected.filter(|id| instance.worlds.iter().any(|world| world.id == *id));
        self.world.update(cx, |state, cx| {
            state.set_items(choices, window, cx);
            state.set_selected_value(&selected, window, cx);
        });
    }
}

impl AppShell {
    pub(in crate::desktop) fn sync_content_worlds(
        &self,
        id: ItemId,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(instance) = self.library.instance(id) {
            let selection = self.selected_content_world(cx);
            self.detail
                .content
                .refresh_worlds(instance, selection, window, cx);
        }
    }

    pub(in crate::desktop) fn selected_content_world(&self, cx: &App) -> Option<ItemId> {
        self.detail
            .content
            .world
            .read(cx)
            .selected_value()
            .copied()
            .flatten()
    }

    // The overview links describe the whole category, independent of a
    // previous search. Normal tab navigation still preserves its filters.
    pub(super) fn open_content_category(
        &mut self,
        kind: ResourceKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.detail
            .content
            .query
            .update(cx, |query, cx| query.set_value("", window, cx));
        self.set_content_kind(kind, None, window, cx);
        self.set_detail_tab(super::DetailTab::Content, window, cx);
    }

    pub(in crate::desktop) fn set_content_kind(
        &mut self,
        kind: ResourceKind,
        world: Option<ItemId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.detail.content.backups = None;
        self.detail.content.kind = kind;

        if world.is_some() {
            self.detail
                .content
                .query
                .update(cx, |query, cx| query.set_value("", window, cx));
            self.detail
                .content
                .world
                .update(cx, |state, cx| state.set_selected_value(&world, window, cx));
        }

        reset_scroll(&self.detail.scroll);
        cx.notify();
    }

    pub(super) fn content_page(
        &self,
        page: PageScaffold,
        instance: &Instance,
        short: bool,
        cx: &Context<Self>,
    ) -> PageScaffold {
        let field_surface = if self.appearance.staged {
            palette(cx).surface_raised
        } else {
            self.appearance.workspace_surface(cx)
        };
        let state = &self.detail.content;
        let id = instance.id;

        if let Some(backups) = &state.backups {
            return self.world_backups(page, instance, backups, cx);
        }

        let kind = state.kind;
        let search = state.query.read(cx).value().trim().to_lowercase();
        let world = state.world.read(cx).selected_value().copied().flatten();
        let world_folder = world
            .and_then(|id| instance.worlds.iter().find(|world| world.id == id))
            .map(|world| world.record.folder.as_str());
        let busy = self.instance_busy(id);
        let colors = palette(cx);
        let action = match kind {
            ResourceKind::Texture => tr!("添加材质包"),
            ResourceKind::Shader => tr!("添加光影"),
            ResourceKind::Data => tr!("添加数据包"),
            ResourceKind::World => tr!("导入世界存档"),
            _ => unreachable!("only installed content is shown"),
        };

        let entry = |target: Target, key: ItemId, name: &str, info: &str| {
            let trigger =
                Button::icon_only(("content-more", key), tr!("更多操作"), IconName::Ellipsis)
                    .variant(ButtonVariant::Ghost);
            let more = target.overflow(id, name, trigger, cx);
            let line = row()
                .group("content-row")
                .w_full()
                .gap(SPACE_S3)
                .min_h(ui_length(px(50.)))
                .px(SPACE_S2)
                .g2(Curve::Control)
                .hover(|style| style.bg(colors.surface_hover))
                .child(
                    div()
                        .size(ui_length(px(34.)))
                        .bg(colors.surface_raised)
                        .g2(Curve::Control)
                        .flex()
                        .justify_center()
                        .items_center()
                        .child(crate::design_system::icon(
                            crate::desktop::widgets::kind_icon(kind),
                        )),
                )
                .child(TEXT_LABEL.apply(div().flex_1().min_w_0().truncate().child(name.to_owned())))
                .child(
                    TEXT_CAPTION.apply(
                        muted(info.to_owned(), cx)
                            .max_w(gpui_kit::relative(0.36))
                            .truncate(),
                    ),
                )
                .child(
                    div()
                        .opacity(0.)
                        .group_hover("content-row", |s| s.opacity(1.))
                        .child(more),
                );

            target.wrap(id, name, line, cx)
        };
        let rows: Vec<_> = if kind == ResourceKind::World {
            instance
                .worlds
                .iter()
                .filter(|item| item.record.name.to_lowercase().contains(&search))
                .map(|item| {
                    let world = item.id;
                    if self.appearance.staged {
                        return entry(
                            Target::World(world),
                            world,
                            &item.record.name,
                            &item.record.folder,
                        );
                    }

                    let line = row()
                        .min_h(BUTTON_LIST_ROW)
                        .py(SPACE_S2)
                        .border_b(STROKE_DIVIDER)
                        .border_color(self.appearance.workspace_divider(cx))
                        .child(mark(None, IconName::Globe, BUTTON_SMALL, cx))
                        .child(div().min_w_0().flex_1().child(item.record.name.clone()))
                        .child(
                            Button::new(("backup-world", world), tr!("备份"))
                                .tile()
                                .variant(ButtonVariant::Outline)
                                .size(ControlSize::Small)
                                .state(ButtonState::disabled_if(busy))
                                .on_click(cx.listener({
                                    let name = item.record.folder.clone();

                                    move |view, _, window, cx| {
                                        view.run_backup(
                                            id,
                                            crate::minecraft::world::backup::Action::Save(
                                                name.clone(),
                                            ),
                                            window,
                                            cx,
                                        )
                                    }
                                })),
                        )
                        .child(
                            Button::new(("rename-world", world), tr!("重命名"))
                                .tile()
                                .variant(ButtonVariant::Ghost)
                                .size(ControlSize::Small)
                                .state(ButtonState::disabled_if(busy))
                                .on_click(cx.listener(move |view, _, window, cx| {
                                    view.rename_world(id, world, window, cx)
                                })),
                        )
                        .child(
                            Button::new(("view-world-packs", world), tr!("查看数据包"))
                                .tile()
                                .variant(ButtonVariant::Outline)
                                .size(ControlSize::Small)
                                .on_click(cx.listener(move |view, _, window, cx| {
                                    view.set_content_kind(
                                        ResourceKind::Data,
                                        Some(world),
                                        window,
                                        cx,
                                    )
                                })),
                        );
                    super::management::Target::World(world).wrap(id, &item.record.name, line, cx)
                })
                .collect()
        } else {
            instance
                .assets
                .iter()
                .filter(|item| {
                    ResourceKind::from(item.record.kind) == kind
                        && (kind != ResourceKind::Data
                            || item.record.world.as_deref() == world_folder)
                        && item.record.name.to_lowercase().contains(&search)
                })
                .map(|item| {
                    let item_id = item.id;
                    let version = item
                        .record
                        .release
                        .as_ref()
                        .map_or(tr!("本地文件"), |release| release.version.as_str());
                    if self.appearance.staged {
                        return entry(Target::Asset(item_id), item_id, &item.record.name, version);
                    }

                    let file = instance
                        .content_directory()
                        .filter(|_| kind == ResourceKind::Data && world.is_none())
                        .map(|directory| {
                            directory
                                .join("game")
                                .join(item.record.folder.name())
                                .join(&item.record.filename)
                        });
                    let line = row()
                        .min_h(BUTTON_LIST_ROW)
                        .py(SPACE_S2)
                        .border_b(STROKE_DIVIDER)
                        .border_color(self.appearance.workspace_divider(cx))
                        .child(mark(None, IconName::Package, BUTTON_SMALL, cx))
                        .child(
                            column()
                                .flex_1()
                                .gap(SPACE_S1)
                                .child(TEXT_H3.apply(div().child(item.record.name.clone())))
                                .child(TEXT_CAPTION.apply(muted(version.to_owned(), cx))),
                        )
                        .children(file.map(|file| {
                            Button::new(
                                ("locate-data-pack", item_id),
                                super::management::file_label(),
                            )
                            .tile()
                            .variant(ButtonVariant::Outline)
                            .size(ControlSize::Small)
                            .on_click(cx.listener(
                                move |view, _, _, cx| super::management::show_file(&file, view, cx),
                            ))
                        }))
                        .child(
                            Button::new(("remove-content", item_id), tr!("移除"))
                                .tile()
                                .variant(ButtonVariant::Ghost)
                                .size(ControlSize::Small)
                                .state(ButtonState::disabled_if(busy))
                                .on_click(cx.listener(move |view, _, window, cx| {
                                    view.remove_content(id, item_id, window, cx)
                                })),
                        );

                    super::management::Target::Asset(item_id).wrap(id, &item.record.name, line, cx)
                })
                .collect()
        };

        let labels = ResourceKind::CONTENT.map(|category| category.label());
        let categories = crate::design_system::tabs(
            "installed-content-kinds",
            &labels,
            ResourceKind::CONTENT
                .iter()
                .position(|category| *category == kind)
                .unwrap_or_default(),
            field_surface.a,
            cx.listener(move |view, index: &usize, window, cx| {
                let category = ResourceKind::CONTENT[*index];
                if view.detail.content.kind != category {
                    view.set_content_kind(category, None, window, cx);
                }
            }),
            cx,
        );
        let fields = row()
            .child(div().flex_1().min_w_0().child(search_field_on(
                "installed-content-query",
                tr!("搜索内容"),
                !short && !self.appearance.staged,
                &state.query,
                field_surface,
                cx,
            )))
            .children((kind == ResourceKind::Data).then(|| {
                div()
                    .flex_1()
                    .min_w_0()
                    .max_w(DESKTOP_INSPECTOR_WIDTH)
                    .child(select_field_on(
                        "content-world",
                        tr!("目标存档"),
                        tr!("无（实例已下载）"),
                        &state.world,
                        field_surface,
                        cx,
                    ))
            }));
        let actions = row()
            .children((kind == ResourceKind::World).then(|| {
                Button::new("world-backups", tr!("备份管理"))
                    .tile()
                    .variant(ButtonVariant::Outline)
                    .state(ButtonState::disabled_if(busy))
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.run_backup(
                            id,
                            crate::minecraft::world::backup::Action::List,
                            window,
                            cx,
                        )
                    }))
            }))
            .map(|actions| {
                #[cfg(not(target_os = "android"))]
                let actions = actions.child(
                    Button::new("import-local-content", tr!("导入文件"))
                        .tile()
                        .variant(ButtonVariant::Outline)
                        .state(ButtonState::disabled_if(busy))
                        .on_click(
                            cx.listener(|view, _, window, cx| view.pick_incoming(window, cx)),
                        ),
                );
                actions
            })
            .child(
                Button::labeled_icon("browse-instance-content", action, IconName::Plus)
                    .tile()
                    .variant(ButtonVariant::Primary)
                    .track_focus(&state.browse_focus)
                    .state(ButtonState::disabled_if(busy))
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.browse_resources(kind, Some(id), window, cx)
                    })),
            );
        let count = tr_format!("共 {} 项", rows.len());
        // The tiles beside the panel choose the category.
        let staged = self.appearance.staged;
        let (page, toolbar) = if staged {
            let count = TEXT_DETAIL.apply(muted(count, cx));
            let page = page.title_companion(Some(count)).actions(actions);

            (page, fields.items_end())
        } else {
            let toolbar = super::management_toolbar(
                row().child(fields.flex_1()).child(actions),
                categories,
                self.appearance.workspace_divider(cx),
                None,
                count,
                short,
                cx,
            );

            (page, toolbar)
        };
        let results = column()
            .children((!rows.is_empty()).then(|| {
                TEXT_CAPTION.apply(muted(
                    if kind == ResourceKind::Data && world.is_none() && cfg!(target_os = "android")
                    {
                        tr!("这里显示保存在实例中的数据包，可复制路径后手动导入。")
                    } else if kind == ResourceKind::Data && world.is_none() {
                        tr!("这里显示保存在实例中的数据包，可通过「定位文件」在游戏中手动导入。")
                    } else {
                        kind.content_hint()
                    },
                    cx,
                ))
            }))
            .children(rows.is_empty().then(|| {
                self.detail_empty(
                    IconName::PackageOpen,
                    if search.is_empty() {
                        tr!("此分类暂无已安装内容。")
                    } else {
                        tr!("没有匹配的内容。")
                    },
                    cx,
                )
            }))
            .child(
                div()
                    .when(
                        !rows.is_empty() && !staged && !self.appearance.has_backdrop(),
                        |list| list.border_t(STROKE_DIVIDER).border_color(colors.text),
                    )
                    .children(rows),
            );

        page.body_header(Some(toolbar)).body(results)
    }

    pub(super) fn rename_world(
        &mut self,
        id: ItemId,
        world: ItemId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(save) = self
            .library
            .instance(id)
            .and_then(|instance| instance.worlds.iter().find(|item| item.id == world))
        else {
            return;
        };

        let name = save.record.name.clone();
        self.prompt(
            tr!("重命名存档"),
            tr!("启动器显示名称"),
            name,
            tr!("保存"),
            window,
            cx,
            move |view, name| {
                view.library
                    .instance(id)
                    .is_some_and(|instance| {
                        instance
                            .worlds
                            .iter()
                            .any(|item| item.id != world && item.record.name == name)
                    })
                    .then_some(tr!("已有同名存档。"))
            },
            move |view, name, window, cx| {
                if view.instance_busy(id) {
                    return;
                }

                let Some(instance) = view.library.instance_mut(id) else {
                    return;
                };

                let (Some(directory), Some(item)) = (
                    instance.content_directory().map(std::path::Path::to_owned),
                    instance.worlds.iter_mut().find(|item| item.id == world),
                ) else {
                    return;
                };

                if let Err(error) = store::rename_world(&directory, &item.record.folder, &name) {
                    view.notify_error(format!("{error:#}"), cx);
                    return;
                }

                item.record.name = name;
                view.library.sync_shared_content(id);
                view.sync_content_worlds(id, window, cx);
                view.notify_success(tr!("已保存存档显示名称"), cx);
            },
        );
    }

    pub(super) fn remove_content(
        &mut self,
        id: ItemId,
        item_id: ItemId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(instance) = self.library.instance(id) else {
            return;
        };

        let Some(item) = instance.assets.iter().find(|item| item.id == item_id) else {
            return;
        };

        let target = item
            .record
            .world
            .as_deref()
            .and_then(|folder| {
                instance
                    .worlds
                    .iter()
                    .find(|world| world.record.folder == folder)
            })
            .map_or_else(
                || tr_format!("实例「{}」", instance.name),
                |world| tr_format!("存档「{}」", world.record.name),
            );

        self.confirm(
            tr!("移除内容"),
            tr_format!("从{target}移除「{}」？", item.record.name, target = target),
            Vec::new(),
            tr!("移除内容"),
            ButtonVariant::Danger,
            window,
            cx,
            move |view, _, cx| {
                if view.instance_busy(id) {
                    return;
                }

                let Some(instance) = view.library.instance_mut(id) else {
                    return;
                };

                let (Some(directory), Some(item)) = (
                    instance.content_directory(),
                    instance.assets.iter().find(|item| item.id == item_id),
                ) else {
                    return;
                };

                match store::remove_content(directory, &item.record) {
                    Ok(pending) => {
                        if let Some(pending) = pending {
                            cx.background_executor()
                                .spawn(async move {
                                    drop(pending);
                                })
                                .detach();
                        }

                        instance.assets.retain(|item| item.id != item_id);
                        view.library.sync_shared_content(id);
                        view.notify_success(tr!("已移除内容"), cx);
                    }
                    Err(error) => view.notify_error(format!("{error:#}"), cx),
                }
            },
        );
    }
}
