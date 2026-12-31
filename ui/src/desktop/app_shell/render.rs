use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Edges, Entity, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, Pixels, Render, Role, StatefulInteractiveElement as _, StyleRefinement,
    Styled as _, StyledImage as _, Window, div, img, point, px,
};

#[cfg(any(windows, target_os = "linux"))]
use crate::design_system::loading_spinner;
use crate::design_system::{palette, sheet_corners, tokens::*};

use super::notice::{NoticeBar, Placement};
use super::{AppShell, PageMotion, Route, home_indicator, safe_insets};
use crate::desktop::{
    downloads::DownloadMonitor,
    home::Wings,
    page_scaffold::{PageExposure, PageScaffold, PageTransition, WorkspaceLayout},
    resources::ResourcesView,
};

// GPUI marks ancestors of a dirty view for repaint. Keep the transient layer
// beside the cached shell, so its animation frames cannot invalidate the shell.
struct LauncherWindow {
    shell: Entity<AppShell>,
    monitor: Entity<DownloadMonitor>,
    resources: Entity<ResourcesView>,
    notice: Entity<NoticeBar>,
}

impl AppShell {
    pub(crate) fn mount(shell: Entity<Self>, cx: &mut App) -> Entity<impl Render + use<>> {
        let notice = shell.read(cx).notice.clone();
        let monitor = shell.read(cx).monitor.clone();
        let resources = shell.read(cx).resources.clone();
        notice.update(cx, |_, cx| {
            cx.observe(&shell, |_, _, cx| cx.notify()).detach();
        });
        cx.new(|_| LauncherWindow {
            shell,
            monitor,
            resources,
            notice,
        })
    }
}

impl Render for LauncherWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Kit restores the theme rem each frame. A cached shell can skip its render
        // while the resource skeleton or a download still lays out independently.
        let shell = self.shell.read(cx);
        window.set_rem_size(px(16.) * shell.appearance.ui_scale());

        // Prepaint the shell first. The page and notice use this frame's insets and lift.
        let layer = StyleRefinement::default().absolute().inset_0().size_full();
        let root = div().relative().size_full();
        // Drops must also reach the shell over detached pages.
        #[cfg(not(target_os = "android"))]
        let root = root.on_drop(cx.listener(
            |root, files: &gpui_kit::ExternalPaths, window, cx| {
                root.shell.update(cx, |shell, cx| {
                    #[cfg(any(windows, target_os = "linux"))]
                    if shell.installing_launcher() {
                        return;
                    }
                    shell.receive_files(files.paths().to_vec(), window, cx);
                });
            },
        ));
        root.when(shell.route == Route::Resources, |root| {
            root.on_key_down(cx.listener(|root, key, window, cx| {
                root.resources
                    .update(cx, |view, cx| view.resource_keys(key, window, cx));
            }))
        })
        .child(self.shell.clone().cached(layer.clone()))
        .child(self.resources.clone().cached(layer.clone()))
        .child(self.monitor.clone().cached(layer.clone()))
        .child(self.notice.clone().cached(layer))
    }
}

/// The shell and camera share one safe rectangle. Overlapping insets only count once.
pub(super) fn workspace_insets(safe: Edges<Pixels>, bar: Edges<Pixels>) -> Edges<Pixels> {
    Edges {
        left: safe.left.max(bar.left),
        right: safe.right.max(bar.right),
        top: safe.top.max(bar.top),
        bottom: safe.bottom,
    }
}

/// The sheet keeps a margin on each side that no system inset already covers.
pub(super) fn sheet_insets(
    safe: Edges<Pixels>,
    sidebar: Pixels,
    top: Pixels,
    gap: Pixels,
) -> Edges<Pixels> {
    Edges {
        left: safe.left + sidebar.max(gap),
        right: safe.right.max(gap),
        top: safe.top + top,
        bottom: (safe.bottom + home_indicator(safe.bottom)).max(gap),
    }
}

/// Pages lay out inside the sheet, whose origin is their own.
pub(in crate::desktop) fn safe_viewport(window: &Window) -> (f32, f32, f32, f32) {
    let size = page_viewport(window);

    (0., 0., size.width.into(), size.height.into())
}

impl Render for AppShell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The sidebar, the sheet, pages and text all measure with this frame's scale.
        let (safe, topbar_safe) = safe_insets(window);
        let system = workspace_insets(safe, topbar_safe);
        let client = client_viewport(window);
        let window_size = page_size(client, system);
        let (window_width, window_height) =
            (f32::from(window_size.width), f32::from(window_size.height));
        let was_compact = self.appearance.compact;
        self.appearance.fit_density(window_width, window_height);
        let sidebar = self.measure_sidebar(window_width, window_height, window, cx);
        let scale = self.appearance.ui_scale();
        let strip = self.window_strip(window, cx);
        let gap = if compact_layout(window_width / scale, window_height / scale) {
            METRIC_SHEET_GAP_COMPACT
        } else {
            METRIC_SHEET_GAP
        };
        let top = if strip.is_some() {
            METRIC_WINDOW_STRIP
        } else {
            gap
        };
        let frame = sheet_insets(system, px(sidebar.width), top, gap);
        set_page_frame(frame);
        let sheet = page_viewport(window);
        let (safe_width, safe_height) = (sheet.width, sheet.height);
        self.appearance
            .fit_page(safe_width.into(), safe_height.into());
        let compact = self.appearance.compact;
        if was_compact && !compact {
            // The wide toolbar owns the same query and choices without the overlaid controls.
            self.instance_list.filters_open = false;
            self.instance_list.search_open = false;
        }
        // Compact toolbars and the empty library omit their title entirely.
        if (self.route == Route::Instances && (compact || self.library.instances.is_empty()))
            || (self.route == Route::Multiplayer && compact)
        {
            self.stage_title.reset();
        }
        // A resize can change density after the window restored the previous scale.
        window.set_rem_size(px(16.) * scale);

        #[cfg(any(windows, target_os = "linux"))]
        if self.installing_launcher() {
            self.resources.update(cx, |view, _| view.frame = None);
            self.notice.update(cx, |bar, _| bar.placement = None);
            self.monitor.update(cx, |monitor, _| {
                monitor.page = None;
                monitor.sidebar = None;
            });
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

        self.prepare_relay([safe_width.into(), safe_height.into(), scale], window, cx);
        let scenery = self.update_stage(window, cx);
        let staged = scenery.is_some();

        let backdrop = self.appearance.backdrop().filter(|_| !staged);
        let colors = palette(cx);
        #[cfg(target_os = "android")]
        {
            let enabled = self.can_handle_android_back(cx);
            crate::android::set_can_handle_back(cx, enabled);
        }
        #[cfg(target_os = "android")]
        let preview = self.preview(window, cx);
        #[cfg(target_os = "android")]
        let shift = preview.page;
        #[cfg(not(target_os = "android"))]
        let shift = Pixels::ZERO;
        let layout = WorkspaceLayout::new(
            safe_width,
            safe_height,
            px(0.),
            px(0.),
            self.appearance.ui_scale(),
        );
        let chrome = bamboo_ui_home::layout::Layout::new(
            layout.width.into(),
            safe_height.into(),
            self.appearance.ui_scale(),
        );
        let gutter = px(chrome.inset / self.appearance.ui_scale());
        let wings = scenery.map_or_else(
            || Wings::new(chrome.width, chrome.scale),
            |scenery| scenery.wings,
        );

        if self.route == Route::Accounts {
            self.sync_character(window, cx);
        }

        // Keep a single route clock above the different page layouts. In-page
        // changes only animate the body below its fixed toolbar.
        let (route_motion, motion) = match self.page_motion {
            Some(body @ (PageMotion::Tab { .. } | PageMotion::Body { .. })) => (None, Some(body)),
            route => (route, None),
        };
        let transition = PageTransition::route(self.route, route_motion, window, cx);
        let night = self.appearance.night(window);
        self.home.update_lighting(night, window, cx);
        let departing = self.departing_scene();
        let scene = scenery.map(|scenery| self.page_scene(scenery, chrome, window, cx));
        self.advance_relay(scenery.map(|s| s.wings), window, cx);
        let scene = scene.map(|scene| {
            if self.route == Route::Resources {
                scene.opacity(self.relay.exposure(Route::Resources).scene)
            } else {
                scene
            }
        });
        let retiring = self.retiring_pages(layout, chrome, wings, safe_height, window, cx);

        // Only pages with scaffold content need a gutter and workspace motion.
        let mut activities = Vec::new();
        let gutter = (!staged && !matches!(self.route, Route::Instances | Route::Detail(_)))
            .then_some(gutter);
        let backed = staged || self.appearance.has_backdrop();
        let mut workspace = |mut page: PageScaffold| {
            if let Some(gutter) = gutter {
                page = page.gutter(gutter);
            }
            activities = page.take_activities();
            page.in_workspace(layout, motion, backed, px(0.))
        };
        let page = match self.route {
            Route::Home => None,
            Route::Instances => {
                Some(workspace(self.instances_page(safe_height, window, cx)).into_any_element())
            }
            Route::ExportInstances => {
                Some(workspace(self.instance_export_page(cx)).into_any_element())
            }
            Route::PackUpdate(id) => {
                Some(workspace(self.pack_update_page(id, cx)).into_any_element())
            }
            Route::Detail(id) => {
                let detail = self.detail_layout(chrome);
                let panel = workspace(self.instance_panel(id, detail, window, cx));
                Some(
                    self.instance_stage(id, detail, panel, window, cx)
                        .into_any_element(),
                )
            }
            Route::Create => {
                Some(workspace(self.create_page(window, chrome, cx)).into_any_element())
            }
            Route::Download(_) => None,
            Route::Launch(id) if staged => {
                Some(self.launch_stage(id, chrome, window, cx).into_any_element())
            }
            Route::Launch(id) => {
                Some(workspace(self.missing_launch_page(id, cx)).into_any_element())
            }
            Route::Multiplayer => Some(
                self.multiplayer_stage(wings, chrome, window, cx)
                    .into_any_element(),
            ),
            Route::Accounts => Some(self.accounts_stage(chrome, window, cx).into_any_element()),
            Route::Resources => None,
            Route::Settings => {
                if compact {
                    activities.extend(self.settings_activity());
                }
                Some(self.settings_stage(chrome, window, cx).into_any_element())
            }
        };
        let home = (self.route == Route::Home).then(|| self.home_page(transition, window, cx));
        let header = page
            .is_some()
            .then(|| div().flex_none().h(px(chrome.header)));

        let canvas = self.tide_canvas(cx);
        let shell_color = mix_color(canvas, self.home.shell_color(), sidebar.exposure(scale));
        let show_sidebar = sidebar.width > 0.;
        let live_bar =
            (show_sidebar && self.downloads.iter().any(|job| job.in_progress())).then_some(sidebar);
        let sidebar = (show_sidebar && live_bar.is_none())
            .then(|| self.sidebar(sidebar, window_height, window, cx));
        let content = if staged && !matches!(self.route, Route::Launch(_)) {
            self.island_content()
        } else {
            1.
        };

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

        let notice_padding = if compact {
            COMPACT_PAGE_PADDING
        } else {
            REGULAR_PAGE_PADDING
        };
        // Keep retries reachable at large UI scales, including the raised footer
        // of the instance panel over the landscape.
        let mut notice_bottom = SPACE_S12 + SPACE_S6;
        if !compact && matches!(self.route, Route::Detail(_)) {
            if staged {
                notice_bottom += px(crate::desktop::staging::BOTTOM);
            }
            notice_bottom *= self.appearance.ui_scale();
        }

        let hidden = self.relay.controls_hidden();
        let has_retiring = !retiring.is_empty();
        let shell = div().id("app-shell").when(hidden || has_retiring, |shell| {
            shell.capture_key_down(move |key, window, cx| {
                // Keep focus out of the retiring tree. Escape can always leave the page.
                let name = key.keystroke.key.as_str();
                if name == "tab" || hidden && matches!(name, "enter" | "space" | "/") {
                    window.prevent_default();
                    cx.stop_propagation();
                }
            })
        });
        let shell = shell.when(self.route == Route::Settings, |el| {
            el.capture_key_down(cx.listener(Self::settings_keys))
        });
        let shell = shell
            .tab_group()
            .track_focus(&self.page_focus)
            .size_full()
            .min_w_0()
            .min_h_0()
            .relative()
            .bg(shell_color)
            .text_color(colors.text)
            .when(home.is_some(), |el| {
                el.on_key_down(cx.listener(Self::home_keys))
            })
            .when(
                self.has_instance_multi_select()
                    || (compact
                        && self.route == Route::Instances
                        && (self.instance_list.filters_open
                            || self.instance_list.search_open
                            || !self.instance_list.query.read(cx).value().is_empty()))
                    || matches!(
                        self.route,
                        Route::Create | Route::Detail(_) | Route::Accounts
                    ),
                |el| el.on_key_down(cx.listener(Self::page_back_key)),
            )
            .when(self.route == Route::Instances, |el| {
                el.on_key_down(cx.listener(Self::instance_keys))
            })
            .children(strip)
            .children(sidebar.map(|sidebar| {
                div()
                    .absolute()
                    .left(system.left)
                    .top(system.top)
                    .child(sidebar)
            }));
        let dialogs_open = dialogs.iter().any(Option::is_some);
        #[cfg(target_os = "android")]
        let lift = if dialogs_open {
            self.keyboard_reveal = Default::default();
            px(0.)
        } else {
            self.keyboard_reveal.offset(window, cx)
        };
        #[cfg(not(target_os = "android"))]
        let lift = px(0.);
        let sheet = div()
            .id("sheet")
            .absolute()
            .left(frame.left)
            .top(frame.top - lift)
            .w(sheet.width)
            .h(sheet.height)
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(canvas)
            .children(backdrop.map(|(image, opacity)| {
                div().absolute().inset_0().overflow_hidden().child(
                    img(image)
                        .size_full()
                        .object_fit(ObjectFit::Cover)
                        .opacity(opacity),
                )
            }))
            .children(home)
            .children(departing)
            .children(retiring)
            .children(scene)
            .children(header)
            .when_some(page, |sheet, page| {
                sheet.child(workspace_body(
                    Self::workspace_id(self.route),
                    shift,
                    transition,
                    self.surfacing() * content,
                    (compact || content > 0.).then_some(page),
                ))
            })
            .when(hidden, |sheet| {
                sheet.child(div().absolute().inset_0().occlude())
            })
            .when(
                !matches!(self.route, Route::Download(_) | Route::Resources),
                |sheet| sheet.child(sheet_corners(RADIUS_PANEL, shell_color)),
            );
        let shell = shell.child(sheet);

        // Each page owns its scrolling. A tiled window can be smaller than its requested size.
        let viewport = div()
            .id("app-viewport")
            .size_full()
            .min_w_0()
            .min_h_0()
            .child(TEXT_BODY.apply(shell));
        let viewport = div()
            .size_full()
            .child(viewport)
            .children(dialogs.into_iter().flatten());

        let workspace = Workspace {
            shift,
            origin: point(frame.left, frame.top - lift),
            size: gpui_kit::size(safe_width, safe_height),
            chrome,
            transition,
            opacity: self.surfacing() * content,
            shell_color,
            layout,
            motion,
            backed,
            gutter,
        };
        if self.route == Route::Resources {
            let exposure = self.relay.exposure(Route::Resources);
            let frame = (compact || content > 0.).then_some((workspace, wings, exposure));
            self.resources.update(cx, |view, cx| {
                // A theme transition can repaint the sheet corners without moving the page.
                let placement = |(frame, _, exposure): (Workspace, Wings, PageExposure)| {
                    (
                        frame.origin,
                        frame.size,
                        frame.opacity,
                        frame.shift,
                        frame.shell_color,
                        exposure,
                    )
                };
                let blocked = dialogs_open || hidden;
                let moved =
                    view.frame.map(placement) != frame.map(placement) || view.blocked != blocked;
                view.frame = frame;
                view.compact = compact;
                view.scale = scale;
                view.staged = staged;
                view.backdrop = self.appearance.has_backdrop();
                view.blocked = blocked;
                #[cfg(target_os = "android")]
                let moved = moved || view.preview != preview;
                #[cfg(target_os = "android")]
                {
                    view.preview = preview;
                }
                if moved {
                    cx.notify();
                }
            });
        }
        self.monitor.update(cx, |monitor, cx| {
            if monitor
                .page
                .is_some_and(|old| old.shift != shift || old.shell_color != shell_color)
            {
                cx.notify();
            }
            monitor.sidebar =
                live_bar.map(|bar| (bar, window_height, point(system.left, system.top)));
            monitor.page = match self.route {
                Route::Download(_) => Some(workspace),
                Route::Detail(id) if self.live_instance_strip(id) => Some(workspace),
                _ => None,
            };
        });
        self.notice.update(cx, |bar, cx| {
            let placement = Placement {
                origin: point(frame.left, frame.top),
                size: gpui_kit::size(safe_width, safe_height),
                bottom: notice_bottom,
                right: notice_padding,
                toast_origin: point(safe.left, safe.top),
                toast_right: safe.right,
            };

            if bar.placement.as_ref() != Some(&placement) {
                bar.placement = Some(placement);
                cx.notify();
            }
            bar.activities = activities;
        });

        viewport
    }
}

// Detached pages share the same geometry, clip, text metrics and route clock
// as inline pages. This also keeps the Android keyboard translation outside them.
#[derive(Clone, Copy)]
pub(in crate::desktop) struct Workspace {
    shift: Pixels,
    origin: gpui_kit::Point<Pixels>,
    size: gpui_kit::Size<Pixels>,
    pub chrome: bamboo_ui_home::layout::Layout,
    transition: PageTransition,
    opacity: f32,
    shell_color: gpui_kit::Hsla,
    layout: WorkspaceLayout,
    motion: Option<PageMotion>,
    backed: bool,
    gutter: Option<Pixels>,
}

impl Workspace {
    pub fn scaffold(self, mut page: PageScaffold, cx: &App) -> gpui_kit::Div {
        if let Some(gutter) = self.gutter {
            page = page.gutter(gutter);
        }
        self.wrap(
            page.in_workspace(self.layout, self.motion, self.backed, px(0.)),
            cx,
        )
    }

    pub fn wrap(self, page: impl IntoElement, cx: &App) -> gpui_kit::Div {
        TEXT_BODY.apply(
            div()
                .absolute()
                .left(self.origin.x)
                .top(self.origin.y)
                .w(self.size.width)
                .h(self.size.height)
                .overflow_hidden()
                .flex()
                .flex_col()
                .text_color(palette(cx).text)
                .child(div().flex_none().h(px(self.chrome.header)))
                .child(workspace_body(
                    "workspace",
                    self.shift,
                    self.transition,
                    self.opacity,
                    Some(page),
                ))
                .child(sheet_corners(RADIUS_PANEL, self.shell_color)),
        )
    }
}

fn workspace_body(
    id: &'static str,
    shift: Pixels,
    transition: PageTransition,
    opacity: f32,
    page: Option<impl IntoElement>,
) -> gpui_kit::Div {
    transition
        .apply(div().flex())
        .flex_1()
        .min_w_0()
        .min_h_0()
        .child(
            TEXT_BODY.apply(
                div()
                    .id(id)
                    .role(Role::Main)
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .relative()
                    .when(shift != Pixels::ZERO, |body| body.left(shift))
                    .opacity(opacity)
                    .children(page),
            ),
        )
}
