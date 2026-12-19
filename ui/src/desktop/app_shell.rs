use std::time::{Duration, Instant};

use gpui_kit::base::{GlobalState, Popover, actions::Cancel};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, AnyElement, ClickEvent, Context, Edges, FocusHandle, InteractiveElement as _,
    IntoElement, ObjectFit, ParentElement as _, Pixels, Render, Role, ScrollDelta, ScrollEvent,
    ScrollHandle, ScrollSource, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Task, TouchPhase, Window, div, img, px,
};

use crate::design_system::{
    Button, ButtonVariant, IconName, Slide, StatusTone, inline_icon, loading_spinner, menu_open_up,
    motion_progress, palette, popup_entry, progress, scaled_bamboo_mark, scaled_icon, tokens::*,
};

#[cfg(target_os = "android")]
use super::settings::ThemePreference;
#[cfg(target_os = "android")]
use crate::design_system::Appearance;

use super::{
    accounts::{AccountPage, account_head},
    create::{VersionCatalog, Wizard},
    downloads::Download,
    home::News,
    instance_icons::IconPicker,
    instances::{InstanceDetail, InstanceList, export::InstanceExport},
    model::{ItemId, Library},
    multiplayer::Multiplayer,
    overlay::Overlay,
    pack_update::PackUpdatePage,
    page_scaffold::{PageMotion, WorkspaceLayout},
    resources::ResourceBrowser,
    settings::{
        SettingsTab, appearance::AppearanceSettings, controls::ControlSettings, game::GameSettings,
    },
    store,
    widgets::{column, muted, row},
};

pub(super) const SIDEBAR_CARD_HEIGHT: Pixels = px(52.);
const SIDEBAR_LAUNCH_HEIGHT: Pixels = px(64.);
pub(super) const SIDEBAR_SWITCH_WIDTH: Pixels = CONTROL_ANDROID_MIN_TARGET_DP;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum SidebarCard {
    Launch(ItemId),
    Download(ItemId),
    #[default]
    Account,
}

struct Notice {
    message: String,
    tone: StatusTone,
    shown_at: Instant,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Route {
    Home,
    Instances,
    ExportInstances,
    PackUpdate(ItemId),
    Detail(ItemId),
    Create,
    Resources,
    Multiplayer,
    Download(ItemId),
    Launch(ItemId),
    Settings,
    Accounts,
    Skins,
}

impl Route {
    const NAV: [(Self, &'static str, &'static str, IconName); 5] = [
        (Self::Home, "nav-home", "首页", IconName::House),
        (Self::Instances, "nav-instances", "实例", IconName::Package),
        (Self::Resources, "nav-resources", "资源", IconName::Search),
        (
            Self::Multiplayer,
            "nav-multiplayer",
            "多人联机",
            IconName::Server,
        ),
        (Self::Settings, "nav-settings", "设置", IconName::Settings),
    ];

    pub(super) fn title(self) -> &'static str {
        match self {
            Self::Home => tr!("首页"),
            Self::Instances => tr!("实例"),
            Self::ExportInstances => tr!("导出整合包"),
            Self::PackUpdate(_) => tr!("更新整合包"),
            Self::Detail(_) => tr!("实例详情"),
            Self::Create => tr!("新建实例"),
            Self::Resources => tr!("资源"),
            Self::Multiplayer => tr!("多人联机"),
            Self::Download(_) => tr!("下载"),
            Self::Launch(_) => tr!("游戏启动"),
            Self::Settings => tr!("设置"),
            Self::Accounts => tr!("账户管理"),
            Self::Skins => tr!("皮肤库"),
        }
    }

    fn is_main_page(self) -> bool {
        matches!(
            self,
            Self::Home
                | Self::Instances
                | Self::Resources
                | Self::Multiplayer
                | Self::Settings
                | Self::Accounts
        )
    }
}

pub(crate) struct AppShell {
    pub(super) route: Route,
    pub(super) library: Library,
    pub(super) instance_list: InstanceList,
    pub(super) instance_export: Option<InstanceExport>,
    pub(super) archive_exporting: bool,
    pub(super) pack_update: Option<PackUpdatePage>,
    pub(super) detail: InstanceDetail,
    pub(super) repairing: std::collections::HashSet<std::path::PathBuf>,
    pub(super) overlay: Option<Overlay>,
    pub(super) icon_picker: Option<IconPicker>,
    pub(super) news: News,
    pub(super) downloads: Vec<Download>,
    pub(super) download_origin: Route,
    pub(super) create_origin: Route,
    pub(super) wizard: Option<Wizard>,
    pub(super) game_versions: VersionCatalog,
    pub(super) resources: ResourceBrowser,
    pub(super) multiplayer: Multiplayer,
    pub(super) updates: super::settings::update::State,
    pub(super) accounts: AccountPage,
    pub(super) java_settings: super::java_runtime::JavaSettings,
    pub(super) settings_tab: SettingsTab,
    pub(super) settings_scroll: ScrollHandle,
    pub(super) game_settings: GameSettings,
    pub(super) controls: ControlSettings,
    pub(super) game_launch: super::launch::GameLaunch,
    pub(super) home_create_focus: FocusHandle,
    pub(super) home_details_focus: FocusHandle,
    pub(super) home_tile_pressed: Option<(ItemId, Instant)>,
    pub(super) home_selection_changed: Option<Instant>,
    pub(super) appearance: AppearanceSettings,
    notice: Option<Notice>,
    pub(super) page_motion: Option<PageMotion>,
    sidebar_card: SidebarCard,
    sidebar_primary: SidebarCard,
    sidebar_swipe: Option<Pixels>,
    sidebar_slide: Option<Slide>,
    sidebar_menu_open: bool,
    notice_timer: Option<Task<()>>,
    page_focus: FocusHandle,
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
        let accounts = AccountPage::new(&library.accounts, cx);
        let instance_list = InstanceList::new(&library.instances, window, cx);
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
            route: Route::Home,
            library,
            instance_list,
            instance_export: None,
            archive_exporting: false,
            pack_update: None,
            detail,
            appearance,
            page_focus,
            home_details_focus: cx.focus_handle(),
            repairing: Default::default(),
            overlay: None,
            icon_picker: None,
            news: News::Loading,
            downloads: Vec::new(),
            download_origin: Route::Instances,
            create_origin: Route::Instances,
            wizard: None,
            game_versions: VersionCatalog::default(),
            accounts,
            java_settings: super::java_runtime::JavaSettings::new(cx),
            settings_tab: SettingsTab::default(),
            settings_scroll: ScrollHandle::new(),
            game_settings: GameSettings::new(game_settings),
            controls: ControlSettings::new(window, cx),
            game_launch: super::launch::GameLaunch::default(),
            resources: ResourceBrowser::new(window, cx),
            multiplayer: Multiplayer::new(window, cx),
            updates: Default::default(),
            home_create_focus: cx.focus_handle(),
            home_tile_pressed: None,
            home_selection_changed: None,
            notice: None,
            page_motion: None,
            sidebar_card: SidebarCard::Account,
            sidebar_primary: SidebarCard::Account,
            sidebar_swipe: None,
            sidebar_slide: None,
            sidebar_menu_open: false,
            notice_timer: None,
        };
        view.load_news(cx);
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
                            view.handle_android_back(window, cx);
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
    }

    #[allow(dead_code)]
    pub(crate) fn handle_android_back(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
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
            || self.exit_instance_multi_select(cx)
        {
            return true;
        }

        let filters = match self.route {
            Route::Instances => Some(&mut self.instance_list.filters_expanded),
            Route::Resources => Some(&mut self.resources.filters_expanded),
            _ => None,
        };
        if filters.is_some_and(std::mem::take) {
            self.page_focus.focus(window, cx);
            cx.notify();
            return true;
        }

        match self.route {
            Route::Home => false,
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
            (from, to) if from.is_main_page() && to.is_main_page() => Some(PageMotion::MainPage),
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
            if self.route == Route::Skins {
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
        });
        self.notice_timer = Some(cx.spawn(async |view, cx| {
            cx.background_executor().timer(Duration::from_secs(3)).await;
            let _ = view.update(cx, |view, cx| {
                view.notice = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn sidebar(
        &mut self,
        safe: Edges<Pixels>,
        layout: WorkspaceLayout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let colors = palette(cx);
        let compact = layout.compact;
        let inset = if compact { SPACE_S2 } else { SPACE_S4 } * SIDEBAR_SCALE;

        let padding = if compact {
            DESKTOP_MAIN_PADDING
        } else {
            SHELL_SIDEBAR_PADDING
        };

        let sidebar = div()
            .id("app-navigation")
            .role(Role::Navigation)
            .aria_label(tr!("主导航"))
            .w(layout.sidebar)
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(SPACE_S2 * SIDEBAR_SCALE)
            .px(inset)
            .pl(inset + safe.left)
            .pt(padding)
            .pb(padding.max(safe.bottom))
            .when(!self.appearance.has_backdrop(), |sidebar| {
                sidebar.bg(colors.surface)
            })
            .border_r(STROKE_DIVIDER)
            .border_color(self.appearance.workspace_divider(cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .id("navigation-routes")
                    .when(compact, |routes| {
                        routes.flex_1().min_h_0().overflow_y_scroll()
                    })
                    .when(!compact, |routes| routes.flex_shrink_0())
                    .gap(if cfg!(target_os = "android") && !compact {
                        SPACE_S2 * SIDEBAR_SCALE
                    } else {
                        SPACE_S1 * SIDEBAR_SCALE
                    })
                    .children(self.navigation_buttons(compact, cx)),
            )
            .when(!compact, |sidebar| sidebar.child(div().flex_1()))
            .child(div().flex_shrink_0().h(STROKE_DIVIDER).bg(colors.border));

        if compact {
            let width = layout.sidebar - inset * 2. - safe.left - STROKE_DIVIDER;
            sidebar.child(self.sidebar_pager(width, window, cx))
        } else {
            self.sidebar_swipe = None;
            self.sidebar_slide = None;
            self.sidebar_menu_open = false;

            sidebar
                .children(self.download_tile(SIDEBAR_SCALE, cx))
                .children(self.launch_tile(SIDEBAR_SCALE, cx))
                .child(
                    div()
                        .flex_shrink_0()
                        .child(self.sidebar_account(false, false, window, cx)),
                )
        }
    }

    fn current_navigation(&self) -> Route {
        match self.route {
            Route::Detail(_)
            | Route::Create
            | Route::Launch(_)
            | Route::ExportInstances
            | Route::PackUpdate(_) => Route::Instances,
            route => route,
        }
    }

    fn navigation_buttons(&self, compact: bool, cx: &Context<Self>) -> [Button; Route::NAV.len()] {
        let current = self.current_navigation();
        let surface_opacity = self.appearance.workspace_surface_opacity();

        Route::NAV.map(|(route, id, label, glyph)| {
            Button::labeled_icon_scaled(id, tr!(label), glyph, SIDEBAR_SCALE)
                .tile()
                .full_width()
                .variant(ButtonVariant::Ghost)
                .selected_row(current == route)
                .padding(SPACE_S3, if compact { SPACE_S3 } else { SPACE_S1 })
                .surface_opacity(surface_opacity)
                .on_click(cx.listener(move |view, _, window, cx| {
                    if route == Route::Resources {
                        view.open_resources(window, cx);
                    } else {
                        view.navigate(route, window, cx);
                    }
                }))
        })
    }

    fn sidebar_account(
        &self,
        compact: bool,
        with_switch: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Button {
        let selected = self.library.selected_account();
        let (title, subtitle) = selected
            .map_or((tr!("账户管理"), tr!("未选择账户")), |account| {
                (account.name.as_str(), account.kind.label())
            });
        let portrait = selected.map(|account| {
            let size = if with_switch {
                SPACE_S6
            } else if compact {
                BUTTON_SMALL
            } else {
                SPACE_S6 + SPACE_S4
            };

            account_head(account, size * SIDEBAR_SCALE, window, cx)
        });
        let content = row()
            .w_full()
            .gap(SPACE_S2 * SIDEBAR_SCALE)
            .children(portrait)
            .children((selected.is_none() && !with_switch).then(|| {
                div()
                    .flex_shrink_0()
                    .text_color(palette(cx).accent)
                    .child(scaled_icon(IconName::UserRound, SIDEBAR_SCALE))
            }))
            .child(
                column()
                    .flex_1()
                    .gap(SPACE_S1 * SIDEBAR_SCALE / 2.)
                    .child(div().truncate().child(title.to_owned()))
                    .child(
                        TEXT_CAPTION
                            .apply_scaled(muted(subtitle, cx), SIDEBAR_SCALE)
                            .text_ellipsis(),
                    )
                    .when(with_switch, |labels| labels.pr(SIDEBAR_SWITCH_WIDTH)),
            )
            .when(!compact, |content| {
                content.child(scaled_icon(IconName::ChevronRight, SIDEBAR_SCALE))
            });

        Button::with_content(
            "manage-accounts",
            tr_format!(
                "账户管理，{account}",
                account = if selected.is_some() { title } else { subtitle }
            ),
            content,
        )
        .layout_scale(SIDEBAR_SCALE)
        .fill_height(SIDEBAR_CARD_HEIGHT / SIDEBAR_SCALE)
        .tile()
        .full_width()
        .variant(ButtonVariant::Outline)
        .selected(matches!(self.route, Route::Accounts | Route::Skins))
        .on_click(cx.listener(|view, _, window, cx| view.navigate(Route::Accounts, window, cx)))
    }

    fn sidebar_pager(
        &mut self,
        width: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mut launches: Vec<_> = self
            .game_launch
            .preparing_ids()
            .filter(|&id| self.library.instance(id).is_some())
            .collect();
        launches.sort_unstable();
        let mut downloads: Vec<_> = self.downloads.iter().rev().collect();
        downloads.sort_by_key(|job| job.sidebar_priority());
        let cards: Vec<_> = launches
            .into_iter()
            .map(SidebarCard::Launch)
            .chain(downloads.iter().map(|job| SidebarCard::Download(job.id)))
            .chain([SidebarCard::Account])
            .collect();

        if self.sidebar_primary != cards[0] || !cards.contains(&self.sidebar_card) {
            self.sidebar_primary = cards[0];
            self.sidebar_card = cards[0];
            self.sidebar_swipe = None;
            self.sidebar_slide = None;
        }

        let with_switch = cards.len() > 1;
        if !with_switch {
            self.sidebar_menu_open = false;
        }

        let index = cards
            .iter()
            .position(|card| *card == self.sidebar_card)
            .unwrap_or(0);
        let previous = index.checked_sub(1).map(|index| cards[index]);
        let next = cards.get(index + 1).copied();
        let card: Option<AnyElement> = match self.sidebar_card {
            SidebarCard::Launch(id) => self.launch_card(id, SIDEBAR_SCALE, true, cx).map(|card| {
                card.fill_height(SIDEBAR_LAUNCH_HEIGHT / SIDEBAR_SCALE)
                    .into_any_element()
            }),
            SidebarCard::Download(id) => downloads.iter().find(|job| job.id == id).map(|job| {
                self.download_card(job, SIDEBAR_SCALE, true, cx)
                    .into_any_element()
            }),
            SidebarCard::Account => Some(
                self.sidebar_account(true, with_switch, window, cx)
                    .into_any_element(),
            ),
        };

        let mut offset = Pixels::ZERO;

        if let Some(slide) = self.sidebar_slide {
            if let Some(current) = slide.sample(Instant::now()).filter(|_| !cx.reduce_motion()) {
                offset = current;
                window.request_animation_frame();
            } else {
                self.sidebar_slide = None;
            }
        }

        div()
            .id("sidebar-card-pager")
            .relative()
            .flex_shrink_0()
            .child(
                div()
                    .overflow_hidden()
                    .child(div().relative().left(offset).children(card)),
            )
            .when(with_switch, |pager| {
                pager
                    .on_scroll(cx.listener(move |view, event: &ScrollEvent, _, cx| {
                        if event.source != ScrollSource::Touch {
                            return;
                        }

                        let ScrollDelta::Pixels(delta) = event.delta else {
                            return;
                        };

                        match event.touch_phase {
                            TouchPhase::Started => {
                                view.sidebar_swipe = (delta.x != Pixels::ZERO).then_some(delta.x);
                            }
                            TouchPhase::Moved | TouchPhase::Ended => {
                                view.sidebar_swipe =
                                    view.sidebar_swipe.map(|total| total + delta.x);
                            }
                            TouchPhase::Cancelled => view.sidebar_swipe = None,
                        }

                        if let Some(total) = view.sidebar_swipe
                            && (total >= SPACE_S6 || total <= -SPACE_S6)
                        {
                            if let Some(card) = if total < Pixels::ZERO { next } else { previous } {
                                view.select_sidebar_card(card, total < Pixels::ZERO, cx);
                            }

                            view.sidebar_swipe = None;
                        }

                        if event.touch_phase == TouchPhase::Ended {
                            view.sidebar_swipe = None;
                        }
                    }))
                    .child(self.sidebar_menu(cards, index, width, window, cx))
            })
    }

    fn select_sidebar_card(&mut self, card: SidebarCard, forward: bool, cx: &mut Context<Self>) {
        if self.sidebar_card != card {
            self.sidebar_card = card;
            self.sidebar_slide = (!cx.reduce_motion()).then(|| {
                let offset = if forward { SPACE_S6 } else { -SPACE_S6 };
                Slide::start(self.sidebar_slide, offset, Instant::now())
            });
        }

        self.sidebar_menu_open = false;
        cx.notify();
    }

    fn sidebar_menu(
        &self,
        cards: Vec<SidebarCard>,
        index: usize,
        width: Pixels,
        window: &Window,
        cx: &Context<Self>,
    ) -> Popover {
        let label = tr!("切换侧栏卡片");
        let colors = palette(cx);
        let height = window.viewport_size().height / 2.;
        let target = CONTROL_ANDROID_MIN_TARGET_DP / SIDEBAR_SCALE;
        let shell = cx.weak_entity();
        let trigger = cx.listener(|view, event: &ClickEvent, _, cx| {
            // Pointer presses are handled by Popover. A click handler also
            // exposes activation to assistive technology.
            if matches!(event, ClickEvent::Keyboard(_)) && !view.sidebar_menu_open {
                view.sidebar_menu_open = true;
                cx.notify();
            }
        });

        Popover::new("sidebar-card-menu")
            .absolute()
            .top(STROKE_DIVIDER)
            .right(STROKE_DIVIDER)
            .anchor(Anchor::BottomRight)
            .offset(SPACE_S1)
            .open(self.sidebar_menu_open)
            .on_open_change(cx.listener(|view, open: &bool, _, cx| {
                view.sidebar_menu_open = *open;
                cx.notify();
            }))
            .trigger_with(move |open, _, _| {
                Button::with_content(
                    "sidebar-card-switch",
                    label,
                    div()
                        .absolute()
                        .top(SPACE_S1)
                        .right(SPACE_S1)
                        .size(ICON_MEDIUM * SIDEBAR_SCALE + SPACE_S2)
                        .flex()
                        .items_center()
                        .justify_center()
                        .when(open, |face| face.bg(colors.surface_selected))
                        .child(scaled_icon(IconName::Layers2, SIDEBAR_SCALE)),
                )
                .tile()
                .min_width(target)
                .fill_height(target)
                .layout_scale(SIDEBAR_SCALE)
                .variant(ButtonVariant::AccentGhost)
                .on_click(trigger)
                .into_any_element()
            })
            .content(move |_, _, cx| {
                let popup = cx.weak_entity();
                let rows = shell.upgrade().map(|view| {
                    let view = view.read(cx);

                    cards
                        .into_iter()
                        .enumerate()
                        .filter_map(|(position, card)| {
                            let (id, title, detail) = view.sidebar_card_summary(card)?;
                            let shell = shell.clone();
                            let popup = popup.clone();
                            let selected = position == index;
                            let content = row()
                                .w_full()
                                .child(
                                    column()
                                        .flex_1()
                                        .gap_0()
                                        .child(
                                            TEXT_LABEL.apply_scaled(
                                                div()
                                                    .text_ellipsis()
                                                    .whitespace_nowrap()
                                                    .child(title.clone()),
                                                SIDEBAR_SCALE,
                                            ),
                                        )
                                        .child(
                                            TEXT_CAPTION.apply_scaled(
                                                muted(detail.clone(), cx)
                                                    .text_ellipsis()
                                                    .whitespace_nowrap(),
                                                SIDEBAR_SCALE,
                                            ),
                                        ),
                                )
                                .when(selected, |row| {
                                    row.child(
                                        div()
                                            .flex_shrink_0()
                                            .text_color(colors.accent)
                                            .child(scaled_icon(IconName::Check, SIDEBAR_SCALE)),
                                    )
                                });

                            Some(
                                Button::with_content(id, format!("{title} - {detail}"), content)
                                    .tile()
                                    .fill_height(target)
                                    .layout_scale(SIDEBAR_SCALE)
                                    .selected_row(selected)
                                    .full_width()
                                    .variant(ButtonVariant::Ghost)
                                    .on_click(move |_, window, cx| {
                                        let _ = shell.update(cx, |view, cx| {
                                            view.select_sidebar_card(card, position > index, cx)
                                        });
                                        let _ =
                                            popup.update(cx, |state, cx| state.dismiss(window, cx));
                                    }),
                            )
                        })
                        .collect::<Vec<_>>()
                });
                let menu = div()
                    .id("sidebar-card-options")
                    .w(width - STROKE_DIVIDER)
                    .max_h(height)
                    .overflow_y_scroll()
                    .bg(colors.surface)
                    .border(STROKE_CONTROL)
                    .border_color(colors.border_control)
                    .children(rows.into_iter().flatten());

                menu_open_up("sidebar-card-menu-motion", menu)
            })
    }

    fn sidebar_card_summary(
        &self,
        card: SidebarCard,
    ) -> Option<((&'static str, ItemId), String, String)> {
        match card {
            SidebarCard::Launch(id) => Some((
                ("sidebar-option-launch", id),
                self.library.instance(id)?.name.clone(),
                self.game_launch.status(id)?.0.to_owned(),
            )),
            SidebarCard::Download(id) => {
                let job = self.downloads.iter().find(|job| job.id == id)?;
                let (title, detail) = job.sidebar_summary();
                Some((("sidebar-option-download", id), title.to_owned(), detail))
            }
            SidebarCard::Account => Some((
                ("sidebar-option-account", 0),
                tr!("账户管理").to_owned(),
                self.library
                    .selected_account()
                    .map_or(tr!("未选择账户"), |account| account.name.as_str())
                    .to_owned(),
            )),
        }
    }

    #[cfg(not(target_os = "android"))]
    fn topbar_controls(&self, window: &Window, _cx: &Context<Self>) -> [Button; 3] {
        let fullscreen = window.is_fullscreen();
        let (screen_label, screen_icon) = if fullscreen {
            (tr!("退出全屏"), IconName::Minimize)
        } else {
            (tr!("全屏"), IconName::Maximize)
        };

        [
            Button::topbar_icon("window-minimize", tr!("最小化"), IconName::Minus)
                .on_click(|_, window, _| window.minimize_window()),
            Button::topbar_icon("window-fullscreen", screen_label, screen_icon)
                .on_click(|_, window, _| window.toggle_fullscreen()),
            Button::topbar_icon("window-close", tr!("关闭"), IconName::Close)
                .on_click(|_, window, _| window.remove_window()),
        ]
    }

    #[cfg(target_os = "android")]
    fn topbar_controls(&self, _window: &Window, cx: &Context<Self>) -> [Button; 2] {
        let (next_theme, theme_label, glyph) = match Appearance::current(cx) {
            Appearance::Dark => (ThemePreference::Light, tr!("切换至浅色主题"), IconName::Sun),
            Appearance::Light => (ThemePreference::Dark, tr!("切换至深色主题"), IconName::Moon),
        };

        [
            self.layout_button(cx),
            Button::topbar_icon("toggle-theme", theme_label, glyph).on_click(
                cx.listener(move |view, _, window, cx| view.set_theme(next_theme, window, cx)),
            ),
        ]
    }

    fn topbar(
        &self,
        window: &Window,
        safe: Edges<Pixels>,
        back: Option<(Button, SharedString)>,
        show_filters: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let colors = palette(cx);
        let clear_filters = match self.route {
            Route::Instances => self.instance_list.filters_active(cx),
            Route::Resources if !self.resources.showing_detail() => {
                self.resources.filters_active(cx)
            }
            _ => false,
        };

        row()
            .id("app-topbar")
            .justify_between()
            .flex_shrink_0()
            .min_h(SHELL_TOPBAR_HEIGHT + safe.top)
            .pl(SHELL_TOPBAR_PADDING + safe.left)
            .pr(SHELL_TOPBAR_PADDING + safe.right)
            .pt(safe.top)
            .when(!self.appearance.has_backdrop(), |bar| {
                bar.bg(colors.surface)
            })
            .border_b(STROKE_DIVIDER)
            .border_color(self.appearance.workspace_divider(cx))
            .child(if let Some((button, title)) = back {
                row()
                    .min_w_0()
                    .gap(SPACE_S2 * SHELL_SCALE)
                    .child(div().flex_shrink_0().child(button))
                    .child(
                        div()
                            .flex()
                            .flex_shrink_0()
                            .text_color(colors.text_muted)
                            .child(inline_icon(IconName::ChevronRight)),
                    )
                    .child(
                        TEXT_H3.apply(
                            div()
                                .id("page-title")
                                .role(Role::Heading)
                                .aria_level(1)
                                .min_w_0()
                                .truncate()
                                .child(title),
                        ),
                    )
            } else {
                row()
                    .min_w_0()
                    .gap(SPACE_S3 * SHELL_SCALE)
                    .child(scaled_bamboo_mark(cx, SHELL_SCALE))
                    .child(TEXT_H3.apply_scaled(
                        div().min_w_0().truncate().child("Bamboo Launcher"),
                        SHELL_SCALE,
                    ))
            })
            .child(
                row()
                    .flex_shrink_0()
                    .gap(SPACE_S2 * SHELL_SCALE)
                    .when(cfg!(target_os = "android"), |actions| actions.gap_0())
                    .children(show_filters.then(|| {
                        let instances = self.route == Route::Instances;
                        let expanded = if instances {
                            self.instance_list.filters_expanded
                        } else {
                            self.resources.filters_expanded
                        };

                        let label = if expanded {
                            tr!("收起筛选")
                        } else {
                            tr!("展开筛选")
                        };

                        Button::topbar_icon(
                            if instances {
                                "instance-filter-disclosure"
                            } else {
                                "resource-filter-disclosure"
                            },
                            label,
                            IconName::Funnel,
                        )
                        .selected(expanded)
                        .on_click(cx.listener(move |view, _, _, cx| {
                            if instances {
                                view.instance_list.filters_expanded = !expanded;
                            } else {
                                view.resources.filters_expanded = !expanded;
                            }

                            cx.notify();
                        }))
                    }))
                    .children(clear_filters.then(|| {
                        Button::topbar_icon(
                            "clear-page-filters",
                            tr!("清除筛选"),
                            IconName::FunnelX,
                        )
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
                    .children(self.topbar_controls(window, cx)),
            )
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

        let backdrop = self.appearance.backdrop();
        let colors = palette(cx);
        #[cfg(target_os = "android")]
        let (safe, topbar_safe) = {
            let enabled = self.can_handle_android_back(cx);
            crate::android::set_can_handle_back(cx, enabled);
            crate::android_insets::logical(window)
        };
        #[cfg(not(target_os = "android"))]
        let (safe, topbar_safe) = (Edges::default(), Edges::default());
        let viewport_size = window.viewport_size();
        let safe_height = viewport_size.height - safe.top - safe.bottom;
        let layout = WorkspaceLayout::new(
            viewport_size.width,
            safe_height,
            safe.left,
            safe.right,
            cfg!(target_os = "android"),
        );
        let compact_header = layout.compact;
        let workspace_width = layout.width;
        self.resources
            .adapt_panes(layout.single_pane_resources(self.appearance.ui_scale()));
        let show_filters = match self.route {
            Route::Instances => {
                compact_header
                    && (!cfg!(target_os = "android")
                        || workspace_width < px(560.) * self.appearance.ui_scale())
            }
            Route::Resources => {
                cfg!(target_os = "android")
                    && !self.resources.showing_detail()
                    && (safe_height < COMPACT_RESOURCES_HEIGHT
                        || workspace_width
                            < RESOURCE_FILTER_MIN_COLUMN_WIDTH * 4.
                                + SPACE_S4 * 3.
                                + DESKTOP_MAIN_PADDING * 2.)
            }
            _ => false,
        };
        // An expanded filter strip that became inline must not consume Back.
        if !show_filters {
            match self.route {
                Route::Instances => self.instance_list.filters_expanded = false,
                Route::Resources => self.resources.filters_expanded = false,
                _ => {}
            }
        }

        let mut page = match self.route {
            Route::Home => self.home_page(window, workspace_width, cx),
            Route::Instances => {
                self.instances_page(workspace_width, compact_header, show_filters, cx)
            }
            Route::ExportInstances => self.instance_export_page(cx),
            Route::PackUpdate(id) => self.pack_update_page(id, cx),
            Route::Detail(id) => self.instance_detail(id, layout, safe_height, cx),
            Route::Create => self.create_page(window, compact_header, cx),
            Route::Resources => {
                self.resources_page(workspace_width, show_filters, compact_header, window, cx)
            }
            Route::Multiplayer => self.multiplayer_page(cx),
            Route::Download(id) => self.download_page(id, cx),
            Route::Launch(id) => self.launch_page(id, cx),
            Route::Settings => self.settings_page(workspace_width, cx),
            Route::Skins => self.skins_page(layout, safe_height, cx),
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
            page = page.large_title(!compact_header);
        }

        let back = page.take_topbar_back();
        let activities = page.take_activities();
        let page = page.in_workspace(
            layout,
            self.page_motion,
            self.appearance.has_backdrop(),
            safe.bottom,
        );
        let shell = div()
            .id("app-shell")
            .tab_group()
            .track_focus(&self.page_focus)
            .size_full()
            .when(!cfg!(target_os = "android"), |shell| {
                shell.min_w(DESKTOP_MIN_CLIENT.width)
            })
            .flex()
            .flex_col()
            .relative()
            .bg(colors.canvas)
            .text_color(colors.text)
            .children(backdrop.map(|(image, opacity)| {
                div().absolute().inset_0().overflow_hidden().child(
                    img(image)
                        .size_full()
                        .object_fit(ObjectFit::Cover)
                        .opacity(opacity),
                )
            }))
            .child(self.topbar(window, topbar_safe, back, show_filters, cx))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(self.sidebar(safe, layout, window, cx))
                    .child(
                        TEXT_BODY.apply(
                            div()
                                .id("workspace")
                                .role(Role::Main)
                                .flex_1()
                                .min_w_0()
                                .min_h_0()
                                .pr(safe.right)
                                .child(page),
                        ),
                    ),
            )
            .when(!activities.is_empty() || self.notice.is_some(), |shell| {
                let panel = || {
                    TEXT_BODY.apply(
                        div()
                            .block_mouse_except_scroll()
                            .max_w(DESKTOP_INSPECTOR_WIDTH)
                            .bg(colors.surface_raised)
                            .border(STROKE_DIVIDER)
                            .border_color(colors.border)
                            .shadow(vec![popover_shadow(colors.shadow)]),
                    )
                };

                shell.child(
                    column()
                        .absolute()
                        .bottom(SPACE_S12 + SPACE_S6 + safe.bottom)
                        .right(DESKTOP_MAIN_PADDING + safe.right)
                        .items_end()
                        .gap(SPACE_S2)
                        .children(self.notice.as_ref().map(|notice| {
                            let now = Instant::now();
                            let tone = notice.tone.color(colors);

                            panel()
                                .px(SPACE_S3)
                                .py(SPACE_S2)
                                .when(
                                    !cx.reduce_motion()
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
                                                .text_color(tone)
                                                .child(scaled_icon(
                                                    notice.tone.marker().unwrap_or(IconName::Info),
                                                    1.,
                                                )),
                                        )
                                        .child(div().min_w_0().child(notice.message.clone())),
                                )
                        }))
                        .children(activities.into_iter().map(|activity| {
                            panel()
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
            .child(TEXT_BODY.apply_scaled(shell, SHELL_SCALE));
        let viewport = div()
            .size_full()
            .child(viewport)
            .children(self.tool_dialog(window, cx))
            .children(self.overlay_view(window, cx))
            .children(self.loader_dialog(window, cx))
            .children(self.instance_icon_dialog(window, cx))
            .children(self.account_dialog(window, cx));
        #[cfg(not(target_os = "android"))]
        let viewport = viewport.children(self.java_dialog(window, cx));

        viewport.children(self.appearance_dialog(window, cx))
    }
}
