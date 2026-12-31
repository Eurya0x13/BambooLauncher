use gpui_kit::base::{GlobalState, actions::Cancel};
use gpui_kit::{Context, Window};

use super::{AppShell, PageMotion, Route};

// Opening a task only covers its parent. Release previews when leaving the whole flow.
pub(super) fn preview_owner(route: Route, download_origin: Route) -> Route {
    match route {
        Route::Download(_) => download_origin,
        other => other,
    }
}

impl AppShell {
    #[cfg(target_os = "android")]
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
            || self.home.can_go_back()
    }

    pub(in crate::desktop) fn page_back_key(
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

    pub(super) fn menu_handles_back(window: &Window, cx: &gpui_kit::App) -> bool {
        GlobalState::is_in_deferred_context(cx) && window.is_action_available(&Cancel, cx)
    }

    // Popovers own their focus and dismiss handlers in both GPUI windows.
    pub(crate) fn dismiss_menu(window: &mut Window, cx: &mut gpui_kit::App) -> bool {
        if !Self::menu_handles_back(window, cx) {
            return false;
        }
        window.dispatch_action(Box::new(Cancel), cx);
        true
    }

    pub(super) fn handle_back(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if Self::dismiss_menu(window, cx) {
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
        {
            return true;
        }

        if self.appearance.compact && self.step_back_library(window, cx) {
            return true;
        }

        if self.exit_instance_multi_select(cx) {
            return true;
        }

        if self.route == Route::Resources && self.close_resource_filters(window, cx) {
            return true;
        }

        if self.route == Route::Accounts && self.step_back_account(window, cx) {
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
                if !self.leave_resources_origin(window, cx) {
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

    pub(in crate::desktop) fn navigate(
        &mut self,
        route: Route,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let motion = match (self.route, route) {
            (Route::Download(_), Route::Download(_)) | (Route::Launch(_), Route::Launch(_)) => None,
            (Route::Detail(_), Route::Resources) if self.resources.read(cx).has_detail_origin() => {
                Some(PageMotion::Forward)
            }
            (_, to) if to.is_main_page() => Some(PageMotion::Back),
            _ => Some(PageMotion::Forward),
        };
        self.change_route(route, motion, window, cx);
    }

    pub(in crate::desktop) fn navigate_back(
        &mut self,
        route: Route,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.change_route(route, Some(PageMotion::Back), window, cx);
    }

    fn change_route(
        &mut self,
        route: Route,
        motion: Option<PageMotion>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.route != route {
            #[cfg(target_os = "android")]
            self.reset_preview(cx);
            self.flush_instance_edits(window, cx);
            self.instance_list.reveal_home = self.route == Route::Home && route == Route::Instances;
            if route == Route::Instances && self.route.is_main_page() {
                self.instance_list.picked = None;
            }
            if self.route == Route::Home {
                self.leave_home(window, cx);
            } else if matches!(self.route, Route::Instances | Route::Detail(_)) {
                self.dismiss_composer(window, cx);
            }
            if route == Route::Home {
                self.return_scene(cx);
                self.home.enter();
            }
            if self.route == Route::Accounts {
                self.close_skins();
            }

            let previous = preview_owner(self.route, self.download_origin);
            let next = preview_owner(route, self.download_origin);
            if matches!(previous, Route::PackUpdate(_)) && !matches!(next, Route::PackUpdate(_)) {
                self.pack_update = None;
            }

            if previous == Route::ExportInstances
                && next != Route::ExportInstances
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
            self.instance_list.filters_open = false;
            self.instance_list.search_open = false;
            if self.route == Route::Resources || route == Route::Resources {
                self.resources.update(cx, |view, cx| {
                    view.set_active(route == Route::Resources, cx)
                });
            }
            // Main pages have their own shared timeline, independent of the navigation stack.
            self.page_motion = if self.route.is_main_page() && route.is_main_page() {
                None
            } else {
                motion
            };
            if !matches!(
                route,
                Route::Instances | Route::Resources | Route::Multiplayer
            ) {
                self.stage_title.reset();
            }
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

    pub(in crate::desktop) fn current_navigation(&self) -> Route {
        match self.route {
            Route::Detail(_)
            | Route::Create
            | Route::Launch(_)
            | Route::ExportInstances
            | Route::PackUpdate(_) => Route::Instances,
            route => route,
        }
    }

    fn pending_writes(&self) -> bool {
        !self.detail.saving.is_empty()
            || !self.detail.removing.is_empty()
            || self.game_save.is_some()
    }

    pub(in crate::desktop) fn can_close_window(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.flush_instance_edits(window, cx);
        #[cfg(any(windows, target_os = "linux"))]
        if self.installing_launcher() {
            return false;
        }

        if !self.pending_writes() {
            self.home.scene.update(cx, |scene, _| scene.shutdown());
            return true;
        }

        self.close_after_save = true;
        let message = if self.detail.removing.is_empty() {
            tr!("正在保存设置，完成后将自动关闭。")
        } else {
            tr!("正在删除实例，完成后将自动关闭。")
        };
        self.notify_message(message, cx);
        false
    }

    pub(in crate::desktop) fn finish_pending_close(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.close_after_save && !self.pending_writes() {
            self.home.scene.update(cx, |scene, _| scene.shutdown());
            window.remove_window();
        }
    }
}
