#[macro_use]
extern crate bamboo_i18n;

mod loader_options;
pub use loader_options::LoaderOptions;

use gpui_kit::{
    AnyElement, App, Context, Entity, FocusHandle, Hsla, Image, IntoElement, ParentElement as _,
    Styled as _, UniformListScrollHandle, Window, div,
};
use std::{
    collections::HashMap,
    sync::{Arc, Weak},
};

use bamboo_design::design_system::{
    self, Button, ButtonVariant, ControlSize, IconName, InputState, inline_icon, tokens::*,
};
use bamboo_instance::{Loader, manifest::Version};
use bamboo_loaders::{LoaderBuild, LoaderCatalog};
use bamboo_ui_model::{
    catalog::{VersionKind, loader_icon},
    model::{Instance, InstanceIcon, ItemId},
};
use bamboo_ui_settings::game::{AdvancedForm, GameHost, GameSettings};
use bamboo_ui_widgets::{Dispatch, column, focus_text_on_desktop, input, muted, picture, row};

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
    pub fn next(self) -> Option<Self> {
        match self {
            Self::Game => Some(Self::Loader),
            Self::Loader => Some(Self::Settings),
            Self::Settings => None,
        }
    }

    pub fn previous(self) -> Option<Self> {
        match self {
            Self::Game => None,
            Self::Loader => Some(Self::Game),
            Self::Settings => Some(Self::Loader),
        }
    }

    pub fn accessible(self, has_game: bool, selection_ready: bool) -> bool {
        match self {
            Self::Game => true,
            Self::Loader => has_game,
            Self::Settings => has_game && selection_ready,
        }
    }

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
    pub options: LoaderOptions,
    pub closing: Option<std::time::Instant>,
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
    pub editing_settings: bool,
    pub game: Option<Version>,
    pub pending_game: Option<Version>,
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

    /// Change versions while keeping the chosen loader. Its build is resolved again
    /// when the new version's loader catalog arrives.
    pub fn switch_game(&mut self, game: &Version) {
        let changed = self.game.as_ref().is_none_or(|active| active.id != game.id);
        let loader = if self.loader_chosen {
            self.loader
        } else {
            Loader::Vanilla
        };

        self.choose_game(game);
        if changed || !self.loader_chosen {
            self.choose_loader(loader);
        }
    }

    /// Pick a default build for a loader that was chosen before its catalog loaded.
    pub fn settle_loader(&mut self, loader: Loader) {
        if self.loader_change.is_none()
            && self.loader_chosen
            && self.loader == loader
            && self.build.is_none()
        {
            self.choose_loader(loader);
        }
    }

    pub fn selection_ready(&self) -> bool {
        self.game.is_some()
            && self.loader_chosen
            && (self.loader == Loader::Vanilla || self.selected_build().is_some())
    }

    /// The loader's catalog status, and whether it is still loading.
    pub fn loader_status(&self, loader: Loader) -> (String, bool) {
        if loader == Loader::Vanilla {
            return (tr!("无需加载器").to_owned(), false);
        }

        match self.loader_versions.get(&loader) {
            Some(LoaderVersionState::Ready(builds)) if builds.is_empty() => {
                (tr!("不支持此版本").to_owned(), false)
            }
            Some(LoaderVersionState::Ready(builds)) => {
                (tr_format!("{} 个版本", builds.len()), false)
            }
            Some(LoaderVersionState::Failed) => (tr!("读取失败").to_owned(), false),
            None | Some(LoaderVersionState::Loading(_)) => (tr!("正在读取…").to_owned(), true),
        }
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

    fn suggestion(&self) -> Option<String> {
        let mut name = format!("Minecraft {}", self.game.as_ref()?.id);

        if self.loader != Loader::Vanilla {
            name.push(' ');
            name.push_str(self.loader.label());
        }

        Some(name)
    }

    /// Keep an untouched suggested name in step with the version and loader.
    pub fn refresh_name(&mut self, window: &mut Window, cx: &mut Context<impl GameHost>) {
        let (Some(form), Some(suggested)) = (&self.form, self.suggestion()) else {
            return;
        };

        let untouched = form.name.read(cx).value().trim() == self.suggested_name;
        if untouched {
            form.name
                .update(cx, |name, cx| name.set_value(suggested.clone(), window, cx));
        }

        self.suggested_name = suggested;
    }

    pub fn prepare_settings(
        &mut self,
        settings: &GameSettings,
        window: &mut Window,
        cx: &mut Context<impl GameHost>,
    ) {
        let (Some(mut instance), Some(suggested)) = (self.settings_model(cx), self.suggestion())
        else {
            return;
        };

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

    fn form_valid(&self, settings: &GameSettings, cx: &gpui_kit::App) -> bool {
        self.form.as_ref().is_some_and(|form| {
            !form.name.read(cx).value().trim().is_empty() && form.game.error(settings, cx).is_none()
        })
    }

    pub fn can_advance(&self, settings: &GameSettings, cx: &gpui_kit::App) -> bool {
        #[cfg(target_os = "android")]
        if !self.step.compatibility_allows(self.java_checked) {
            return false;
        }

        self.game.is_some()
            && match self.step {
                Step::Game => true,
                Step::Loader => self.selection_ready(),
                Step::Settings => self.selection_ready() && self.form_valid(settings, cx),
            }
    }
}

const CONTROL_VARIANT: ButtonVariant = if cfg!(target_os = "android") {
    ButtonVariant::AccentGhost
} else {
    ButtonVariant::Secondary
};

#[derive(Clone)]
pub enum PickerAction {
    Reload,
    RetryLoaders,
    Build,
    Filter(Option<VersionKind>),
    ClearKind,
    ClearQuery,
    Loader(Loader),
}

pub fn filtered_versions(
    directory: &[Version],
    kind: Option<VersionKind>,
    query: &str,
) -> Vec<usize> {
    let mut versions: Vec<_> = directory
        .iter()
        .enumerate()
        .filter(|(_, release)| {
            kind.is_none_or(|kind| version_kind(release) == kind)
                && (query.is_empty()
                    || release.id.to_lowercase().contains(query)
                    || (release.id == "20w14infinite" && "20w14∞".contains(query)))
        })
        .map(|(index, _)| index)
        .collect();

    if !query.is_empty() {
        versions.sort_by_key(|&index| !directory[index].id.eq_ignore_ascii_case(query));
    }

    versions
}

pub struct VersionPicker {
    pub actions: Dispatch<PickerAction>,
}

impl VersionPicker {
    pub fn loader_retry(&self, wizard: &Wizard, cx: &App) -> Option<AnyElement> {
        let failed: Vec<_> = Loader::installable()
            .filter(|loader| {
                matches!(
                    wizard.loader_versions.get(loader),
                    Some(LoaderVersionState::Failed)
                )
            })
            .map(Loader::label)
            .collect();

        if failed.is_empty() {
            return None;
        }

        Some(
            row()
                .child(TEXT_CAPTION.apply(muted(
                    tr_format!("{} 版本目录读取失败", failed.join(tr!("、"))),
                    cx,
                )))
                .child(
                    Button::new("retry-loader-versions", tr!("重试"))
                        .tile()
                        .size(ControlSize::Small)
                        .variant(CONTROL_VARIANT)
                        .on_click(self.actions.click(PickerAction::RetryLoaders)),
                )
                .into_any_element(),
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
        let mark = loader_icon(wizard.loader);
        let content = row()
            .w_full()
            .children(mark.map(|path| picture(path, ICON_LARGE)))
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
                    .variant(CONTROL_VARIANT)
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

pub fn loader_build_tag(build: &LoaderBuild, cx: &gpui_kit::App) -> AnyElement {
    let label = if build.recommended {
        tr!("推荐版")
    } else if build.stable {
        tr!("稳定版")
    } else {
        tr!("预发行")
    };

    TEXT_CAPTION.apply(muted(label, cx)).into_any_element()
}

#[cfg(test)]
#[path = "../../../test/ui/desktop/create.rs"]
mod tests;
