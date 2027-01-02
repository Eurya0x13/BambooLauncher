#[cfg(feature = "dev-shell")]
mod dev;

mod navigation;
mod notice;
#[cfg(any(target_os = "android", test))]
mod predictive;
mod relay;
mod render;

use gpui_kit::{AppContext as _, Context, Entity, FocusHandle, ScrollHandle, Task, Window};

use super::{
    accounts::AccountPage,
    create::{VersionCatalog, Wizard},
    downloads::{Download, DownloadMonitor},
    instance_icons::IconPicker,
    instances::{InstanceDetail, InstanceList, export::InstanceExport},
    model::Library,
    multiplayer::Multiplayer,
    overlay::Overlay,
    pack_update::PackUpdatePage,
    page_scaffold::PageMotion,
    resources::ResourcesView,
    settings::{
        SettingsTab, appearance::AppearanceSettings, controls::ControlSettings, game::GameSettings,
    },
    store,
};
use notice::NoticeBar;
pub(super) use render::{Workspace, safe_viewport};

pub(super) use bamboo_ui_widgets::safe_area::{home_indicator, safe_insets};

pub(super) use bamboo_ui_model::Route;
pub(crate) struct AppShell {
    #[cfg(target_os = "android")]
    keyboard_reveal: crate::android::KeyboardReveal,
    #[cfg(target_os = "android")]
    back: Option<predictive::Track<predictive::Target>>,
    pub(super) route: Route,
    pub(super) relay: relay::Relay,
    pub(super) stage_title: super::staging::StageTitle,
    pub(super) library: Library,
    pub(super) instance_list: InstanceList,
    pub(super) instance_export: Option<InstanceExport>,
    pub(super) archive_exporting: bool,
    pub(super) pack_update: Option<PackUpdatePage>,
    pub(super) detail: InstanceDetail,
    pub(super) close_after_save: bool,
    pub(super) repairing: std::collections::HashSet<std::path::PathBuf>,
    pub(super) overlay: Option<Overlay>,
    pub(super) icon_picker: Option<IconPicker>,
    pub(super) home: super::home::Home,
    pub(super) downloads: Vec<Download>,
    pub(super) monitor: Entity<DownloadMonitor>,
    pub(super) download_origin: Route,
    pub(super) create_origin: Route,
    pub(super) wizard: Option<Wizard>,
    pub(super) game_versions: VersionCatalog,
    pub(super) resources: Entity<ResourcesView>,
    pub(super) multiplayer: Multiplayer,
    pub(super) lounge: super::multiplayer::Lounge,
    pub(super) updates: super::settings::update::State,
    pub(super) accounts: AccountPage,
    pub(super) java_settings: super::java_runtime::JavaSettings,
    pub(super) settings_tab: SettingsTab,
    pub(super) scope_tabs: crate::desktop::staging::TabViewport,
    pub(super) settings_nav: super::settings::SettingsNav,
    pub(super) settings_scroll: ScrollHandle,
    pub(super) game_settings: GameSettings,
    pub(super) game_save: Option<Task<()>>,
    pub(super) controls: ControlSettings,
    pub(super) game_launch: super::launch::GameLaunch,
    pub(super) home_create_focus: FocusHandle,
    pub(super) home_details_focus: FocusHandle,
    pub(super) appearance: AppearanceSettings,
    notice: Entity<NoticeBar>,
    pub(super) page_motion: Option<PageMotion>,
    #[cfg(feature = "dev-shell")]
    _token_watcher: Option<Task<()>>,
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
                (failed > 0).then(|| tr_format!("有 {failed} 项实例数据无法读取", failed = failed)),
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
        let (mut appearance, theme_error) = AppearanceSettings::new(window, cx);
        let (_, _, width, height) = safe_viewport(window);
        appearance.fit_density(width, height);

        appearance.apply_theme(window, cx);
        cx.on_app_quit(|view, _| {
            if let Err(error) = view.appearance.flush() {
                log::warn!("Could not save appearance: {error:#}");
            }

            let pending = view.game_save.take();
            let removals = std::mem::take(&mut view.detail.removing);
            async move {
                for task in removals.into_values() {
                    task.await;
                }

                if let Some(task) = pending {
                    task.await;
                }
            }
        })
        .detach();
        #[cfg(not(target_os = "android"))]
        {
            // Let a normal close finish the durable writes before GPUI starts
            // tearing down the window and timing out its quit observers.
            let owner = cx.weak_entity();
            window.on_window_should_close(cx, move |window, cx| {
                owner
                    .update(cx, |view, cx| view.can_close_window(window, cx))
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
            if !window.is_window_active() {
                view.reset_preview(cx);
            } else if view.route == Route::Settings && view.settings_tab == SettingsTab::Controls {
                view.open_settings_tab(window, cx);
            }
        })
        .detach();

        let stage_title = super::staging::StageTitle::default();
        let mut view = Self {
            #[cfg(target_os = "android")]
            keyboard_reveal: Default::default(),
            #[cfg(target_os = "android")]
            back: None,
            route: Route::Home,
            library,
            instance_list,
            instance_export: None,
            archive_exporting: false,
            pack_update: None,
            detail,
            close_after_save: false,
            appearance,
            page_focus,
            home_details_focus: cx.focus_handle(),
            repairing: Default::default(),
            overlay: None,
            icon_picker: None,
            home: super::home::Home::new(window, cx),
            downloads: Vec::new(),
            monitor: DownloadMonitor::new(cx),
            download_origin: Route::Instances,
            create_origin: Route::Instances,
            wizard: None,
            game_versions: VersionCatalog::default(),
            accounts,
            java_settings: super::java_runtime::JavaSettings::new(cx),
            settings_tab: SettingsTab::default(),
            scope_tabs: Default::default(),
            settings_nav: super::settings::SettingsNav::new(window, cx),
            settings_scroll: ScrollHandle::new(),
            game_settings: GameSettings::new(game_settings),
            game_save: None,
            controls: ControlSettings::new(window, cx),
            game_launch: super::launch::GameLaunch::default(),
            resources: ResourcesView::new(stage_title.clone(), window, cx),
            relay: Default::default(),
            stage_title,
            multiplayer: super::multiplayer::new(window, cx),
            lounge: Default::default(),
            updates: Default::default(),
            home_create_focus: cx.focus_handle(),
            notice: cx.new(NoticeBar::new),
            page_motion: None,
            #[cfg(feature = "dev-shell")]
            _token_watcher: dev::watch(window, cx),
        };
        cx.observe(&view.monitor, |shell, _, cx| {
            if shell.route == Route::Resources {
                shell.resources.update(cx, |view, cx| {
                    view.refresh_progress(&shell.downloads, cx);
                });
            }
        })
        .detach();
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
        let executor = cx.background_executor().clone();
        cx.background_executor()
            .spawn(async move {
                executor.timer(std::time::Duration::from_secs(2)).await;
                bamboo_ui_home::stage::purge_heap();
            })
            .detach();
        #[cfg(not(target_os = "android"))]
        cx.observe_window_visibility(window, |view, visibility, _, cx| {
            if !visibility.is_visible() {
                view.trim_memory(cx);
            }
        })
        .detach();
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
            cx.observe_window_visibility(window, |view, visibility, _, cx| {
                if !visibility.is_visible() {
                    view.reset_preview(cx);
                }
            })
            .detach();
            let memory = crate::android::memory_requests();
            cx.spawn(async move |view, cx| {
                while memory.recv().await.is_ok() {
                    if view.update(cx, |view, cx| view.trim_memory(cx)).is_err() {
                        break;
                    }
                }
            })
            .detach();
            let pending_back = crate::android::pending_back();
            cx.spawn_in(window, async move |view, cx| {
                while let Ok(input) = pending_back.recv().await {
                    if !cx
                        .update(|window, cx| Self::dispatch_back(&view, input, window, cx))
                        .unwrap_or(false)
                    {
                        break;
                    }
                }
            })
            .detach();
        }
        view
    }

    fn trim_memory(&self, cx: &mut Context<Self>) {
        bamboo_ui_assets::ModrinthIcon::clear(cx);
        #[cfg(target_os = "android")]
        crate::android::trim_atlas(cx);
        self.home.scene.read(cx).trim_memory(cx);
    }
}

#[cfg(test)]
#[path = "../../../test/ui/desktop/app_shell.rs"]
mod tests;
