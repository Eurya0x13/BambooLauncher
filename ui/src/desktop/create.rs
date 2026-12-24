mod quick;
pub(super) use quick::Composer;

use bamboo_core::download::catalog_request;
use std::{collections::HashMap, sync::Arc};

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, Context, FontWeight, IntoElement, ParentElement as _,
    ScrollStrategy, Styled as _, UniformListScrollHandle, Window, div, uniform_list,
};

use crate::design_system::{
    Button, ButtonState, ButtonVariant, IconName, choice_mark, form_dialog, list_scrollbar,
    loading_indicator, palette, search_field, tokens::*,
};
use crate::minecraft::{self, LoaderCatalog, Version};
#[cfg(not(target_os = "android"))]
use bamboo_ui_home::terrain::World;

use super::{
    app_shell::{AppShell, Route},
    catalog::{Loader, VersionKind},
    instance_icons::IconTarget,
    model::{Instance, ItemId},
    page_scaffold::{PageMotion, PageScaffold},
    widgets::{column, empty, focus_text_on_desktop, input, muted, row, runtime_summary},
};

use bamboo_ui_create::*;
pub(super) use bamboo_ui_create::{VersionCatalog, Wizard, version_kind};
use bamboo_ui_widgets::Dispatch;

fn new_wizard(window: &mut Window, cx: &mut Context<AppShell>) -> Wizard {
    let query = input("搜索版本号，如 1.21.1", window, cx, |view, _| {
        if let Some(wizard) = &view.wizard {
            wizard.game_scroll.scroll_to_item(0, ScrollStrategy::Top);
        }
    });

    Wizard {
        draft_name: None,
        home_scene: None,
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

        let mut wizard = new_wizard(window, cx);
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
                .child(self.version_picker(cx).loader_step(wizard, cx)),
        )
        .footer(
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
                                                    Animation::new(MOTION_NORMAL).with_easing(
                                                        crate::design_system::spring_progress,
                                                    ),
                                                    |line, t| line.w(gpui_kit::relative(t)),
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
        let parent = match step {
            Step::Game => self.create_origin.title(),
            Step::Loader => tr!("游戏版本"),
            Step::Settings => tr!("Mod 加载器"),
        };
        base.place_back(Button::back("create-back", parent).on_click(cx.listener(
            move |view, _, window, cx| view.change_wizard_step(step, StepAction::Back, window, cx),
        )));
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

        if let Some(create) = create {
            base = base.actions(create);
        }

        let steps = if compact_header && step != Step::Settings {
            base = base.title_companion(Some(steps.flex_1().min_w_0()));
            None
        } else {
            Some(steps.into_any_element())
        };

        match step {
            Step::Game => self.version_picker(cx).game_step(base, wizard, steps, cx),
            Step::Loader => {
                // Android checks the selected game and loads compatible builds in parallel.
                #[cfg(target_os = "android")]
                let base = self.version_check_status(base, wizard, cx);

                base.optional_toolbar(steps)
                    .body(self.version_picker(cx).loader_step(wizard, cx))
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

    fn version_picker(&self, cx: &Context<Self>) -> VersionPicker<'_> {
        VersionPicker {
            game_versions: &self.game_versions,
            surface: self.appearance.workspace_surface(cx),
            opacity: self.appearance.workspace_surface_opacity(),
            actions: Dispatch::new(cx, Self::picker_action),
        }
    }

    fn picker_action(&mut self, action: PickerAction, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            PickerAction::Reload => self.load_game_versions(cx),
            PickerAction::RetryLoaders => self.load_loader_versions(cx),
            PickerAction::Build => self.open_loader_picker(window, cx),
            PickerAction::Filter(kind) => {
                if let Some(wizard) = &mut self.wizard {
                    wizard.kind = kind;
                    wizard.game_scroll.scroll_to_item(0, ScrollStrategy::Top);
                    cx.notify();
                }
            }
            PickerAction::ClearKind => {
                if let Some(wizard) = &mut self.wizard {
                    wizard.kind = None;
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
            PickerAction::Game(release) => {
                if let Some(wizard) = &mut self.wizard
                    && wizard.step == Step::Game
                {
                    wizard.choose_game(&release);
                    self.change_wizard_step(Step::Game, StepAction::Select, window, cx);
                }
            }
            PickerAction::Loader(loader) => {
                if let Some(wizard) = &mut self.wizard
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
                        self.change_wizard_step(Step::Loader, StepAction::Select, window, cx);
                    }
                }
            }
        }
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

        #[cfg(not(target_os = "android"))]
        let page = page.child(self.landscape_step(wizard, cx));

        let summary = column()
            .gap(SPACE_S2)
            .children(self.version_picker(cx).loader_build_entry(wizard, cx))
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

    #[cfg(not(target_os = "android"))]
    fn landscape_step(&self, wizard: &Wizard, cx: &Context<Self>) -> impl IntoElement {
        let selected = World::for_instance(wizard.home_scene.as_deref(), None);
        let choices = std::iter::once(World::Island { seed: 0, biome: 0 })
            .chain(World::ALL)
            .enumerate()
            .map(|(index, world)| {
                let active = if index == 0 {
                    matches!(selected, World::Island { .. })
                } else {
                    selected == world
                };
                let label = if index == 0 {
                    tr!("随机").to_owned()
                } else {
                    super::home::scene_name(world)
                };
                Button::new(("create-scene", index), label)
                    .variant(if active {
                        ButtonVariant::Primary
                    } else {
                        ButtonVariant::Outline
                    })
                    .on_click(cx.listener(move |view, _, _, cx| {
                        let world = if index == 0 {
                            view.draft_island()
                        } else {
                            world
                        };
                        if let Some(wizard) = &mut view.wizard {
                            wizard.home_scene = Some(world.key());
                            cx.notify();
                        }
                    }))
            });

        self.workspace_panel(cx)
            .gap(SPACE_S2)
            .child(
                row()
                    .justify_between()
                    .child(TEXT_LABEL.apply(div().child(tr!("实例地景"))))
                    .child(TEXT_DETAIL.apply(div().child(super::home::scene_name(selected)))),
            )
            .child(row().flex_wrap().gap(SPACE_S2).children(choices))
            .when(matches!(selected, World::Island { .. }), |panel| {
                panel.child(
                    Button::labeled_icon(
                        "create-reroll-island",
                        tr!("换一座"),
                        IconName::RefreshCw,
                    )
                    .variant(ButtonVariant::Ghost)
                    .on_click(cx.listener(|view, _, _, cx| {
                        let world = view.draft_island();
                        if let Some(wizard) = &mut view.wizard {
                            wizard.home_scene = Some(world.key());
                            cx.notify();
                        }
                    })),
                )
            })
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
