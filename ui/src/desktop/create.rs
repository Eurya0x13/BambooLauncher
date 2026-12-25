mod builds;
mod choices;
mod island;
mod preview;
mod quick;
mod stage;
mod transition;
pub(super) use quick::Composer;

use bamboo_core::download::catalog_request;
use std::{collections::HashMap, sync::Arc};

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, FontWeight, IntoElement, ParentElement as _, ScrollStrategy, Styled as _,
    UniformListScrollHandle, Window, div, uniform_list,
};
use gpui_kit::{InteractiveElement as _, StatefulInteractiveElement as _};

use crate::design_system::{
    Button, ButtonState, ButtonVariant, IconName, list_scrollbar, loading_indicator, palette,
    search_field, tokens::*,
};
use crate::design_system::{Continuous as _, Curve};

use crate::minecraft::{self, LoaderCatalog, Version};
use bamboo_ui_home::{terrain::World, thumbnail::Thumbnail};

use super::{
    app_shell::{AppShell, Route},
    catalog::{Loader, VersionKind},
    instance_icons::IconTarget,
    model::{Instance, ItemId},
    page_scaffold::PageScaffold,
    widgets::{column, empty, focus_text_on_desktop, input, muted, row},
};

use bamboo_ui_create::*;
pub(super) use bamboo_ui_create::{VersionCatalog, Wizard, version_kind};
use bamboo_ui_widgets::Dispatch;

/// Present the assembled island from the last wizard step during installation.
pub(super) fn installation_island(world: World, cx: &gpui_kit::App) -> gpui_kit::Div {
    island::landscape(world, Step::Settings, cx)
}

fn new_wizard(window: &mut Window, cx: &mut Context<AppShell>) -> Wizard {
    let query = input("搜索版本号", window, cx, |view, _| {
        if let Some(wizard) = &mut view.wizard {
            wizard.pending_game = None;
        }
    });

    Wizard {
        draft_name: None,
        home_scene: None,
        step: Step::Game,
        query,
        kind: Some(VersionKind::Release),
        editing_settings: false,
        game: None,
        pending_game: None,
        loader: Loader::Vanilla,
        loader_chosen: false,
        build: None,
        loader_versions: HashMap::new(),
        java_requirement: None,
        java_request: None,
        #[cfg(target_os = "android")]
        java_checked: false,
        #[cfg(target_os = "android")]
        java_error: None,
        build_focus: cx.focus_handle(),
        loader_focus: cx.focus_handle(),
        step_focus: cx.focus_handle().tab_stop(false),
        form: None,
        suggested_name: String::new(),
        source_focus: None,
        picker: None,
        loader_change: None,
    }
}

/// Explains why a chosen game version cannot continue yet.
fn selection_hint(wizard: &Wizard) -> Option<&'static str> {
    if wizard.game.is_none() || wizard.selection_ready() {
        return None;
    }

    if !wizard.loader_chosen {
        return Some(tr!("选择 Mod 加载器"));
    }

    Some(match wizard.loader_versions.get(&wizard.loader) {
        Some(LoaderVersionState::Ready(builds)) if builds.is_empty() => {
            tr!("此加载器不支持所选版本，请更换加载器或游戏版本。")
        }
        Some(LoaderVersionState::Ready(_)) => tr!("请选择版本"),
        Some(LoaderVersionState::Failed) => tr!("无法读取加载器版本，请重试或更换加载器。"),
        _ => tr!("正在检查加载器是否支持所选版本…"),
    })
}

impl AppShell {
    fn load_game_versions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(
            self.game_versions,
            VersionCatalog::Loading(_) | VersionCatalog::Cached(..) | VersionCatalog::Ready(_)
        ) {
            return;
        }

        let request = Arc::new(());
        self.game_versions = VersionCatalog::Loading(request.clone());
        let source = self.game_settings.saved.download_source;

        // Refresh in parallel. A late disk read must never overwrite a network result.
        let cached_request = request.clone();
        cx.spawn_in(window, async move |view, cx| {
            if let Ok(Some(versions)) = catalog_request(|| Ok(minecraft::cached_versions())).await {
                let _ = view.update_in(cx, |view, window, cx| {
                    if view.game_versions.preview(cached_request, versions) {
                        view.seed_create_version(window, cx);
                        cx.notify();
                    }
                });
            }
        })
        .detach();
        cx.spawn_in(window, async move |view, cx| {
            let result = catalog_request(move || minecraft::versions(source)).await;
            let _ = view.update_in(cx, |view, window, cx| {
                if view.game_versions.finish(&request, result) {
                    view.seed_create_version(window, cx);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn load_required_java(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(wizard) = &mut self.wizard else {
            return;
        };

        let Some(version) = wizard.game.clone() else {
            return;
        };

        #[cfg(target_os = "android")]
        if wizard.java_checked {
            return;
        }

        if wizard.java_request.is_some() || wizard.java_requirement.is_some() {
            return;
        }

        let requested = Arc::new(version);
        wizard.java_request = Some(requested.clone());
        #[cfg(target_os = "android")]
        {
            wizard.java_error = None;
        }
        let version = requested.clone();
        let source = self.game_settings.saved.download_source;
        let request = catalog_request(move || minecraft::required_java_for(&version, source));

        cx.spawn_in(window, async move |view, cx| {
            let result = request.await;
            let _ = view.update_in(cx, |view, window, cx| {
                let Some(wizard) = &mut view.wizard else {
                    return;
                };

                // Re-selecting the same version after navigating away can start a new check.
                if !wizard
                    .java_request
                    .as_ref()
                    .is_some_and(|active| Arc::ptr_eq(active, &requested))
                {
                    return;
                }

                wizard.java_request = None;
                #[cfg(target_os = "android")]
                {
                    wizard.java_checked = result.is_ok();
                    wizard.java_error = result.as_ref().err().map(|error| format!("{error:#}"));
                }
                let requirement = result.ok().flatten();
                wizard.java_requirement = requirement;

                if let Some(form) = &mut wizard.form {
                    form.game
                        .set_java_requirement(requirement, &view.game_settings, window, cx);
                }

                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn load_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let needs_loader_versions = self
            .wizard
            .as_ref()
            .is_some_and(|wizard| wizard.loader_versions.is_empty());
        self.load_required_java(window, cx);

        if needs_loader_versions {
            self.load_loader_versions(cx);
        }
    }

    fn load_loader_versions(&mut self, cx: &mut Context<Self>) {
        let Some(wizard) = &mut self.wizard else {
            return;
        };

        let Some((game, _)) = wizard.loader_game() else {
            return;
        };

        let catalog = Arc::new(LoaderCatalog::new(
            game.to_owned(),
            self.game_settings.saved.download_source,
        ));

        for loader in Loader::installable().filter(|&loader| loader != Loader::Vanilla) {
            if matches!(
                wizard.loader_versions.get(&loader),
                Some(LoaderVersionState::Loading(_) | LoaderVersionState::Ready(_))
            ) {
                continue;
            }

            wizard
                .loader_versions
                .insert(loader, LoaderVersionState::Loading(catalog.clone()));
            let requested = Arc::downgrade(&catalog);
            cx.spawn(async move |view, cx| {
                let worker = requested.clone();
                let result = catalog_request(move || {
                    let catalog = worker
                        .upgrade()
                        .ok_or_else(|| anyhow::anyhow!("加载器目录已关闭"))?;
                    catalog.available_builds(loader)
                })
                .await;
                let pending = view
                    .update(cx, |view, cx| {
                        let wizard = view.wizard.as_mut()?;
                        let state = wizard.loader_versions.get_mut(&loader)?;
                        let pending = state.publish(&requested, loader, result);
                        wizard.settle_loader(loader);
                        cx.notify();
                        pending
                    })
                    .ok()
                    .flatten();

                // Only decorate the list we just published. The user may already
                // have chosen a build, changed game versions, or left the wizard.
                if let Some((catalog, builds)) = pending
                    && let Ok(Some(version)) =
                        catalog_request(move || Ok(catalog.forge_recommendation())).await
                {
                    let _ = view.update(cx, |view, cx| {
                        if let Some(state) = view
                            .wizard
                            .as_mut()
                            .and_then(|w| w.loader_versions.get_mut(&loader))
                            && state.recommend(&builds, &version)
                        {
                            cx.notify();
                        }
                    });
                }
            })
            .detach();
        }
    }

    pub(super) fn open_create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let origin = self.route;
        let source_focus = match origin {
            Route::Instances => Some(self.instance_list.create_focus.clone()),
            Route::Home => Some(self.home_create_focus.clone()),
            _ => window.focused(cx),
        };

        if self
            .wizard
            .as_ref()
            .is_some_and(|wizard| wizard.loader_change.is_some())
        {
            self.wizard = None;
        }

        if self.wizard.is_none() {
            let mut wizard = new_wizard(window, cx);
            wizard.home_scene = Some(self.draft_island().key());
            self.wizard = Some(wizard);
        }
        if let Some(wizard) = &mut self.wizard {
            wizard.source_focus = source_focus;
        }
        self.create_origin = origin;
        self.navigate(Route::Create, window, cx);
        self.load_game_versions(window, cx);
        self.seed_create_version(window, cx);
        self.load_selection(window, cx);

        if let Some(wizard) = &self.wizard {
            wizard.focus_step(window, cx);
        }
    }

    fn cancel_create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focus = self.wizard.take().and_then(|wizard| wizard.source_focus);
        self.navigate_back(self.create_origin, window, cx);

        if let Some(focus) = focus {
            focus.focus(window, cx);
        }
    }

    pub(super) fn open_loader_change(
        &mut self,
        id: ItemId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(instance) = self.library.instance(id) else {
            return;
        };

        if instance.directory.is_none() || self.instance_busy(id) {
            return;
        }

        let mut wizard = new_wizard(window, cx);
        wizard.step = Step::Loader;
        wizard.loader = instance.loader;
        wizard.loader_chosen = true;
        wizard.build.clone_from(&instance.build);
        // On desktop the detail button is unmounted during navigation. Restoring its
        // stale handle on cancel would steal Esc from the newly mounted detail page.
        #[cfg(target_os = "android")]
        {
            wizard.source_focus = window.focused(cx);
        }
        wizard.loader_change = Some(LoaderChange {
            instance: id,
            game: instance.version.clone(),
            kind: instance.kind().unwrap_or(VersionKind::Release),
        });
        self.wizard = Some(wizard);
        self.create_origin = Route::Detail(id);
        self.navigate(Route::Create, window, cx);
        if let Some(wizard) = &self.wizard {
            wizard.step_focus.focus(window, cx);
        }
        self.load_game_versions(window, cx);
        self.load_loader_versions(cx);
    }

    fn loader_change_version(&self, change: &LoaderChange) -> Option<&Version> {
        match &self.game_versions {
            VersionCatalog::Cached(_, versions) | VersionCatalog::Ready(versions) => {
                versions.iter().find(|version| version.id == change.game)
            }
            _ => None,
        }
    }

    fn can_apply_loader_change(
        &self,
        wizard: &Wizard,
        change: &LoaderChange,
        instance: &Instance,
    ) -> bool {
        instance.directory.is_some()
            && instance.version == change.game
            && !self.instance_busy(instance.id)
            && self.loader_change_version(change).is_some()
            && (wizard.loader == Loader::Vanilla || wizard.selected_build().is_some())
            && (wizard.loader != instance.loader || wizard.build != instance.build)
    }

    fn loader_change_page(
        &self,
        wizard: &Wizard,
        change: &LoaderChange,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PageScaffold {
        let mut page = PageScaffold::new(
            "instance-loader-change",
            tr!("更换 Mod 加载器"),
            DESKTOP_MAIN_PADDING,
        );

        page.place_back(
            Button::back("cancel-loader-change", tr!("实例详情"))
                .on_click(cx.listener(|view, _, window, cx| view.cancel_create(window, cx))),
        );
        let Some(instance) = self.library.instance(change.instance) else {
            return page.body(empty(tr!("此实例已删除。"), cx));
        };

        let available = self.can_apply_loader_change(wizard, change, instance);
        let current = loader_label(instance.loader, instance.build.as_deref());
        let catalog_status = match &self.game_versions {
            VersionCatalog::Idle | VersionCatalog::Loading(_) | VersionCatalog::Cached(..)
                if self.loader_change_version(change).is_none() =>
            {
                Some(
                    loading_indicator(
                        "loader-change-game-catalog",
                        tr!("正在读取 Mojang 官方版本目录…"),
                        cx,
                    )
                    .into_any_element(),
                )
            }
            VersionCatalog::Failed(error) => Some(
                row()
                    .child(muted(
                        tr_format!("获取官方版本目录失败：{error}", error = error),
                        cx,
                    ))
                    .child(
                        Button::new("retry-loader-change-game", tr!("重试"))
                            .tile()
                            .variant(ButtonVariant::Outline)
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.load_game_versions(window, cx)
                            })),
                    )
                    .into_any_element(),
            ),
            VersionCatalog::Ready(_) if self.loader_change_version(change).is_none() => {
                Some(empty(tr!("Mojang 官方版本目录中没有此游戏版本"), cx).into_any_element())
            }
            _ => None,
        };

        let body = {
            let scale = f32::from(window.rem_size()) / 16.;
            let size = window.viewport_size();
            let width = (f32::from(size.width) / scale).min(880.);
            let room = f32::from(size.height) / scale - 250.;
            page = page
                .frame_width(gpui_kit::px(width * scale))
                .body_bottom(SPACE_S4);
            let heading = row()
                .id("wizard-step-title")
                .track_focus(&wizard.step_focus)
                .flex_wrap()
                .justify_between()
                .gap(SPACE_S2)
                .child(TEXT_H3.apply(div().min_w_0().truncate().child(instance.name.clone())))
                .child(TEXT_DETAIL.apply(muted(
                    format!(
                        "Minecraft {} · {}",
                        change.game,
                        tr_format!("当前加载器 - {loader}", loader = current)
                    ),
                    cx,
                )));
            column()
                .child(heading)
                .children(catalog_status)
                .child(self.create_loaders(wizard, room, width - 80., window, cx))
        };

        page.body(body).footer(
            row().justify_end().child(
                Button::new("apply-loader-change", tr!("应用更改"))
                    .tile()
                    .variant(ButtonVariant::Primary)
                    .state(ButtonState::disabled_if(!available))
                    .on_click(
                        cx.listener(|view, _, window, cx| view.confirm_loader_change(window, cx)),
                    ),
            ),
        )
    }

    fn confirm_loader_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(wizard) = self.wizard.as_ref() else {
            return;
        };

        let Some(change) = &wizard.loader_change else {
            return;
        };

        let Some(instance) = self.library.instance(change.instance) else {
            return;
        };

        if !self.can_apply_loader_change(wizard, change, instance) {
            return;
        }

        let id = instance.id;
        let version = self
            .loader_change_version(change)
            .expect("version checked")
            .clone();
        let selection = wizard
            .selected_build()
            .map(|build| minecraft::LoaderSelection {
                loader: wizard.loader,
                build: build.version.clone(),
                java: None,
            });
        let current = loader_label(instance.loader, instance.build.as_deref());
        let target = loader_label(wizard.loader, wizard.build.as_deref());

        self.confirm(
            tr!("更换 Mod 加载器"),
            tr!("存档和设置会保留。请确认已安装的模组与目标加载器兼容。").to_owned(),
            vec![
                tr_format!("当前加载器 - {loader}", loader = current),
                tr_format!("目标加载器 - {loader}", loader = target),
            ],
            tr!("应用更改"),
            ButtonVariant::Primary,
            window,
            cx,
            move |view, window, cx| {
                if view.install_loader_change(id, version, selection, window, cx) {
                    view.wizard = None;
                }
            },
        );
    }

    fn change_wizard_step(
        &mut self,
        from: Step,
        action: StepAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(wizard) = &self.wizard else { return };
        if wizard.step != from || wizard.loader_change.is_some() {
            return;
        }

        let advance = match (from, action) {
            (_, StepAction::Back) => false,
            (Step::Game | Step::Loader, StepAction::Select)
            | (Step::Settings, StepAction::Create) => true,
            _ => return,
        };

        if advance && !wizard.can_advance(&self.game_settings, cx) {
            return;
        }

        let target = if advance {
            from.next()
        } else {
            from.previous()
        };
        if let Some(target) = target {
            return self.go_to_create_step(target, window, cx);
        }
        if !advance {
            return self.cancel_create(window, cx);
        }

        let (Some(mut instance), Some(version)) = (wizard.settings_model(cx), wizard.game.clone())
        else {
            return;
        };

        self.icon_picker = None;
        instance.id = self.library.allocate_id();
        self.wizard = None;
        self.install_instance(instance, version, window, cx);
    }

    fn go_to_create_step(&mut self, step: Step, window: &mut Window, cx: &mut Context<Self>) {
        // A quick Next click commits the wheel target before resolving its loader.
        if step != Step::Game {
            self.commit_game_wheel(window, cx);
        }

        let Some(wizard) = &self.wizard else {
            return;
        };
        if wizard.step == step
            || wizard.loader_change.is_some()
            || wizard.picker.is_some()
            || !step.accessible(wizard.game.is_some(), wizard.selection_ready())
        {
            return;
        }

        // Keep the original input entities, including unfinished edits.
        let prepare = step == Step::Settings && wizard.form.is_none();
        if prepare {
            self.game_settings.prepare();
            self.ensure_java_choices(window, cx);
            self.ensure_graphics_choices(window, cx);
        }

        let Some(wizard) = &mut self.wizard else {
            return;
        };
        self.icon_picker = None;
        if prepare {
            wizard.prepare_settings(&self.game_settings, window, cx);
        }
        wizard.step = step;
        wizard.editing_settings = false;
        wizard.focus_step(window, cx);
        // The shared stage animates its content around a fixed island.
        self.page_motion = None;
        cx.notify();
    }

    fn commit_game_wheel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(wizard) = &mut self.wizard
            && wizard.step == Step::Game
            && let Some(game) = wizard.pending_game.take()
            && wizard
                .game
                .as_ref()
                .is_none_or(|current| current.id != game.id)
        {
            self.apply_game_version(&game, window, cx);
        }
    }

    fn apply_game_version(
        &mut self,
        release: &Version,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(wizard) = &mut self.wizard else {
            return;
        };
        let changed = wizard
            .game
            .as_ref()
            .is_none_or(|game| game.id != release.id);
        wizard.switch_game(release);
        if changed && let Some(form) = &mut wizard.form {
            form.game
                .set_java_requirement(None, &self.game_settings, window, cx);
        }
        wizard.refresh_name(window, cx);
        self.load_selection(window, cx);
        cx.notify();
    }

    /// Start from the latest release.
    fn seed_create_version(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.route != Route::Create {
            return;
        }
        let Some(wizard) = &self.wizard else {
            return;
        };
        if wizard.game.is_some() || wizard.loader_change.is_some() {
            return;
        }

        let release = match &self.game_versions {
            VersionCatalog::Loading(_) => return,
            VersionCatalog::Idle | VersionCatalog::Failed(_) => return,
            VersionCatalog::Cached(_, versions) | VersionCatalog::Ready(versions) => versions
                .iter()
                .find(|version| version_kind(version) == VersionKind::Release)
                .or_else(|| versions.first())
                .cloned(),
        };
        let Some(release) = release else {
            return;
        };

        self.apply_game_version(&release, window, cx);
    }

    fn submit_create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.change_wizard_step(Step::Settings, StepAction::Create, window, cx);
    }

    fn version_picker(&self, cx: &Context<Self>) -> VersionPicker {
        VersionPicker {
            actions: Dispatch::new(cx, Self::picker_action),
        }
    }

    fn picker_action(&mut self, action: PickerAction, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            PickerAction::Reload => {
                self.load_game_versions(window, cx);
            }
            PickerAction::RetryLoaders => {
                if let Some(wizard) = &self.wizard
                    && wizard.loader_change.is_some()
                {
                    wizard.step_focus.focus(window, cx);
                }
                self.load_loader_versions(cx);
            }
            PickerAction::Build => self.open_loader_picker(window, cx),
            PickerAction::Filter(kind) => {
                if let Some(wizard) = &mut self.wizard {
                    wizard.kind = kind;
                    wizard.pending_game = None;
                    cx.notify();
                }
            }
            PickerAction::ClearKind => {
                if let Some(wizard) = &mut self.wizard {
                    wizard.kind = None;
                    wizard.pending_game = None;
                }
                cx.notify();
            }
            PickerAction::ClearQuery => {
                if let Some(wizard) = &self.wizard {
                    wizard
                        .query
                        .update(cx, |query, cx| query.set_value("", window, cx));
                    focus_text_on_desktop(&wizard.query, &wizard.step_focus, window, cx);
                }
            }
            PickerAction::Loader(loader) => {
                if let Some(wizard) = &mut self.wizard
                    && wizard.step == Step::Loader
                    && wizard.loader_available(loader)
                {
                    if !wizard.loader_chosen || wizard.loader != loader {
                        wizard.choose_loader(loader);
                        wizard.refresh_name(window, cx);
                    }
                    wizard.loader_focus.focus(window, cx);
                    cx.notify();
                }
            }
        }
    }

    pub(super) fn has_loader_dialog(&self) -> bool {
        self.route == Route::Create
            && self
                .wizard
                .as_ref()
                .is_some_and(|wizard| wizard.picker.is_some())
    }

    pub(super) fn dismiss_loader_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.has_loader_dialog() {
            return false;
        }

        self.close_loader_picker(window, cx);
        true
    }

    pub(super) fn step_back_create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(wizard) = &mut self.wizard else {
            self.navigate_back(self.create_origin, window, cx);
            return;
        };

        if wizard.loader_change.is_some() {
            self.cancel_create(window, cx);
            return;
        }

        if wizard.editing_settings {
            wizard.editing_settings = false;
            wizard.step_focus.focus(window, cx);
            cx.notify();
            return;
        }

        let step = wizard.step;
        self.change_wizard_step(step, StepAction::Back, window, cx);
    }

    fn close_loader_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(picker) = self.wizard.as_mut().and_then(|w| w.picker.as_mut()) else {
            return;
        };
        if picker.closing.is_some() {
            return;
        }
        if !cfg!(target_os = "android") || cx.reduce_motion() {
            return self.finish_loader_picker(window, cx);
        }

        // Keep the modal hit area until the sheet has left the screen.
        let started = std::time::Instant::now();
        picker.closing = Some(started);
        cx.notify();
        cx.spawn_in(window, async move |view, cx| {
            cx.background_executor().timer(MOTION_FAST).await;
            let _ = view.update_in(cx, |view, window, cx| {
                let closing = view
                    .wizard
                    .as_ref()
                    .and_then(|wizard| wizard.picker.as_ref())
                    .and_then(|picker| picker.closing);
                if closing == Some(started) {
                    view.finish_loader_picker(window, cx);
                }
            });
        })
        .detach();
    }

    fn finish_loader_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(wizard) = &mut self.wizard {
            wizard.picker = None;
            if self.route == Route::Create {
                wizard.build_focus.focus(window, cx);
            }
            cx.notify();
        }
    }
}
