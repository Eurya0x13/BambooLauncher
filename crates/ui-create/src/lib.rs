#[macro_use]
extern crate bamboo_i18n;

use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, App, Context, Entity, FocusHandle, FontWeight, Hsla,
    Image, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, UniformListScrollHandle, Window, div,
    uniform_list,
};
use std::{
    collections::HashMap,
    sync::{Arc, Weak},
};

use bamboo_design::{
    design_system::{
        self, Button, ButtonState, ButtonVariant, ControlSize, IconName, InputState, choice_mark,
        icon, inline_icon, list_scrollbar, loading_indicator, loading_spinner, palette,
        search_field_on, settle_offset, spring_progress, tokens::*,
    },
    page_scaffold::PageScaffold,
};
use bamboo_instance::{Loader, manifest::Version};
use bamboo_loaders::{LoaderBuild, LoaderCatalog};
use bamboo_ui_badges::{version_tag, version_text_tag};
use bamboo_ui_model::{
    catalog::{VersionKind, loader_icon},
    model::{Instance, InstanceIcon, ItemId},
};
use bamboo_ui_settings::game::{AdvancedForm, GameHost, GameSettings};
use bamboo_ui_widgets::{
    Dispatch, column, empty, focus_text_on_desktop, input, muted, picture, row,
};

pub struct IconDraft {
    pub selected: InstanceIcon,
    pub custom_image: Option<Arc<Image>>,
    pub trigger: FocusHandle,
}

impl IconDraft {
    pub fn new(selected: InstanceIcon, trigger: FocusHandle) -> Self {
        let custom_image = match &selected {
            InstanceIcon::Custom(image) => Some(image.clone()),
            _ => None,
        };

        Self {
            selected,
            custom_image,
            trigger,
        }
    }

    pub fn select(&mut self, icon: InstanceIcon) {
        if let InstanceIcon::Custom(image) = &icon {
            self.custom_image = Some(image.clone());
        }

        self.selected = icon;
    }
}

pub struct InstanceForm {
    pub icon: IconDraft,
    pub name: Entity<InputState>,
    pub game: AdvancedForm,
}

impl InstanceForm {
    pub fn new(
        instance: &Instance,
        settings: &GameSettings,
        window: &mut Window,
        cx: &mut Context<impl GameHost>,
    ) -> Self {
        let name = input("输入实例名称", window, cx, |_, _| {});
        name.update(cx, |name, cx| {
            name.set_value(instance.name.clone(), window, cx)
        });

        Self {
            name,
            game: AdvancedForm::instance(
                settings,
                instance.options.clone(),
                instance.required_java(),
                window,
                cx,
            ),
            icon: IconDraft::new(instance.icon.clone(), cx.focus_handle()),
        }
    }

    pub fn focus_on_entry(&self, container: &FocusHandle, window: &mut Window, cx: &mut App) {
        focus_text_on_desktop(&self.name, container, window, cx);
    }

    pub fn name_field(
        &self,
        error: Option<&'static str>,
        surface: Hsla,
        cx: &App,
    ) -> impl IntoElement {
        crate::design_system::text_field_on(
            "instance-name",
            tr!("实例名称"),
            &self.name,
            error,
            surface,
            cx,
        )
    }

    pub fn fields(
        &self,
        error: Option<&'static str>,
        settings: &GameSettings,
        surface: Hsla,
        cx: &Context<impl GameHost>,
    ) -> impl IntoElement {
        column()
            .gap(SPACE_S2)
            .child(self.name_field(error, surface, cx))
            .child(self.game.instance_panel(settings, surface, cx))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Game,
    Loader,
    Settings,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum StepAction {
    Back,
    Select,
    Create,
}

#[derive(Default)]
pub enum VersionCatalog {
    #[default]
    Idle,
    Loading(Arc<()>),
    Cached(Arc<()>, Arc<[Version]>),
    Ready(Arc<[Version]>),
    Failed(String),
}

impl VersionCatalog {
    pub fn preview(&mut self, request: Arc<()>, versions: Vec<Version>) -> bool {
        if !matches!(self, Self::Loading(active) if Arc::ptr_eq(active, &request)) {
            return false;
        }

        *self = Self::Cached(request, versions.into());
        true
    }

    pub fn finish(&mut self, request: &Arc<()>, result: anyhow::Result<Vec<Version>>) -> bool {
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

pub use bamboo_ui_model::catalog::version_kind;

impl Step {
    #[cfg(any(test, target_os = "android"))]
    pub fn compatibility_allows(self, checked: bool) -> bool {
        self != Self::Settings || checked
    }

    pub const ALL: [(Self, &'static str); 3] = [
        (Self::Game, "游戏版本"),
        (Self::Loader, "Mod 加载器"),
        (Self::Settings, "命名确认"),
    ];
}

pub struct LoaderPicker {
    pub query: Entity<InputState>,
    pub focus: FocusHandle,
    pub scroll: UniformListScrollHandle,
}

pub enum LoaderVersionState {
    Loading(Arc<LoaderCatalog>),
    Ready(Arc<[LoaderBuild]>),
    Failed,
}

impl LoaderVersionState {
    pub fn publish(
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

    pub fn recommend(&mut self, requested: &Weak<[LoaderBuild]>, version: &str) -> bool {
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

pub struct LoaderChange {
    pub instance: ItemId,
    pub game: String,
    pub kind: VersionKind,
}

pub struct Wizard {
    pub draft_name: Option<String>,
    pub home_scene: Option<String>,
    pub step: Step,
    pub query: Entity<InputState>,
    pub kind: Option<VersionKind>,
    pub game: Option<Version>,
    pub game_scroll: UniformListScrollHandle,
    pub loader: Loader,
    pub loader_chosen: bool,
    pub build: Option<String>,
    pub loader_versions: HashMap<Loader, LoaderVersionState>,
    pub java_requirement: Option<u8>,
    pub java_request: Option<Arc<Version>>,
    #[cfg(target_os = "android")]
    pub java_checked: bool,
    #[cfg(target_os = "android")]
    pub java_error: Option<String>,
    pub build_focus: FocusHandle,
    pub loader_focus: FocusHandle,
    pub step_focus: FocusHandle,
    pub form: Option<InstanceForm>,
    pub suggested_name: String,
    pub source_focus: Option<FocusHandle>,
    pub picker: Option<LoaderPicker>,
    pub loader_change: Option<LoaderChange>,
}

impl Wizard {
    pub fn reviewing_settings(&self) -> bool {
        self.step == Step::Settings
    }

    pub fn focus_step(&self, window: &mut Window, cx: &mut Context<impl GameHost>) {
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

    pub fn choose_game(&mut self, game: &Version) {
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

    pub fn builds(&self, loader: Loader) -> &[LoaderBuild] {
        match self.loader_versions.get(&loader) {
            Some(LoaderVersionState::Ready(builds)) => builds,
            _ => &[],
        }
    }

    pub fn loader_game(&self) -> Option<(&str, VersionKind)> {
        if let Some(change) = &self.loader_change {
            return Some((&change.game, change.kind));
        }

        self.game
            .as_ref()
            .map(|game| (game.id.as_str(), version_kind(game)))
    }

    pub fn loader_available(&self, loader: Loader) -> bool {
        loader == Loader::Vanilla || !self.builds(loader).is_empty()
    }

    pub fn selected_build(&self) -> Option<&LoaderBuild> {
        let id = self.build.as_deref()?;

        self.builds(self.loader)
            .iter()
            .find(|build| build.version == id)
    }

    pub fn choose_loader(&mut self, loader: Loader) {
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

    pub fn settings_model(&self, cx: &gpui_kit::App) -> Option<Instance> {
        let game = self.game.as_ref()?;
        let mut instance = Instance::new(
            0,
            String::new(),
            game.id.clone(),
            self.loader,
            self.build.clone(),
        );
        instance.home_scene = self.home_scene.clone();
        instance.version_kind = Some(version_kind(game));
        instance.java_requirement = self.java_requirement;

        if let Some(form) = &self.form {
            instance.name = form.name.read(cx).value().trim().to_owned();
            instance.options = form.game.values(cx);
            instance.icon = form.icon.selected.clone();
        }

        Some(instance)
    }

    pub fn prepare_settings(
        &mut self,
        settings: &GameSettings,
        window: &mut Window,
        cx: &mut Context<impl GameHost>,
    ) {
        let Some(mut instance) = self.settings_model(cx) else {
            return;
        };

        let mut suggested = format!("Minecraft {}", instance.version);

        if instance.loader != Loader::Vanilla {
            suggested.push(' ');
            suggested.push_str(instance.loader.label());
        }

        // Entering the advanced flow before the version catalog is ready
        // can defer the first form until after the quick sheet has closed.
        if let Some(name) = self.draft_name.take() {
            instance.name = name;
        } else if self.form.is_none() || instance.name == self.suggested_name {
            instance.name.clone_from(&suggested);
        }

        self.suggested_name = suggested;
        let mut next = InstanceForm::new(&instance, settings, window, cx);
        if let Some(previous) = self.form.take() {
            next.icon = previous.icon;
        }

        self.form = Some(next);
    }

    pub fn can_advance(&self, settings: &GameSettings, cx: &gpui_kit::App) -> bool {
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

#[derive(Clone)]
pub enum PickerAction {
    Reload,
    RetryLoaders,
    Build,
    Filter(Option<VersionKind>),
    ClearKind,
    ClearQuery,
    Game(Version),
    Loader(Loader),
}

pub struct VersionPicker<'a> {
    pub game_versions: &'a VersionCatalog,
    pub surface: Hsla,
    pub opacity: f32,
    pub actions: Dispatch<PickerAction>,
}

impl VersionPicker<'_> {
    pub fn game_step(
        &self,
        base: PageScaffold,
        wizard: &Wizard,
        steps: Option<AnyElement>,
        cx: &App,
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
                                .on_click(self.actions.click(PickerAction::Reload)),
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
        let surface = self.surface;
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
                        .on_click(self.actions.click(PickerAction::Filter(kind)))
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
                                    .on_click(self.actions.click(PickerAction::ClearKind))
                            }))
                            .children((!query.is_empty()).then(|| {
                                Button::new("clear-game-version-search", tr!("清除搜索"))
                                    .tile()
                                    .variant(ButtonVariant::Outline)
                                    .on_click(self.actions.click(PickerAction::ClearQuery))
                            })),
                    ),
            );
        }

        let colors = palette(cx);
        let selected = wizard.game.as_ref().map(|game| game.id.clone());
        let parent = self.actions.clone();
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
                            .on_click(parent.click(PickerAction::Game(release))),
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

    pub fn loader_step(&self, wizard: &Wizard, cx: &App) -> impl IntoElement + use<> {
        let (game, kind) = wizard
            .loader_game()
            .expect("the loader step requires a game version");
        let colors = palette(cx);
        let opacity = self.opacity;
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
                                    .opacity(0.56 + 0.44 * spring_progress(progress))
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
                        .on_click(self.actions.click(PickerAction::Loader(loader)));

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
                            .on_click(self.actions.click(PickerAction::RetryLoaders)),
                    )
            }))
            .children(
                wizard
                    .loader_change
                    .as_ref()
                    .and_then(|_| self.loader_build_entry(wizard, cx)),
            )
    }

    pub fn loader_build_entry(&self, wizard: &Wizard, cx: &App) -> Option<AnyElement> {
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
                    .on_click(self.actions.click(PickerAction::Build)),
                )
                .into_any_element(),
        )
    }
}

pub fn loader_label(loader: Loader, build: Option<&str>) -> String {
    build.map_or_else(
        || loader.label().to_owned(),
        |build| format!("{} {build}", loader.label()),
    )
}

pub fn step_title(title: &'static str, wizard: &Wizard) -> impl IntoElement {
    TEXT_H2.apply(
        div()
            .id("wizard-step-title")
            .role(Role::Heading)
            .aria_level(2)
            .track_focus(&wizard.step_focus)
            .child(title),
    )
}

pub fn loader_build_tag(build: &LoaderBuild, cx: &gpui_kit::App) -> impl IntoElement {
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
