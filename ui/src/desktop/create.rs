use bamboo_core::download::catalog_request;
use std::{
    collections::HashMap,
    sync::{Arc, Weak},
};

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, Context, Entity, FocusHandle, FontWeight,
    InteractiveElement as _, IntoElement, ParentElement as _, Role, ScrollStrategy,
    StatefulInteractiveElement as _, Styled as _, UniformListScrollHandle, Window, div,
    uniform_list,
};

use crate::design_system::{
    Button, ButtonState, ButtonVariant, ControlSize, IconName, InputState, choice_mark,
    form_dialog, icon, inline_icon, list_scrollbar, loading_indicator, loading_spinner, palette,
    search_field, search_field_on, settle_offset, tokens::*,
};
use crate::minecraft::{self, LoaderBuild, LoaderCatalog, Version};

use super::{
    app_shell::{AppShell, Route},
    catalog::{Loader, VersionKind, loader_icon},
    instance_icons::IconTarget,
    model::{Instance, ItemId},
    page_scaffold::{PageMotion, PageScaffold},
    settings::game::GameSettings,
    widgets::{
        InstanceForm, column, empty, focus_text_on_desktop, input, muted, picture, row,
        runtime_summary, version_tag, version_text_tag,
    },
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Game,
    Loader,
    Settings,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StepAction {
    Back,
    Select,
    Create,
}

#[derive(Default)]
pub(super) enum VersionCatalog {
    #[default]
    Idle,
    Loading(Arc<()>),
    Cached(Arc<()>, Arc<[Version]>),
    Ready(Arc<[Version]>),
    Failed(String),
}

impl VersionCatalog {
    fn preview(&mut self, request: Arc<()>, versions: Vec<Version>) -> bool {
        if !matches!(self, Self::Loading(active) if Arc::ptr_eq(active, &request)) {
            return false;
        }

        *self = Self::Cached(request, versions.into());
        true
    }

    fn finish(&mut self, request: &Arc<()>, result: anyhow::Result<Vec<Version>>) -> bool {
        let (Self::Loading(active) | Self::Cached(active, _)) = self else {
            return false;
        };

        if !Arc::ptr_eq(active, request) {
            return false;
        }

        *self = match result {
            Ok(versions) => Self::Ready(versions.into()),
            Err(error) => match self {
                Self::Cached(_, versions) => Self::Ready(versions.clone()),
                _ => Self::Failed(format!("{error:#}")),
            },
        };
        true
    }
}

pub(super) fn version_kind(version: &Version) -> VersionKind {
    match version.kind.as_str() {
        "release" => VersionKind::Release,
        "old_alpha" | "old_beta" => VersionKind::Legacy,
        _ if crate::minecraft::is_april_version(&version.id) => VersionKind::April,
        _ => VersionKind::Snapshot,
    }
}

impl Step {
    #[cfg(any(test, target_os = "android"))]
    fn compatibility_allows(self, checked: bool) -> bool {
        self != Self::Settings || checked
    }

    const ALL: [(Self, &'static str); 3] = [
        (Self::Game, "游戏版本"),
        (Self::Loader, "Mod 加载器"),
        (Self::Settings, "命名确认"),
    ];
}

struct LoaderPicker {
    query: Entity<InputState>,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
}

enum LoaderVersionState {
    Loading(Arc<LoaderCatalog>),
    Ready(Arc<[LoaderBuild]>),
    Failed,
}

impl LoaderVersionState {
    fn publish(
        &mut self,
        requested: &Weak<LoaderCatalog>,
        loader: Loader,
        result: anyhow::Result<Vec<LoaderBuild>>,
    ) -> Option<(Arc<LoaderCatalog>, Weak<[LoaderBuild]>)> {
        let Self::Loading(current) = self else {
            return None;
        };

        if !requested.ptr_eq(&Arc::downgrade(current)) {
            return None;
        }

        let builds: Arc<[LoaderBuild]> = match result {
            Ok(builds) => builds.into(),
            Err(error) => {
                log::warn!("{} loader catalog: {error:#}", loader.label());
                *self = Self::Failed;
                return None;
            }
        };
        let pending = (loader == Loader::Forge && !builds.is_empty())
            .then(|| (current.clone(), Arc::downgrade(&builds)));
        *self = Self::Ready(builds);
        pending
    }

    fn recommend(&mut self, requested: &Weak<[LoaderBuild]>, version: &str) -> bool {
        let Self::Ready(builds) = self else {
            return false;
        };

        if !requested.ptr_eq(&Arc::downgrade(builds)) {
            return false;
        }

        LoaderBuild::mark_recommended(Arc::make_mut(builds), version);
        true
    }
}

struct LoaderChange {
    instance: ItemId,
    game: String,
    kind: VersionKind,
}

pub(super) struct Wizard {
    step: Step,
    query: Entity<InputState>,
    kind: Option<VersionKind>,
    game: Option<Version>,
    game_scroll: UniformListScrollHandle,
    loader: Loader,
    loader_chosen: bool,
    build: Option<String>,
    loader_versions: HashMap<Loader, LoaderVersionState>,
    java_requirement: Option<u8>,
    java_request: Option<Arc<Version>>,
    #[cfg(target_os = "android")]
    java_checked: bool,
    #[cfg(target_os = "android")]
    java_error: Option<String>,
    build_focus: FocusHandle,
    loader_focus: FocusHandle,
    step_focus: FocusHandle,
    pub(super) form: Option<InstanceForm>,
    suggested_name: String,
    source_focus: Option<FocusHandle>,
    picker: Option<LoaderPicker>,
    loader_change: Option<LoaderChange>,
}

impl Wizard {
    fn new(window: &mut Window, cx: &mut Context<AppShell>) -> Self {
        let query = input("搜索版本号，如 1.21.1", window, cx, |view, _| {
            if let Some(wizard) = &view.wizard {
                wizard.game_scroll.scroll_to_item(0, ScrollStrategy::Top);
            }
        });

        Self {
            step: Step::Game,
            query,
            kind: Some(VersionKind::Release),
            game: None,
            game_scroll: UniformListScrollHandle::new(),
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

    pub(super) fn reviewing_settings(&self) -> bool {
        self.step == Step::Settings
    }

    fn focus_step(&self, window: &mut Window, cx: &mut Context<AppShell>) {
        match self.step {
            Step::Game => focus_text_on_desktop(&self.query, &self.step_focus, window, cx),
            Step::Loader if self.loader_chosen => self.loader_focus.focus(window, cx),
            Step::Loader => self.step_focus.focus(window, cx),
            Step::Settings => {
                if let Some(form) = &self.form {
                    form.focus_on_entry(&self.step_focus, window, cx);
                }
            }
        }
    }

    fn choose_game(&mut self, game: &Version) {
        if self.game.as_ref().is_none_or(|active| active.id != game.id) {
            self.loader_versions.clear();
            self.loader = Loader::Vanilla;
            self.loader_chosen = false;
            self.build = None;
            self.java_requirement = None;
            self.java_request = None;
            #[cfg(target_os = "android")]
            {
                self.java_checked = false;
                self.java_error = None;
            }
            self.picker = None;
        }

        self.game = Some(game.clone());
    }

    fn builds(&self, loader: Loader) -> &[LoaderBuild] {
        match self.loader_versions.get(&loader) {
            Some(LoaderVersionState::Ready(builds)) => builds,
            _ => &[],
        }
    }

    fn loader_game(&self) -> Option<(&str, VersionKind)> {
        if let Some(change) = &self.loader_change {
            return Some((&change.game, change.kind));
        }

        self.game
            .as_ref()
            .map(|game| (game.id.as_str(), version_kind(game)))
    }

    fn loader_available(&self, loader: Loader) -> bool {
        loader == Loader::Vanilla || !self.builds(loader).is_empty()
    }

    fn selected_build(&self) -> Option<&LoaderBuild> {
        let id = self.build.as_deref()?;

        self.builds(self.loader)
            .iter()
            .find(|build| build.version == id)
    }

    fn choose_loader(&mut self, loader: Loader) {
        self.loader = loader;
        self.loader_chosen = true;
        let builds = self.builds(loader);
        self.build = builds
            .iter()
            .find(|build| build.recommended)
            .or_else(|| builds.iter().find(|build| build.stable))
            .or_else(|| builds.first())
            .map(|build| build.version.clone());
    }

    pub(super) fn settings_model(&self, cx: &gpui_kit::App) -> Option<Instance> {
        let game = self.game.as_ref()?;
        let mut instance = Instance::new(
            0,
            String::new(),
            game.id.clone(),
            self.loader,
            self.build.clone(),
        );
        instance.version_kind = Some(version_kind(game));
        instance.java_requirement = self.java_requirement;

        if let Some(form) = &self.form {
            instance.name = form.name.read(cx).value().trim().to_owned();
            instance.options = form.game.values(cx);
            instance.icon = form.icon.selected.clone();
        }

        Some(instance)
    }

    fn prepare_settings(
        &mut self,
        settings: &GameSettings,
        window: &mut Window,
        cx: &mut Context<AppShell>,
    ) {
        let Some(mut instance) = self.settings_model(cx) else {
            return;
        };

        let mut suggested = format!("Minecraft {}", instance.version);

        if instance.loader != Loader::Vanilla {
            suggested.push(' ');
            suggested.push_str(instance.loader.label());
        }

        if self.form.is_none() || instance.name == self.suggested_name {
            instance.name.clone_from(&suggested);
        }

        self.suggested_name = suggested;
        let mut next = InstanceForm::new(&instance, settings, window, cx);
        if let Some(previous) = self.form.take() {
            next.icon = previous.icon;
        }

        self.form = Some(next);
    }

    fn can_advance(&self, settings: &GameSettings, cx: &gpui_kit::App) -> bool {
        #[cfg(target_os = "android")]
        if !self.step.compatibility_allows(self.java_checked) {
            return false;
        }

        self.game.is_some()
            && match self.step {
                Step::Game => true,
                Step::Loader => {
                    self.loader_chosen
                        && (self.loader == Loader::Vanilla || self.selected_build().is_some())
                }
                Step::Settings => self.form.as_ref().is_some_and(|form| {
                    !form.name.read(cx).value().trim().is_empty()
                        && form.game.error(settings, cx).is_none()
                }),
            }
    }
}

impl AppShell {
    fn load_game_versions(&mut self, cx: &mut Context<Self>) {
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
        cx.spawn(async move |view, cx| {
            if let Ok(Some(versions)) = catalog_request(|| Ok(minecraft::cached_versions())).await {
                let _ = view.update(cx, |view, cx| {
                    if view.game_versions.preview(cached_request, versions) {
                        cx.notify();
                    }
                });
            }
        })
        .detach();
        cx.spawn(async move |view, cx| {
            let result = catalog_request(move || minecraft::versions(source)).await;
            let _ = view.update(cx, |view, cx| {
                if view.game_versions.finish(&request, result) {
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
                        let state = view.wizard.as_mut()?.loader_versions.get_mut(&loader)?;
                        let pending = state.publish(&requested, loader, result);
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

        self.wizard
            .get_or_insert_with(|| Wizard::new(window, cx))
            .source_focus = source_focus;
        self.create_origin = origin;
        self.navigate(Route::Create, window, cx);
        self.load_game_versions(cx);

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

        let mut wizard = Wizard::new(window, cx);
        wizard.step = Step::Loader;
        wizard.loader = instance.loader;
        wizard.loader_chosen = true;
        wizard.build.clone_from(&instance.build);
        wizard.source_focus = window.focused(cx);
        wizard.loader_change = Some(LoaderChange {
            instance: id,
            game: instance.version.clone(),
            kind: instance.kind().unwrap_or(VersionKind::Release),
        });
        self.wizard = Some(wizard);
        self.create_origin = Route::Detail(id);
        self.navigate(Route::Create, window, cx);
        self.load_game_versions(cx);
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
        cx: &Context<Self>,
    ) -> PageScaffold {
        let page = PageScaffold::new(
            "instance-loader-change",
            tr!("更换 Mod 加载器"),
            DESKTOP_MAIN_PADDING,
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
                            .on_click(cx.listener(|view, _, _, cx| view.load_game_versions(cx))),
                    )
                    .into_any_element(),
            ),
            VersionCatalog::Ready(_) if self.loader_change_version(change).is_none() => {
                Some(empty(tr!("Mojang 官方版本目录中没有此游戏版本"), cx).into_any_element())
            }
            _ => None,
        };

        page.body(
            column()
                .child(
                    row()
                        .justify_between()
                        .child(TEXT_H3.apply(div().child(instance.name.clone())))
                        .child(TEXT_DETAIL.apply(muted(
                            tr_format!("当前加载器 - {loader}", loader = current),
                            cx,
                        ))),
                )
                .children(catalog_status)
                .child(self.loader_step(wizard, cx)),
        )
        .footer(
            row()
                .justify_between()
                .child(
                    Button::new("cancel-loader-change", tr!("取消"))
                        .tile()
                        .variant(ButtonVariant::Outline)
                        .on_click(
                            cx.listener(|view, _, window, cx| view.cancel_create(window, cx)),
                        ),
                )
                .child(
                    Button::new("apply-loader-change", tr!("应用更改"))
                        .tile()
                        .variant(ButtonVariant::Primary)
                        .state(ButtonState::disabled_if(!available))
                        .on_click(cx.listener(|view, _, window, cx| {
                            view.confirm_loader_change(window, cx)
                        })),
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

        if advance && from == Step::Loader {
            self.game_settings.prepare();
            self.ensure_java_choices(window, cx);
            self.ensure_graphics_choices(window, cx);
        }

        let Some(wizard) = &mut self.wizard else {
            return;
        };

        self.icon_picker = None;
        wizard.step = match (wizard.step, advance) {
            (Step::Game, true) | (Step::Settings, false) => Step::Loader,
            (Step::Loader, false) => Step::Game,
            (Step::Loader, true) => {
                wizard.prepare_settings(&self.game_settings, window, cx);
                Step::Settings
            }
            (Step::Settings, true) => {
                let (Some(mut instance), Some(version)) =
                    (wizard.settings_model(cx), wizard.game.clone())
                else {
                    return;
                };

                instance.id = self.library.allocate_id();
                self.wizard = None;
                self.install_instance(instance, version, window, cx);
                return;
            }
            (Step::Game, false) => return self.cancel_create(window, cx),
        };
        wizard.step_focus.focus(window, cx);

        if wizard.step == Step::Loader {
            let needs_loader_versions = wizard.loader_versions.is_empty();
            self.load_required_java(window, cx);

            if needs_loader_versions {
                self.load_loader_versions(cx);
            }
        }

        self.page_motion = Some(PageMotion::slide_from(if advance {
            SPACE_S3
        } else {
            -SPACE_S3
        }));
        cx.notify();
    }

    pub(super) fn create_page(
        &self,
        window: &Window,
        compact_header: bool,
        cx: &Context<Self>,
    ) -> PageScaffold {
        if let Some(wizard) = self.wizard.as_ref()
            && let Some(change) = &wizard.loader_change
        {
            return self.loader_change_page(wizard, change, cx);
        }

        let mut base = PageScaffold::new("create-page", tr!("新建实例"), DESKTOP_MAIN_PADDING)
            .header_padding(SPACE_S4, SPACE_S2);

        let Some(wizard) = &self.wizard else {
            return base;
        };

        let colors = palette(cx);
        let selected_fill = colors
            .surface_selected
            .opacity(self.appearance.workspace_surface_opacity());
        let steps = row()
            .gap(SPACE_S3)
            .children(
                Step::ALL
                    .into_iter()
                    .enumerate()
                    .map(|(index, (step, label))| {
                        let current = wizard.step == step;
                        let passed = (wizard.step as usize) > index;

                        let color = if current || passed {
                            colors.accent
                        } else {
                            colors.text_muted
                        };

                        TEXT_LABEL.apply(
                            row()
                                .flex_1()
                                .px(SPACE_S3)
                                .min_h(BUTTON_MEDIUM)
                                .gap(SPACE_S2)
                                .relative()
                                .pb(STROKE_FOCUS)
                                .when(current, |tile| tile.bg(selected_fill))
                                .child(
                                    div()
                                        .absolute()
                                        .left_0()
                                        .right_0()
                                        .bottom_0()
                                        .h(STROKE_FOCUS)
                                        .bg(if passed { colors.accent } else { colors.border })
                                        .when(current, |track| {
                                            track.child(
                                                div().h_full().bg(colors.accent).with_animation(
                                                    ("wizard-line", index),
                                                    Animation::new(MOTION_NORMAL),
                                                    |line, t| {
                                                        line.w(gpui_kit::relative(
                                                            t * t * (3. - 2. * t),
                                                        ))
                                                    },
                                                ),
                                            )
                                        }),
                                )
                                .text_color(color)
                                .child(
                                    div()
                                        .size(ICON_MEDIUM)
                                        .border(STROKE_DIVIDER)
                                        .border_color(color)
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .when_else(
                                            passed,
                                            |badge| {
                                                badge
                                                    .bg(colors.accent)
                                                    .text_color(colors.on_accent)
                                                    .child(crate::design_system::control_glyph(
                                                        IconName::Check,
                                                        SPACE_S3,
                                                    ))
                                            },
                                            |badge| badge.child((index + 1).to_string()),
                                        ),
                                )
                                .child(tr!(label)),
                        )
                    }),
            );
        let step = wizard.step;
        let label = match (step, self.create_origin) {
            (Step::Game, Route::Home) => tr!("返回首页"),
            (Step::Game, _) => tr!("返回实例"),
            _ => tr!("上一步"),
        };
        let back =
            Button::back("create-back", label).on_click(cx.listener(move |view, _, window, cx| {
                view.change_wizard_step(step, StepAction::Back, window, cx)
            }));
        let back = base.place_back(back, compact_header);
        let create = (step == Step::Settings).then(|| {
            Button::new("create-instance", tr!("创建实例"))
                .tile()
                .variant(ButtonVariant::Primary)
                .state(ButtonState::disabled_if(
                    !wizard.can_advance(&self.game_settings, cx),
                ))
                .on_click(cx.listener(|view, _, window, cx| {
                    view.change_wizard_step(Step::Settings, StepAction::Create, window, cx)
                }))
        });

        if back.is_some() || create.is_some() {
            base = base.actions(row().children(back).children(create));
        }

        let steps = if compact_header && step != Step::Settings {
            base = base.title_companion(Some(steps.flex_1().min_w_0()));
            None
        } else {
            Some(steps.into_any_element())
        };

        match step {
            Step::Game => self.game_step(base, wizard, steps, cx),
            Step::Loader => {
                // Android checks the selected game and loads compatible builds in parallel.
                #[cfg(target_os = "android")]
                let base = self.version_check_status(base, wizard, cx);

                base.optional_toolbar(steps)
                    .body(self.loader_step(wizard, cx))
            }
            Step::Settings => {
                #[cfg(target_os = "android")]
                let base = self.version_check_status(base, wizard, cx);
                let compact = cfg!(target_os = "android")
                    && window.viewport_size().width < gpui_kit::px(1024.);

                base.optional_toolbar(steps)
                    .body(self.settings_step(wizard, compact, cx))
            }
        }
    }

    #[cfg(target_os = "android")]
    fn version_check_status(
        &self,
        base: PageScaffold,
        wizard: &Wizard,
        cx: &Context<Self>,
    ) -> PageScaffold {
        if let Some(error) = &wizard.java_error {
            base.body(
                row()
                    .child(
                        crate::design_system::status(
                            error.clone(),
                            crate::design_system::StatusTone::Danger,
                            cx,
                        )
                        .flex_1(),
                    )
                    .child(
                        Button::new("retry-version-profile", tr!("重试"))
                            .tile()
                            .variant(ButtonVariant::Outline)
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.load_required_java(window, cx)
                            })),
                    ),
            )
        } else if wizard.java_request.is_some() {
            base.body(TEXT_LABEL.apply(muted(tr!("正在检查版本兼容性"), cx)))
        } else {
            base
        }
    }

    fn game_step(
        &self,
        base: PageScaffold,
        wizard: &Wizard,
        steps: Option<AnyElement>,
        cx: &Context<Self>,
    ) -> PageScaffold {
        let directory = match &self.game_versions {
            VersionCatalog::Cached(_, directory) | VersionCatalog::Ready(directory) => {
                directory.clone()
            }
            VersionCatalog::Failed(error) => {
                return base.optional_toolbar(steps).body(
                    column()
                        .items_start()
                        .child(empty(
                            tr_format!("获取官方版本目录失败：{error}", error = error),
                            cx,
                        ))
                        .child(
                            Button::new("retry-version-manifest", tr!("重试"))
                                .tile()
                                .variant(ButtonVariant::Outline)
                                .on_click(
                                    cx.listener(|view, _, _, cx| view.load_game_versions(cx)),
                                ),
                        ),
                );
            }
            VersionCatalog::Idle | VersionCatalog::Loading(_) => {
                return base.optional_toolbar(steps).body(loading_indicator(
                    "version-catalog-loading",
                    tr!("正在读取 Mojang 官方版本目录…"),
                    cx,
                ));
            }
        };
        let query = wizard.query.read(cx).value().trim().to_lowercase();
        let mut versions: Vec<_> = directory
            .iter()
            .enumerate()
            .filter(|(_, release)| {
                wizard.kind.is_none_or(|kind| version_kind(release) == kind)
                    && (query.is_empty()
                        || release.id.to_lowercase().contains(&query)
                        || (release.id == "20w14infinite" && "20w14∞".contains(&query)))
            })
            .map(|(index, _)| index)
            .collect();

        if !query.is_empty() {
            versions.sort_by_key(|&index| !directory[index].id.eq_ignore_ascii_case(&query));
        }

        let filters = std::iter::once((None, tr!("全部"))).chain(
            VersionKind::ALL
                .into_iter()
                .map(|kind| (Some(kind), kind.label())),
        );
        let surface = self.appearance.workspace_surface(cx);
        let toolbar = column()
            .gap(SPACE_S2)
            .children(steps)
            .child(
                row()
                    .items_end()
                    .justify_between()
                    .child(step_title(tr!("选择 Minecraft 版本"), wizard))
                    .child(div().w(DESKTOP_INSPECTOR_WIDTH).child(search_field_on(
                        "wizard-version-query",
                        tr!("搜索版本"),
                        false,
                        &wizard.query,
                        surface,
                        cx,
                    ))),
            )
            .child(
                row()
                    .justify_between()
                    .child(row().gap(SPACE_S2).children(filters.map(|(kind, label)| {
                        Button::new(
                            ("version-kind", kind.map_or(0, |kind| kind as u32 + 1)),
                            label,
                        )
                        .tile()
                        .size(ControlSize::Small)
                        .variant(ButtonVariant::Outline)
                        .surface_opacity(surface.a)
                        .selected(wizard.kind == kind)
                        .on_click(cx.listener(move |view, _, _, cx| {
                            if let Some(wizard) = &mut view.wizard {
                                wizard.kind = kind;
                                wizard.game_scroll.scroll_to_item(0, ScrollStrategy::Top);
                                cx.notify();
                            }
                        }))
                    })))
                    .child(TEXT_CAPTION.apply(muted(tr_format!("{} 个版本", versions.len()), cx))),
            );
        let base = base.toolbar(toolbar).fixed_body();

        if versions.is_empty() {
            return base.body(
                column()
                    .items_start()
                    .child(empty(tr!("没有匹配的游戏版本，请调整搜索或筛选。"), cx))
                    .child(
                        row()
                            .children((wizard.kind.is_some() && !query.is_empty()).then(|| {
                                Button::new("search-all-game-versions", tr!("搜索全部版本"))
                                    .tile()
                                    .variant(ButtonVariant::Outline)
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        if let Some(wizard) = &mut view.wizard {
                                            wizard.kind = None;
                                        }

                                        cx.notify();
                                    }))
                            }))
                            .children((!query.is_empty()).then(|| {
                                Button::new("clear-game-version-search", tr!("清除搜索"))
                                    .tile()
                                    .variant(ButtonVariant::Outline)
                                    .on_click(cx.listener(|view, _, window, cx| {
                                        if let Some(wizard) = &view.wizard {
                                            wizard.query.update(cx, |query, cx| {
                                                query.set_value("", window, cx)
                                            });
                                            focus_text_on_desktop(
                                                &wizard.query,
                                                &wizard.step_focus,
                                                window,
                                                cx,
                                            );
                                        }
                                    }))
                            })),
                    ),
            );
        }

        let colors = palette(cx);
        let selected = wizard.game.as_ref().map(|game| game.id.clone());
        let parent = cx.weak_entity();
        let list = uniform_list("game-version-list", versions.len(), move |range, _, cx| {
            versions[range]
                .iter()
                .map(|&index| {
                    let release = directory[index].clone();
                    let active = selected.as_deref() == Some(release.id.as_str());
                    let kind = version_kind(&release);
                    let date = release
                        .release_time
                        .get(..10)
                        .unwrap_or(&release.release_time);
                    let parent = parent.clone();
                    let content = row()
                        .w_full()
                        .child(picture(kind.icon(), ICON_MEDIUM))
                        .child(
                            div()
                                .w(SPACE_S12 * 4.)
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(release.id.clone()),
                        )
                        .child(div().flex_1().child(div().flex().child(version_text_tag(
                            kind,
                            kind.label(),
                            cx,
                        ))))
                        .child(TEXT_LABEL.apply(muted(date.to_owned(), cx)))
                        .child(choice_mark(active, cx));

                    div()
                        .h(BUTTON_LIST_ROW)
                        .border_b(STROKE_DIVIDER)
                        .border_color(colors.border)
                        .child(
                            Button::with_content(
                                release.id.clone(),
                                format!("{} - {} - {}", release.id, kind.label(), date),
                                content,
                            )
                            .tile()
                            .full_width()
                            .fill_height(BUTTON_LIST_ROW - STROKE_DIVIDER)
                            .variant(ButtonVariant::Ghost)
                            .surface_opacity(surface.a)
                            .selected_row(active)
                            .on_click(move |_, window, cx| {
                                let _ = parent.update(cx, |view, cx| {
                                    if let Some(wizard) = &mut view.wizard
                                        && wizard.step == Step::Game
                                    {
                                        wizard.choose_game(&release);
                                        view.change_wizard_step(
                                            Step::Game,
                                            StepAction::Select,
                                            window,
                                            cx,
                                        );
                                    }
                                });
                            }),
                        )
                })
                .collect()
        })
        .flex_1()
        .min_h_0();

        base.body(
            TEXT_LABEL.apply(
                row()
                    .bg(surface)
                    .min_h(BUTTON_SMALL)
                    .px(LIST_ACTION_PADDING)
                    .text_color(colors.text_muted)
                    .child(div().w(ICON_MEDIUM))
                    .child(div().w(SPACE_S12 * 4.).child(tr!("版本号")))
                    .child(div().flex_1().child(tr!("类型")))
                    .child(tr!("发布时间"))
                    .child(div().w(ICON_SMALL)),
            ),
        )
        .body(list_scrollbar(list, &wizard.game_scroll).flex_1())
    }

    fn loader_step(&self, wizard: &Wizard, cx: &Context<Self>) -> impl IntoElement {
        let (game, kind) = wizard
            .loader_game()
            .expect("the loader step requires a game version");
        let colors = palette(cx);
        let opacity = self.appearance.workspace_surface_opacity();
        let columns = if cfg!(target_os = "android") { 4 } else { 5 };

        let failed: Vec<_> = Loader::installable()
            .filter(|loader| {
                matches!(
                    wizard.loader_versions.get(loader),
                    Some(LoaderVersionState::Failed)
                )
            })
            .map(Loader::label)
            .collect();

        column()
            .child(
                row()
                    .justify_between()
                    .child(step_title(tr!("选择 Mod 加载器"), wizard))
                    .child(TEXT_CAPTION.apply(muted(format!("Minecraft {game}"), cx))),
            )
            .child(
                div()
                    .grid()
                    .w_full()
                    .grid_cols(columns)
                    .gap(SPACE_S3)
                    .children(Loader::installable().enumerate().map(|(index, loader)| {
                        let selected = wizard.loader_chosen && loader == wizard.loader;
                        let available = wizard.loader_available(loader);
                        let version_state = wizard.loader_versions.get(&loader);
                        let loading = loader != Loader::Vanilla
                            && matches!(version_state, None | Some(LoaderVersionState::Loading(_)));
                        let state = match (loader, version_state) {
                            (Loader::Vanilla, _) => tr!("无需加载器").into(),
                            (_, Some(LoaderVersionState::Ready(builds))) if builds.is_empty() => {
                                tr!("不支持此版本").into()
                            }
                            (_, Some(LoaderVersionState::Ready(builds))) => {
                                tr_format!("{} 个版本", builds.len())
                            }
                            (_, Some(LoaderVersionState::Failed)) => tr!("读取失败").into(),
                            _ => tr!("正在读取…").into(),
                        };
                        let content = column()
                            .w_full()
                            .gap(SPACE_S4)
                            .py(SPACE_S3)
                            .child(
                                row()
                                    .justify_between()
                                    .child(picture(
                                        loader_icon(loader).unwrap_or_else(|| kind.icon()),
                                        SPACE_S12,
                                    ))
                                    .children(selected.then(|| icon(IconName::Check))),
                            )
                            .child(
                                column()
                                    .gap(SPACE_S1)
                                    .child(TEXT_H3.apply(div().child(loader.label())))
                                    .child(
                                        TEXT_CAPTION.apply(
                                            row()
                                                .gap(SPACE_S1)
                                                .text_color(colors.text_muted)
                                                .children(
                                                    loading
                                                        .then(|| loading_spinner(ICON_SMALL, cx)),
                                                )
                                                .child(state.clone()),
                                        ),
                                    ),
                            );

                        // Stagger content along diagonals, leaving the clickable grid fixed.
                        let lane = index % columns as usize + index / columns as usize;
                        let delay = (lane as f32 * 0.08).min(0.4);
                        let content = content.with_animation(
                            ("loader-entry", loader as u32),
                            Animation::new(MOTION_PAGE),
                            move |content, t| {
                                let progress = ((t - delay) / (1. - delay)).clamp(0., 1.);

                                content
                                    .relative()
                                    .top(SPACE_S3 * settle_offset(progress))
                                    .opacity(0.56 + 0.44 * progress)
                            },
                        );
                        let button = Button::with_content(
                            ("loader", loader as u32),
                            format!("{} - {state}", loader.label()),
                            content,
                        )
                        .tile()
                        .full_width()
                        .variant(ButtonVariant::Secondary)
                        .surface_opacity(opacity)
                        .selected(selected)
                        .state(ButtonState::disabled_if(!available))
                        .on_click(cx.listener(
                            move |view, _, window, cx| {
                                if let Some(wizard) = &mut view.wizard
                                    && wizard.step == Step::Loader
                                    && wizard.loader_available(loader)
                                {
                                    if !wizard.loader_chosen || wizard.loader != loader {
                                        wizard.choose_loader(loader);
                                    }

                                    if wizard.loader_change.is_some() {
                                        wizard.loader_focus.focus(window, cx);
                                        cx.notify();
                                    } else {
                                        view.change_wizard_step(
                                            Step::Loader,
                                            StepAction::Select,
                                            window,
                                            cx,
                                        );
                                    }
                                }
                            },
                        ));

                        div().min_w_0().child(if selected {
                            button.track_focus(&wizard.loader_focus)
                        } else {
                            button
                        })
                    })),
            )
            .children((!failed.is_empty()).then(|| {
                row()
                    .child(TEXT_CAPTION.apply(muted(
                        tr_format!("{} 版本目录读取失败", failed.join(tr!("、"))),
                        cx,
                    )))
                    .child(
                        Button::new("retry-loader-versions", tr!("重试"))
                            .tile()
                            .size(ControlSize::Small)
                            .variant(ButtonVariant::Outline)
                            .on_click(cx.listener(|view, _, _, cx| view.load_loader_versions(cx))),
                    )
            }))
            .children(
                wizard
                    .loader_change
                    .as_ref()
                    .and_then(|_| self.loader_build_entry(wizard, cx)),
            )
    }

    fn loader_build_entry(&self, wizard: &Wizard, cx: &Context<Self>) -> Option<AnyElement> {
        if wizard.loader == Loader::Vanilla || !wizard.loader_available(wizard.loader) {
            return None;
        }

        let build = wizard.selected_build();
        let current = wizard
            .build
            .clone()
            .unwrap_or_else(|| tr!("请选择版本").to_owned());
        let content = row()
            .w_full()
            .children(loader_icon(wizard.loader).map(|path| picture(path, ICON_LARGE)))
            .child(TEXT_LABEL.centered_label(div().flex_1(), current.clone(), 1.0))
            .children(build.map(|build| loader_build_tag(build, cx)))
            .child(TEXT_LABEL.centered_label(div(), tr!("选择版本"), 1.0))
            .child(inline_icon(IconName::ChevronRight));

        Some(
            column()
                .gap(SPACE_S1)
                .child(TEXT_LABEL.apply(div().child(tr!("加载器版本"))))
                .child(
                    Button::with_content(
                        "open-loader-picker",
                        tr_format!("选择加载器版本，当前 {}", current),
                        content,
                    )
                    .tile()
                    .full_width()
                    .variant(ButtonVariant::Outline)
                    .track_focus(&wizard.build_focus)
                    .on_click(
                        cx.listener(|view, _, window, cx| view.open_loader_picker(window, cx)),
                    ),
                )
                .into_any_element(),
        )
    }

    fn settings_step(
        &self,
        wizard: &Wizard,
        compact: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let page = column()
            .gap(SPACE_S2)
            .child(step_title(tr!("命名并确认配置"), wizard));

        let Some((form, instance)) = wizard.form.as_ref().zip(wizard.settings_model(cx)) else {
            return page;
        };

        let summary = column()
            .gap(SPACE_S2)
            .children(self.loader_build_entry(wizard, cx))
            .child(self.instance_icon_entry(&instance, &form.icon, IconTarget::Wizard, cx))
            .child(
                self.workspace_panel(cx)
                    .child(TEXT_H3.apply(div().child(tr!("运行配置"))))
                    .child(runtime_summary(&instance, Some(&self.game_settings), cx)),
            );
        let surface = self.appearance.workspace_surface(cx);

        if compact {
            return page
                .child(form.name_field(None, surface, cx))
                .child(summary)
                .child(form.game.instance_panel(&self.game_settings, surface, cx));
        }

        page.child(
            row()
                .items_start()
                .gap(SPACE_S6)
                .child(div().flex_1().min_w_0().child(form.fields(
                    None,
                    &self.game_settings,
                    surface,
                    cx,
                )))
                .child(summary.flex_1().min_w_0()),
        )
    }

    fn open_loader_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(wizard) = &mut self.wizard else {
            return;
        };

        let query = input("搜索加载器版本号", window, cx, |view, _| {
            if let Some(picker) = view
                .wizard
                .as_ref()
                .and_then(|wizard| wizard.picker.as_ref())
            {
                picker.scroll.scroll_to_item(0, ScrollStrategy::Top);
            }
        });
        let focus = cx.focus_handle().tab_stop(false);

        focus_text_on_desktop(&query, &focus, window, cx);
        wizard.picker = Some(LoaderPicker {
            query,
            focus,
            scroll: UniformListScrollHandle::new(),
        });
        cx.notify();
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
        let Some(wizard) = &self.wizard else {
            self.navigate_back(self.create_origin, window, cx);
            return;
        };

        if wizard.loader_change.is_some() {
            self.cancel_create(window, cx);
            return;
        }

        let step = wizard.step;
        self.change_wizard_step(step, StepAction::Back, window, cx);
    }

    fn close_loader_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(wizard) = &mut self.wizard {
            wizard.picker = None;
            wizard.build_focus.focus(window, cx);
            cx.notify();
        }
    }

    pub(super) fn loader_dialog(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.route != Route::Create {
            return None;
        }

        let wizard = self.wizard.as_ref()?;
        let picker = wizard.picker.as_ref()?;
        let (game, _) = wizard.loader_game()?;
        let filter = picker.query.read(cx).value().trim().to_lowercase();
        let mut matches: Vec<_> = wizard
            .builds(wizard.loader)
            .iter()
            .filter(|build| filter.is_empty() || build.version.to_lowercase().contains(&filter))
            .cloned()
            .collect();

        if !filter.is_empty() {
            matches.sort_by_key(|build| !build.version.eq_ignore_ascii_case(&filter));
        }

        let colors = palette(cx);
        let chosen = wizard.build.clone();
        let loader = wizard.loader;
        let view = column()
            .gap(SPACE_S3)
            .child(
                row()
                    .justify_between()
                    .child(muted(format!("{} - Minecraft {game}", loader.label()), cx))
                    .child(
                        Button::icon_only(
                            "cancel-loader-picker",
                            tr!("关闭版本选择"),
                            IconName::Close,
                        )
                        .variant(ButtonVariant::Ghost)
                        .on_click(
                            cx.listener(|view, _, window, cx| view.close_loader_picker(window, cx)),
                        ),
                    ),
            )
            .child(search_field(
                "loader-version-query",
                tr!("搜索加载器版本"),
                false,
                &picker.query,
                cx,
            ))
            .child(TEXT_CAPTION.apply(muted(tr_format!("{} 个版本", matches.len()), cx)))
            .children(
                matches
                    .is_empty()
                    .then(|| empty(tr!("没有匹配的加载器版本。"), cx)),
            );
        let has_matches = !matches.is_empty();
        let owner = cx.weak_entity();
        let rows = uniform_list(
            "loader-build-options",
            matches.len(),
            move |range, _, cx| {
                matches[range]
                    .iter()
                    .map(|build| {
                        let version = build.version.clone();
                        let selected = chosen.as_deref() == Some(version.as_str());
                        let owner = owner.clone();
                        let content = row()
                            .w_full()
                            .child(choice_mark(selected, cx))
                            .child(
                                div()
                                    .flex_1()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(version.clone()),
                            )
                            .child(loader_build_tag(build, cx));

                        div()
                            .h(BUTTON_LIST_ROW)
                            .border_b(STROKE_DIVIDER)
                            .border_color(colors.border)
                            .child(
                                Button::with_content(version.clone(), version.clone(), content)
                                    .tile()
                                    .full_width()
                                    .fill_height(BUTTON_LIST_ROW - STROKE_DIVIDER)
                                    .variant(ButtonVariant::Ghost)
                                    .selected_row(selected)
                                    .on_click(move |_, window, cx| {
                                        let _ = owner.update(cx, |view, cx| {
                                            if let Some(wizard) = &mut view.wizard {
                                                wizard.build = Some(version.clone());
                                            }

                                            view.close_loader_picker(window, cx);
                                        });
                                    }),
                            )
                    })
                    .collect()
            },
        )
        .h(BUTTON_LIST_ROW * 5.);
        let owner = cx.weak_entity();
        let view = view.children(
            has_matches.then(|| list_scrollbar(rows, &picker.scroll).h(BUTTON_LIST_ROW * 5.)),
        );

        Some(
            form_dialog(
                tr!("选择加载器版本"),
                &picker.focus,
                view,
                move |window, cx| {
                    let _ = owner.update(cx, |view, cx| view.close_loader_picker(window, cx));
                },
                window,
                cx,
            )
            .into_any_element(),
        )
    }
}

fn loader_label(loader: Loader, build: Option<&str>) -> String {
    build.map_or_else(
        || loader.label().to_owned(),
        |build| format!("{} {build}", loader.label()),
    )
}

fn step_title(title: &'static str, wizard: &Wizard) -> impl IntoElement {
    TEXT_H2.apply(
        div()
            .id("wizard-step-title")
            .role(Role::Heading)
            .aria_level(2)
            .track_focus(&wizard.step_focus)
            .child(title),
    )
}

fn loader_build_tag(build: &LoaderBuild, cx: &gpui_kit::App) -> impl IntoElement {
    let (kind, label) = if build.recommended {
        (VersionKind::Release, tr!("推荐版"))
    } else if build.stable {
        (VersionKind::Release, tr!("稳定版"))
    } else {
        (VersionKind::Snapshot, tr!("预发行"))
    };

    version_tag(kind, label, cx)
}

#[cfg(test)]
#[path = "../../../test/ui/desktop/create.rs"]
mod tests;
