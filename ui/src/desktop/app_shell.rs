use std::time::{Duration, Instant};

use gpui_kit::base::{GlobalState, actions::Cancel};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, FocusHandle, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _,
    Render, Role, ScrollHandle, StatefulInteractiveElement as _, Styled as _, StyledImage as _,
    Task, Window, div, img, px,
};

use crate::design_system::{
    Button, Continuous, Curve, IconName, StatusTone, loading_spinner, motion_progress, palette,
    popup_entry, progress, scaled_icon, tokens::*,
};

use super::{
    accounts::AccountPage,
    create::{VersionCatalog, Wizard},
    downloads::Download,
    home::Wings,
    instance_icons::IconPicker,
    instances::{InstanceDetail, InstanceList, export::InstanceExport},
    model::Library,
    multiplayer::Multiplayer,
    overlay::Overlay,
    pack_update::PackUpdatePage,
    page_scaffold::{PageMotion, PageScaffold, WorkspaceLayout},
    resources::ResourceBrowser,
    settings::{
        SettingsTab, appearance::AppearanceSettings, controls::ControlSettings, game::GameSettings,
    },
    store,
    widgets::{column, row},
};

/// Pages follow the window down to this width, then scroll sideways. It is below the
/// preferred client size because a scaled display can leave fewer logical pixels.
const PAGE_FLOOR_WIDTH: gpui_kit::Pixels = px(880.);

/// The shell and camera must agree on the safe workspace in both landscape orientations.
#[cfg(target_os = "android")]
pub(super) fn mobile_viewport(window: &Window) -> (f32, f32, f32, f32) {
    let (safe, bar) = crate::android_insets::logical(window);
    let size = window.viewport_size();
    let left = safe.left.max(bar.left);
    let top = safe.top.max(bar.top);
    let width = size.width - left - safe.right.max(bar.right);
    let height = size.height - top - safe.bottom;

    (left.into(), top.into(), width.into(), height.into())
}

struct Notice {
    message: String,
    tone: StatusTone,
    shown_at: Instant,
    closing_at: Option<Instant>,
}

pub(super) use bamboo_ui_model::Route;
pub(crate) struct AppShell {
    #[cfg(target_os = "android")]
    keyboard_reveal: crate::android::KeyboardReveal,
    pub(super) route: Route,
    pub(super) library: Library,
    pub(super) instance_list: InstanceList,
    pub(super) instance_export: Option<InstanceExport>,
    pub(super) archive_exporting: bool,
    pub(super) pack_update: Option<PackUpdatePage>,
    pub(super) detail: InstanceDetail,
    #[cfg(not(target_os = "android"))]
    pub(super) close_after_save: bool,
    pub(super) repairing: std::collections::HashSet<std::path::PathBuf>,
    pub(super) overlay: Option<Overlay>,
    pub(super) icon_picker: Option<IconPicker>,
    pub(super) home: super::home::Home,
    pub(super) downloads: Vec<Download>,
    pub(super) download_origin: Route,
    pub(super) create_origin: Route,
    pub(super) wizard: Option<Wizard>,
    pub(super) game_versions: VersionCatalog,
    pub(super) resources: ResourceBrowser,
    pub(super) multiplayer: Multiplayer,
    pub(super) lounge: super::multiplayer::Lounge,
    pub(super) updates: super::settings::update::State,
    pub(super) accounts: AccountPage,
    pub(super) java_settings: super::java_runtime::JavaSettings,
    pub(super) settings_tab: SettingsTab,
    #[cfg(not(target_os = "android"))]
    pub(super) scope_marker: crate::design_system::NavigationMarker,
    pub(super) settings_nav: super::settings::SettingsNav,
    pub(super) settings_scroll: ScrollHandle,
    pub(super) game_settings: GameSettings,
    pub(super) controls: ControlSettings,
    pub(super) game_launch: super::launch::GameLaunch,
    pub(super) home_create_focus: FocusHandle,
    pub(super) home_details_focus: FocusHandle,
    pub(super) appearance: AppearanceSettings,
    notice: Option<Notice>,
    pub(super) page_motion: Option<PageMotion>,
    notice_timer: Option<Task<()>>,
    pub(super) page_focus: FocusHandle,
}

impl AppShell {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        #[cfg(target_os = "android")]
        crate::android_insets::observe(cx);
        let page_focus = cx.focus_handle().tab_stop(false);
        page_focus.focus(window, cx);
        let (game_settings, game_settings_error) = match store::load_global_settings() {
            Ok(settings) => (settings, None),
            Err(error) => (Default::default(), Some(error)),
        };
        crate::i18n::apply(game_settings.language.resolve(), cx);
        let game_settings_error = game_settings_error
            .map(|error| tr_format!("读取游戏设置失败 - {error:#}", error = error));
        let (mut library, library_error) = match store::load_library() {
            Ok((library, failed)) => (
                library,
                (failed > 0)
                    .then(|| tr_format!("有 {failed} 个实例的配置无法读取", failed = failed)),
            ),
            Err(error) => (
                Library::default(),
                Some(tr_format!("读取实例失败：{error:#}", error = error)),
            ),
        };
        let account_error = match crate::minecraft::account::store::load_accounts() {
            Ok(saved) => {
                library.restore_accounts(saved);
                None
            }
            Err(error) => Some(tr_format!("读取账户失败 - {error:#}", error = error)),
        };
        let accounts = AccountPage::new(&library.accounts, window, cx);
        let instance_list = super::instances::new_list(&library.instances, window, cx);
        let detail = InstanceDetail::new(window, cx);
        let (appearance, theme_error) = AppearanceSettings::new(window, cx);

        appearance.apply_theme(window, cx);
        cx.on_app_quit(|view, _| {
            if let Err(error) = view.appearance.flush() {
                log::warn!("Could not save appearance: {error:#}");
            }

            std::future::ready(())
        })
        .detach();
        #[cfg(not(target_os = "android"))]
        {
            // Let a normal close finish the durable writes before GPUI starts
            // tearing down the window and timing out its quit observers.
            let owner = cx.weak_entity();
            window.on_window_should_close(cx, move |_, cx| {
                owner
                    .update(cx, |view, cx| view.can_close_window(cx))
                    .unwrap_or(true)
            });

            cx.on_app_quit(|view, _| {
                let pending = std::mem::take(&mut view.detail.saving);
                async move {
                    for save in pending.into_values() {
                        save.task.await;
                    }
                }
            })
            .detach();
        }

        cx.on_app_quit(|view, cx| {
            let worker = view.multiplayer.stop_on_quit();
            let executor = cx.background_executor().clone();
            async move {
                if let Some(worker) = worker {
                    executor
                        .spawn(async move {
                            let _ = worker.join();
                        })
                        .await;
                }
            }
        })
        .detach();
        cx.observe_window_appearance(window, |view, window, cx| {
            view.apply_theme(window, cx);
            cx.notify();
        })
        .detach();
        #[cfg(target_os = "android")]
        cx.observe_window_activation(window, |view, window, cx| {
            if window.is_window_active()
                && view.route == Route::Settings
                && view.settings_tab == SettingsTab::Controls
            {
                view.open_settings_tab(window, cx);
            }
        })
        .detach();

        let mut view = Self {
            #[cfg(target_os = "android")]
            keyboard_reveal: Default::default(),
            route: Route::Home,
            library,
            instance_list,
            instance_export: None,
            archive_exporting: false,
            pack_update: None,
            detail,
            #[cfg(not(target_os = "android"))]
            close_after_save: false,
            appearance,
            page_focus,
            home_details_focus: cx.focus_handle(),
            repairing: Default::default(),
            overlay: None,
            icon_picker: None,
            home: super::home::Home::new(window, cx),
            downloads: Vec::new(),
            download_origin: Route::Instances,
            create_origin: Route::Instances,
            wizard: None,
            game_versions: VersionCatalog::default(),
            accounts,
            java_settings: super::java_runtime::JavaSettings::new(cx),
            settings_tab: SettingsTab::default(),
            #[cfg(not(target_os = "android"))]
            scope_marker: Default::default(),
            settings_nav: super::settings::SettingsNav::new(window, cx),
            settings_scroll: ScrollHandle::new(),
            game_settings: GameSettings::new(game_settings),
            controls: ControlSettings::new(window, cx),
            game_launch: super::launch::GameLaunch::default(),
            resources: super::resources::new_browser(window, cx),
            multiplayer: super::multiplayer::new(window, cx),
            lounge: Default::default(),
            updates: Default::default(),
            home_create_focus: cx.focus_handle(),
            notice: None,
            page_motion: None,
            notice_timer: None,
        };
        view.restore_selected_session(cx);
        let download_error = match view.restore_downloads(window, cx) {
            Ok(0) => None,
            Ok(count) => Some(tr_format!("有 {count} 个下载任务无法恢复", count = count)),
            Err(error) => Some(tr_format!("恢复下载任务失败 - {error:#}", error = error)),
        };
        let errors: Vec<_> = [
            library_error,
            account_error,
            game_settings_error,
            theme_error,
            download_error,
        ]
        .into_iter()
        .flatten()
        .collect();

        if !errors.is_empty() {
            view.notify_error(errors.join(" - "), cx);
        }

        view.refresh_wallpaper(window, cx);
        #[cfg(target_os = "android")]
        {
            view.restore_room(window, cx);
            let (pending, resolve) = crate::android::pending_shortcuts(cx);
            cx.spawn_in(window, async move |view, cx| {
                while let Ok(token) = pending.recv().await {
                    let key = resolve(token);
                    if view
                        .update_in(cx, |view, window, cx| view.open_shortcut(key, window, cx))
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
            let pending_back = crate::android::pending_back();
            cx.spawn_in(window, async move |view, cx| {
                while pending_back.recv().await.is_ok() {
                    if view
                        .update_in(cx, |view, window, cx| {
                            view.handle_back(window, cx);
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
        }
        view
    }

    #[allow(dead_code)]
    pub(crate) fn can_handle_android_back(&self, cx: &gpui_kit::App) -> bool {
        GlobalState::is_in_deferred_context(cx)
            || self.has_appearance_dialog()
            || self.has_account_dialog()
            || self.icon_picker.is_some()
            || self.has_loader_dialog()
            || self.overlay.is_some()
            || self.has_tool_dialog()
            || self.has_server_form()
            || self.has_instance_multi_select()
            || self.route != Route::Home
            || self.home.can_go_back(cx)
    }

    fn page_back_key(
        &mut self,
        event: &gpui_kit::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.keystroke.key != "escape"
            || event.is_held
            || event.keystroke.modifiers != Default::default()
        {
            return;
        }

        if self.handle_back(window, cx) {
            cx.stop_propagation();
        }
    }

    fn handle_back(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        // Popovers own their focus and dismiss handlers, including long-press menus.
        if GlobalState::is_in_deferred_context(cx) && window.is_action_available(&Cancel, cx) {
            window.dispatch_action(Box::new(Cancel), cx);
            return true;
        }

        if self.close_appearance_dialog(window, cx)
            || self.dismiss_account_dialog(window, cx)
            || self.dismiss_instance_icon(window, cx)
            || self.dismiss_loader_dialog(window, cx)
            || self.dismiss_overlay(window, cx)
            || self.close_tool_dialog(window, cx)
            || self.dismiss_server_form(window, cx)
            || self.dismiss_composer(window, cx)
            || self.exit_instance_multi_select(cx)
        {
            return true;
        }

        if self.route == Route::Resources && std::mem::take(&mut self.resources.filters_expanded) {
            self.page_focus.focus(window, cx);
            cx.notify();
            return true;
        }

        if self.route == Route::Settings && self.settings_nav.search.active(cx) {
            self.clear_settings_search(window, cx);
            self.page_focus.focus(window, cx);
            cx.notify();
            return true;
        }

        match self.route {
            Route::Home => self.home_back(window, cx),
            Route::Detail(_) => {
                self.step_back_detail(window, cx);
                true
            }
            Route::Skins => {
                self.leave_skins(window, cx);
                true
            }
            Route::Create => {
                self.step_back_create(window, cx);
                true
            }
            Route::ExportInstances => {
                self.close_instance_export(window, cx);
                true
            }
            Route::PackUpdate(id) => {
                self.leave_pack_update(id, window, cx);
                true
            }
            Route::Download(_) => {
                self.leave_download(window, cx);
                true
            }
            Route::Launch(id) => {
                self.leave_launch(id, window, cx);
                true
            }
            Route::Resources => {
                if !self.return_to_results(cx) && !self.leave_resources_origin(window, cx) {
                    self.navigate_back(Route::Home, window, cx);
                }

                true
            }
            Route::Instances | Route::Multiplayer | Route::Settings | Route::Accounts => {
                self.navigate_back(Route::Home, window, cx);
                true
            }
        }
    }

    pub(super) fn navigate(&mut self, route: Route, window: &mut Window, cx: &mut Context<Self>) {
        let motion = match (self.route, route) {
            (_, Route::Skins) => Some(PageMotion::slide_from(SPACE_S2)),
            (Route::Download(_), Route::Download(_)) | (Route::Launch(_), Route::Launch(_)) => None,
            (Route::Detail(_), Route::Resources) if self.resources.has_detail_origin() => {
                Some(PageMotion::Forward)
            }
            (
                _,
                Route::Create
                | Route::ExportInstances
                | Route::PackUpdate(_)
                | Route::Detail(_)
                | Route::Download(_)
                | Route::Launch(_),
            ) => Some(PageMotion::Forward),
            (from, to) if from.is_main_page() && to.is_main_page() => {
                let order = |route| match route {
                    Route::Home => 0,
                    Route::Instances => 1,
                    Route::Resources => 2,
                    Route::Multiplayer => 3,
                    Route::Settings => 4,
                    Route::Accounts => 5,
                    _ => unreachable!(),
                };
                Some(PageMotion::MainPage {
                    from_right: order(to) > order(from),
                })
            }
            (_, to) if to.is_main_page() => Some(PageMotion::Back),
            _ => None,
        };
        self.change_route(route, motion, window, cx);
    }

    pub(super) fn navigate_back(
        &mut self,
        route: Route,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let motion = if self.route == Route::Skins {
            PageMotion::slide_from(-SPACE_S2)
        } else {
            PageMotion::Back
        };

        self.change_route(route, Some(motion), window, cx);
    }

    fn change_route(
        &mut self,
        route: Route,
        motion: Option<PageMotion>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.route != route {
            if self.route == Route::Home {
                self.leave_home(window, cx);
            } else if matches!(self.route, Route::Instances | Route::Detail(_)) {
                self.dismiss_composer(window, cx);
            }
            if self.route == Route::Multiplayer {
                self.lounge.leave(window, cx);
            }
            if route == Route::Home {
                self.return_scene(cx);
                self.home.enter();
            }
            let accounts = |route| matches!(route, Route::Accounts | Route::Skins);
            if accounts(self.route)
                && !(accounts(route) && self.appearance.staged)
                && !(route == Route::Skins)
            {
                self.close_skins();
            }

            if matches!(self.route, Route::PackUpdate(_)) && !matches!(route, Route::PackUpdate(_))
            {
                self.pack_update = None;
            }

            if self.route == Route::ExportInstances
                && self
                    .instance_export
                    .as_ref()
                    .is_some_and(|page| !page.in_progress())
            {
                self.instance_export = None;
            }

            self.dismiss_tool();
            self.cancel_mod_source_lookup();
            self.icon_picker = None;
            self.page_motion = motion;
            if self.route == Route::Settings {
                self.clear_settings_search(window, cx);
            }
            self.route = route;
            self.page_focus.focus(window, cx);

            if route == Route::Settings {
                self.open_settings_tab(window, cx);
            }

            if route == Route::Multiplayer {
                self.prepare_multiplayer(window, cx);
            }

            cx.notify();
        }
    }

    pub(super) fn notify_message(&mut self, message: impl Into<String>, cx: &mut Context<Self>) {
        self.show_notice(message.into(), StatusTone::Neutral, cx);
    }

    pub(super) fn notify_success(&mut self, message: impl Into<String>, cx: &mut Context<Self>) {
        self.show_notice(message.into(), StatusTone::Success, cx);
    }

    pub(super) fn notify_warning(&mut self, message: impl Into<String>, cx: &mut Context<Self>) {
        self.show_notice(message.into(), StatusTone::Warning, cx);
    }

    pub(super) fn notify_error(&mut self, message: impl Into<String>, cx: &mut Context<Self>) {
        self.show_notice(message.into(), StatusTone::Danger, cx);
    }

    pub(super) fn show_notice(
        &mut self,
        message: String,
        tone: StatusTone,
        cx: &mut Context<Self>,
    ) {
        self.notice = Some(Notice {
            message,
            tone,
            shown_at: Instant::now(),
            closing_at: None,
        });
        self.notice_timer = Some(cx.spawn(async |view, cx| {
            cx.background_executor().timer(Duration::from_secs(3)).await;
            let animate = view
                .update(cx, |view, cx| {
                    if cx.reduce_motion() {
                        view.notice = None;
                        cx.notify();
                        return false;
                    }
                    if let Some(notice) = &mut view.notice {
                        notice.closing_at = Some(Instant::now());
                        cx.notify();
                        return true;
                    }
                    false
                })
                .unwrap_or(false);
            if !animate {
                return;
            }
            cx.background_executor().timer(MOTION_FAST).await;
            let _ = view.update(cx, |view, cx| {
                if view
                    .notice
                    .as_ref()
                    .is_some_and(|notice| notice.closing_at.is_some())
                {
                    view.notice = None;
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    pub(super) fn current_navigation(&self) -> Route {
        match self.route {
            Route::Detail(_)
            | Route::Create
            | Route::Launch(_)
            | Route::ExportInstances
            | Route::PackUpdate(_) => Route::Instances,
            Route::Skins => Route::Accounts,
            route => route,
        }
    }

    #[cfg(not(target_os = "android"))]
    fn can_close_window(&mut self, cx: &mut Context<Self>) -> bool {
        #[cfg(any(windows, target_os = "linux"))]
        if self.installing_launcher() {
            return false;
        }

        if self.detail.saving.is_empty() {
            return true;
        }

        self.close_after_save = true;
        self.notify_message(tr!("正在保存实例设置，完成后将自动关闭。"), cx);
        false
    }

    #[cfg(not(target_os = "android"))]
    pub(super) fn window_controls(
        window: &Window,
        cx: &Context<Self>,
        icon: impl Fn(&'static str, &'static str, IconName) -> Button,
    ) -> [Button; 3] {
        let fullscreen = window.is_fullscreen();
        let (screen_label, screen_icon) = if fullscreen {
            (tr!("退出全屏"), IconName::Minimize)
        } else {
            (tr!("全屏"), IconName::Maximize)
        };

        [
            icon("window-minimize", tr!("最小化"), IconName::Minus)
                .on_click(|_, window, _| window.minimize_window()),
            icon("window-fullscreen", screen_label, screen_icon)
                .on_click(|_, window, _| window.toggle_fullscreen()),
            icon("window-close", tr!("关闭"), IconName::Close).on_click(cx.listener(
                |view, _, window, cx| {
                    if view.can_close_window(cx) {
                        window.remove_window();
                    }
                },
            )),
        ]
    }

    pub(super) fn header_filters(
        &self,
        show_filters: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let clear_filters = match self.route {
            Route::Instances => self.instance_list.filters_active(cx),
            Route::Resources if !self.resources.showing_detail() => {
                self.resources.filters_active(cx)
            }
            _ => false,
        };

        row()
            .gap_0()
            .children(show_filters.then(|| {
                let expanded = self.resources.filters_expanded;
                let label = if expanded {
                    tr!("收起筛选")
                } else {
                    tr!("展开筛选")
                };

                Button::topbar_icon("resource-filter-disclosure", label, IconName::Funnel)
                    .selected(expanded)
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.resources.filters_expanded = !expanded;
                        cx.notify();
                    }))
            }))
            .children(clear_filters.then(|| {
                Button::topbar_icon("clear-page-filters", tr!("清除筛选"), IconName::FunnelX)
                    .tile()
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.page_focus.focus(window, cx);

                        match view.route {
                            Route::Instances => view.clear_instance_filters(window, cx),
                            Route::Resources => view.clear_resource_filters(window, cx),
                            _ => {}
                        }
                    }))
            }))
    }
}

impl Render for AppShell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        window.set_rem_size(px(16.) * self.appearance.ui_scale());

        #[cfg(any(windows, target_os = "linux"))]
        if self.installing_launcher() {
            let colors = palette(cx);
            return div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .gap(SPACE_S3)
                .bg(colors.canvas)
                .text_color(colors.text)
                .child(loading_spinner(ICON_SMALL, cx))
                .child(TEXT_LABEL.apply(div().child(tr!("正在安装并等待新版窗口就绪"))));
        }

        let scenery = self.update_stage(window, cx);
        let staged = scenery.is_some();
        let backdrop = self.appearance.backdrop().filter(|_| !staged);
        let colors = palette(cx);
        #[cfg(target_os = "android")]
        let (safe, topbar_safe) = {
            let enabled = self.can_handle_android_back(cx);
            crate::android::set_can_handle_back(cx, enabled);
            crate::android_insets::logical(window)
        };
        #[cfg(not(target_os = "android"))]
        let (safe, topbar_safe) = (gpui_kit::Edges::default(), gpui_kit::Edges::default());
        let viewport_size = window.viewport_size();
        let safe_height = viewport_size.height - safe.top - safe.bottom;
        let inset = safe.left.max(topbar_safe.left);
        let right = safe.right.max(topbar_safe.right);
        let top = safe.top.max(topbar_safe.top);
        let layout = WorkspaceLayout::new(
            viewport_size.width,
            safe_height,
            inset,
            right,
            cfg!(target_os = "android"),
        );
        let chrome = bamboo_ui_home::layout::Layout::new(
            layout.width.into(),
            f32::from(viewport_size.height - top - safe.bottom).max(1.),
            self.appearance.ui_scale(),
            cfg!(target_os = "android"),
        );
        let gutter = px(chrome.inset / self.appearance.ui_scale());
        let wings = scenery.map_or_else(
            || Wings::new(chrome.width, chrome.scale),
            |scenery| scenery.wings,
        );
        let compact_header = layout.compact;
        let workspace_width = layout.width;
        self.resources
            .adapt_panes(!staged && layout.single_pane_resources(self.appearance.ui_scale()));
        let show_filters = self.route == Route::Resources
            && cfg!(target_os = "android")
            && !self.resources.showing_detail()
            && (safe_height < COMPACT_RESOURCES_HEIGHT
                || workspace_width
                    < RESOURCE_FILTER_MIN_COLUMN_WIDTH * 4. + SPACE_S4 * 3. + gutter * 2.);

        // The instance page owns its disclosure at every width.
        if self.route == Route::Resources && !show_filters {
            self.resources.filters_expanded = false;
        }

        if staged {
            self.sync_character(window, cx);
        }

        let mut page = match self.route {
            Route::Home => PageScaffold::new("home-page", "", px(0.)),
            Route::Instances => {
                self.sync_composer(window, cx);
                self.instances_page(workspace_width, compact_header, safe_height, window, cx)
            }
            Route::ExportInstances => self.instance_export_page(cx),
            Route::PackUpdate(id) => self.pack_update_page(id, cx),
            Route::Detail(id) if staged => self.instance_panel(id, wings, chrome, cx),
            Route::Detail(id) => self.instance_detail(id, layout, safe_height, cx),
            Route::Create => self.create_page(window, chrome, cx),
            Route::Resources if staged => PageScaffold::new("resources-page", "", px(0.)),
            Route::Resources => self.resources_page(
                workspace_width,
                show_filters,
                compact_header,
                gutter,
                window,
                cx,
            ),
            Route::Multiplayer if staged => PageScaffold::new("multiplayer", "", px(0.)),
            Route::Multiplayer => self.multiplayer_page(cx),
            Route::Download(id) => self.download_page(id, chrome, window, cx),
            Route::Launch(_) if staged => PageScaffold::new("launch-stage", "", px(0.)),
            Route::Launch(id) => self.missing_launch_page(id, cx),
            Route::Settings => {
                let page = PageScaffold::new("settings-page", "", px(0.));
                #[cfg(target_os = "android")]
                let page = self.settings_activity(page);
                page
            }
            Route::Skins | Route::Accounts if staged => {
                PageScaffold::new("accounts-page", "", px(0.))
            }
            Route::Skins => self.skins_page(layout, gutter, safe_height, cx),
            Route::Accounts => self.accounts_page(layout, window, cx),
        };

        if matches!(
            self.route,
            Route::Instances
                | Route::Resources
                | Route::Multiplayer
                | Route::Settings
                | Route::Accounts
        ) {
            let min_width = match self.route {
                Route::Instances => 1210.,
                Route::Multiplayer => 640.,
                _ => 0.,
            };
            let room = workspace_width >= px(min_width) * self.appearance.ui_scale();
            page = page.large_title(!compact_header && (cfg!(target_os = "android") || room));
        }

        // The library sizes its own cards. Resources lay out panes within the gutter.
        if !staged
            && !matches!(
                self.route,
                Route::Home | Route::Instances | Route::Resources
            )
        {
            page = page.gutter(gutter);
        }

        let activities = page.take_activities();
        // A new scene brings its own panels in. Only tabs move inside them.
        let motion = self.page_motion.filter(|motion| {
            !staged
                || !matches!(
                    motion,
                    PageMotion::MainPage { .. } | PageMotion::Forward | PageMotion::Back
                )
        });
        let page = page.in_workspace(
            layout,
            motion,
            staged || self.appearance.has_backdrop(),
            safe.bottom,
        );
        let night = self.appearance.night(window);
        self.home.update_lighting(night, window, cx);
        let departing = self.departing_scene();
        let scene = scenery.map(|scenery| self.page_scene(scenery, chrome, window, cx));

        let page = match self.route {
            Route::Launch(id) if staged => {
                self.launch_stage(id, chrome, window, cx).into_any_element()
            }
            Route::Detail(id) if staged => self
                .instance_stage(id, wings, chrome, page, window, cx)
                .into_any_element(),
            Route::Multiplayer if staged => self
                .multiplayer_stage(wings, chrome, window, cx)
                .into_any_element(),
            Route::Skins | Route::Accounts if staged => self
                .accounts_stage(wings, chrome, window, cx)
                .into_any_element(),
            Route::Resources if staged => self
                .resources_stage(wings, chrome, window, cx)
                .into_any_element(),
            Route::Settings => self.settings_stage(chrome, window, cx).into_any_element(),
            _ => page.into_any_element(),
        };
        let home =
            (self.route == Route::Home).then(|| self.home_page(window, safe, topbar_safe, cx));
        let header = (self.route != Route::Home).then(|| {
            div()
                .pl(inset)
                .pr(right)
                .pt(top)
                .flex_none()
                .child(self.home_bar(chrome, show_filters, window, cx))
        });
        let content = match self.route {
            Route::Instances => self.island_content(),
            // The touch detail uses a single workspace for both side panels.
            Route::Detail(_) if cfg!(target_os = "android") && staged => self.entry(cx),
            _ => 1.,
        };
        let lift = super::page_scaffold::PageTurn::landing(content) * 16.;
        let fixed_page = matches!(
            self.route,
            Route::Launch(_) | Route::ExportInstances | Route::PackUpdate(_)
        );

        let dialogs = [
            self.home_dialog(window, safe, cx),
            self.tool_dialog(window, cx),
            self.overlay_view(window, cx),
            self.loader_dialog(window, cx),
            self.instance_icon_dialog(window, cx),
            self.account_dialog(window, cx),
            #[cfg(not(target_os = "android"))]
            self.java_dialog(window, cx),
            self.appearance_dialog(window, cx),
        ];
        #[cfg(target_os = "android")]
        {
            // An outgoing island may still be drawn underneath a plain page.
            let covered = home.is_none() && scene.is_none() || dialogs.iter().any(Option::is_some);
            self.home
                .scene
                .update(cx, |stage, cx| stage.set_covered(covered, cx));
        }

        let notice_width =
            (viewport_size.width - inset - right - DESKTOP_MAIN_PADDING * 2.).max(px(1.));
        let panel = || {
            TEXT_BODY.apply(
                div()
                    .max_w(DESKTOP_INSPECTOR_WIDTH.min(notice_width))
                    .text_color(colors.text)
                    .bg(colors.surface_raised)
                    .border(STROKE_DIVIDER)
                    .border_color(colors.border)
                    .g2_stroke(Curve::Floating, STROKE_DIVIDER)
                    .rounded(super::staging::STAGE_RADIUS)
                    .shadow(vec![popover_shadow(colors.shadow)]),
            )
        };

        let mut notice = self.notice.as_ref().map(|notice| {
            let now = Instant::now();
            let tone = notice.tone.color(colors);
            let exit = notice.closing_at.map(|started| {
                let t = motion_progress(started, now, MOTION_FAST);
                if t < 1. && !cx.reduce_motion() {
                    window.request_animation_frame();
                }
                1. - t
            });

            panel()
                .px(SPACE_S3)
                .py(SPACE_S2)
                .when_some(exit.filter(|_| !cx.reduce_motion()), |panel, t| {
                    popup_entry(panel, t)
                })
                .when(
                    exit.is_none()
                        && !cx.reduce_motion()
                        && now.duration_since(notice.shown_at) < MOTION_FAST,
                    |panel| {
                        window.request_animation_frame();
                        let t = motion_progress(notice.shown_at, now, MOTION_FAST);
                        popup_entry(panel, t)
                    },
                )
                .id("operation-status")
                .role(if matches!(notice.tone, StatusTone::Danger) {
                    Role::Alert
                } else {
                    Role::Status
                })
                .child(
                    row()
                        .gap(SPACE_S3)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_center()
                                .flex_shrink_0()
                                .size(ui_length(SPACE_S6 + SPACE_S1))
                                .bg(tone.opacity(0.12))
                                .g2(Curve::Chip)
                                .text_color(tone)
                                .child(scaled_icon(
                                    notice.tone.marker().unwrap_or(IconName::Info),
                                    1.,
                                )),
                        )
                        .child(div().min_w_0().child(notice.message.clone())),
                )
        });

        // Errors from an open editor belong above its backdrop. Ordinary activity
        // cards remain behind it and cannot cover the dialog's action row.
        let alert = if !cfg!(target_os = "android")
            && dialogs.iter().any(Option::is_some)
            && self
                .notice
                .as_ref()
                .is_some_and(|n| matches!(n.tone, StatusTone::Warning | StatusTone::Danger))
        {
            notice.take()
        } else {
            None
        };

        // Keep retries reachable at large UI scales, including the raised footer
        // of the instance panel over the landscape.
        let mut notice_bottom = SPACE_S12 + SPACE_S6;
        if !cfg!(target_os = "android") && matches!(self.route, Route::Detail(_)) {
            if staged {
                notice_bottom += px(super::staging::BOTTOM);
            }
            notice_bottom *= self.appearance.ui_scale();
        }

        let shell = div().id("app-shell");
        let shell = shell.when(self.route == Route::Settings, |el| {
            el.capture_key_down(cx.listener(Self::settings_keys))
        });
        let shell = shell
            .tab_group()
            .track_focus(&self.page_focus)
            .size_full()
            .when(
                !cfg!(target_os = "android") && !staged && fixed_page,
                |shell| shell.min_w(PAGE_FLOOR_WIDTH),
            )
            .flex()
            .flex_col()
            .relative()
            .bg(self.tide_canvas(cx))
            .text_color(colors.text)
            .children(backdrop.map(|(image, opacity)| {
                div().absolute().inset_0().overflow_hidden().child(
                    img(image)
                        .size_full()
                        .object_fit(ObjectFit::Cover)
                        .opacity(opacity),
                )
            }))
            .when(home.is_some(), |el| {
                el.on_key_down(cx.listener(Self::home_keys))
            })
            .when(
                matches!(self.route, Route::Create | Route::Detail(_) | Route::Skins)
                    && !cfg!(target_os = "android"),
                |el| el.on_key_down(cx.listener(Self::page_back_key)),
            )
            .when(self.route == Route::Instances, |el| {
                el.on_key_down(cx.listener(Self::instance_keys))
            })
            .children(home)
            .children(departing)
            .children(scene)
            .children(header)
            .when(self.route != Route::Home, |shell| {
                shell.child(
                    div().flex().flex_1().min_h_0().pl(inset).child(
                        TEXT_BODY.apply(
                            div()
                                .id("workspace")
                                .role(Role::Main)
                                .flex_1()
                                .min_w_0()
                                .min_h_0()
                                .pr(right)
                                .relative()
                                .top(px(lift * chrome.scale))
                                .opacity(self.surfacing() * content)
                                .when(cfg!(target_os = "android") || content > 0., |body| {
                                    body.child(page)
                                }),
                        ),
                    ),
                )
            })
            .when(!activities.is_empty() || notice.is_some(), |shell| {
                shell.child(
                    column()
                        .absolute()
                        .bottom(notice_bottom + safe.bottom)
                        .right(DESKTOP_MAIN_PADDING + safe.right)
                        .items_end()
                        .gap(SPACE_S2)
                        .children(notice)
                        .children(activities.into_iter().map(|activity| {
                            panel()
                                .block_mouse_except_scroll()
                                .px(SPACE_S4)
                                .py(SPACE_S3)
                                .id(activity.id)
                                .role(Role::Status)
                                .flex()
                                .flex_col()
                                .gap(SPACE_S2)
                                .child(
                                    row()
                                        .gap(SPACE_S2)
                                        .child(loading_spinner(ICON_SMALL, cx))
                                        .child(
                                            TEXT_LABEL
                                                .apply(div().min_w_0().child(activity.message)),
                                        ),
                                )
                                .when_some(activity.meter, |panel, (label, fraction)| {
                                    panel.w(DESKTOP_INSPECTOR_WIDTH).child(progress(
                                        "activity-progress",
                                        label,
                                        fraction,
                                        cx,
                                    ))
                                })
                        })),
                )
            });

        #[cfg(not(target_os = "android"))]
        let shell = shell.on_drop(cx.listener(
            |view, files: &gpui_kit::ExternalPaths, window, cx| {
                view.receive_files(files.paths().to_vec(), window, cx);
            },
        ));

        // A window manager may force a tiled client below its native minimum.
        let viewport = div()
            .id("app-viewport")
            .size_full()
            .when(!cfg!(target_os = "android"), |viewport| {
                viewport.overflow_x_scroll()
            })
            .child(TEXT_BODY.apply(shell));
        let viewport = div()
            .size_full()
            .child(viewport)
            .children(dialogs.into_iter().flatten());

        #[cfg(target_os = "android")]
        let viewport = viewport
            .relative()
            .top(-self.keyboard_reveal.offset(window, cx));

        viewport.children(alert.map(|alert| {
            use gpui_kit::{anchored, deferred, point};

            // GPUI dialogs are deferred at layer 10, popovers at 100.
            let origin = point(safe.left + SPACE_S3, safe.top + SPACE_S3);
            deferred(anchored().position(origin).child(alert)).with_priority(20)
        }))
    }
}
