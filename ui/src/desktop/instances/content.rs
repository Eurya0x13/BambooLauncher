mod backups;
mod panel;
use gpui_kit::{App, Context, Entity, FocusHandle, ParentElement as _, Styled as _, Window, div};

use crate::design_system::{
    Button, ButtonState, ButtonVariant, Choice, IconName, InputState, SelectFieldState, palette,
    tokens::*,
};

use crate::desktop::{
    app_shell::AppShell,
    catalog::ResourceKind,
    model::{Instance, ItemId},
    page_scaffold::PageScaffold,
    store,
    widgets::{column, empty, input, muted, reset_scroll, row, select},
};

// Aliases are editable. Identify the actual save in both the picker and confirmations.
fn world_label(name: &str, folder: &str) -> String {
    if name == folder {
        name.to_owned()
    } else {
        format!("{folder} · {name}")
    }
}

pub(super) struct ContentPage {
    pub(super) browse_focus: FocusHandle,
    query: Entity<InputState>,
    pub(super) kind: ResourceKind,
    backups: Option<backups::Page>,
    world: Entity<SelectFieldState<Option<ItemId>>>,
    world_options: std::rc::Rc<[Choice<Option<ItemId>>]>,
    list: gpui_kit::UniformListScrollHandle,
    worlds: Option<(Entity<InputState>, gpui_kit::UniformListScrollHandle)>,
}

impl ContentPage {
    pub(super) fn new(window: &mut Window, cx: &mut Context<AppShell>) -> Self {
        let hint = if cfg!(target_os = "android") {
            "按名称搜索"
        } else {
            "搜索内容"
        };
        let query = input(hint, window, cx, |view, _| view.reset_content_scroll());
        let world = select(Vec::new(), None, window, cx, |view, _, _| {
            view.reset_content_scroll()
        });

        Self {
            browse_focus: cx.focus_handle(),
            query,
            world,
            world_options: std::rc::Rc::from([]),
            kind: ResourceKind::Texture,
            backups: None,
            list: gpui_kit::UniformListScrollHandle::new(),
            worlds: None,
        }
    }

    pub(super) fn reset(&mut self, instance: &Instance, window: &mut Window, cx: &mut App) {
        self.query
            .update(cx, |query, cx| query.set_value("", window, cx));
        self.kind = ResourceKind::Texture;
        self.backups = None;
        self.worlds = None;
        self.list.scroll_to_item(0, gpui_kit::ScrollStrategy::Top);
        self.refresh_worlds(instance, None, window, cx);
    }

    fn refresh_worlds(
        &mut self,
        instance: &Instance,
        selected: Option<ItemId>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let (choices, selected) = Self::world_choices(instance, selected);
        self.world_options = std::rc::Rc::from(choices.as_slice());
        self.world.update(cx, |state, cx| {
            state.set_items(choices, window, cx);
            state.set_selected_value(&selected, window, cx);
        });
    }

    fn world_choices(
        instance: &Instance,
        selected: Option<ItemId>,
    ) -> (Vec<Choice<Option<ItemId>>>, Option<ItemId>) {
        let mut options = Vec::with_capacity(instance.worlds.len() + 1);
        let unassigned = if cfg!(target_os = "android") {
            "无（实例已下载）"
        } else {
            "保存在实例"
        };
        options.push(Choice::localized(None, unassigned));
        let mut current = None;
        for world in &instance.worlds {
            let label = world_label(&world.record.name, &world.record.folder);
            options.push(Choice::new(Some(world.id), label));
            if Some(world.id) == selected {
                current = selected;
            }
        }
        (options, current)
    }
}

impl AppShell {
    fn reset_content_scroll(&self) {
        reset_scroll(&self.detail.scroll);
        self.detail
            .content
            .list
            .scroll_to_item(0, gpui_kit::ScrollStrategy::Top);
    }

    pub(in crate::desktop) fn sync_content_worlds(
        &mut self,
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
        if kind == ResourceKind::World && self.dismiss_world_data(window, cx) {
            self.set_detail_tab(super::DetailTab::Content, window, cx);
            return;
        }
        if self.detail.tab == super::DetailTab::Content
            && self.detail.content.kind == kind
            && self.detail.content.backups.is_none()
        {
            return;
        }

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
        {
            let state = &mut self.detail.content;
            if kind == ResourceKind::Data && world.is_some() && state.kind == ResourceKind::World {
                // The back button shares this row with search and the world picker.
                let query = input("搜索", window, cx, |view, _| view.reset_content_scroll());
                state.worlds = Some((
                    std::mem::replace(&mut state.query, query),
                    std::mem::take(&mut state.list),
                ));
            } else if kind != ResourceKind::Data {
                state.worlds = None;
            }
        }
        if self.detail.tab == super::DetailTab::Content
            && self.detail.content.kind != kind
            && matches!(self.route, super::Route::Detail(_))
        {
            self.page_focus.focus(window, cx);
            self.page_motion = Some(super::PageMotion::between_tabs(
                self.detail.content.kind as usize,
                kind as usize,
            ));
        }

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

        self.reset_content_scroll();
        cx.notify();
    }

    pub(in crate::desktop::instances) fn dismiss_world_data(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((query, list)) = self.detail.content.worlds.take() else {
            return false;
        };
        self.set_content_kind(ResourceKind::World, None, window, cx);
        self.detail.content.query = query;
        self.detail.content.list = list;
        true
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
                |world| {
                    let label = world_label(&world.record.name, &world.record.folder);
                    tr_format!("存档「{}」", label)
                },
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
