//! The home landscape continues behind the pages that stand on a scene.
//! The shell handles library handoffs. Nested routes can move the camera.
mod layout;
#[cfg(test)]
mod tests;

use super::*;
use crate::design_system::tokens::*;
use bamboo_ui_home::{motion::Slot, stage::Flight};
use gpui_kit::StyledImage as _;
use gpui_kit::{linear_color_stop, linear_gradient};
pub(super) use layout::{ENTRY, home_slot};
use layout::{Path, Set};
pub(in crate::desktop) use layout::{Scenery, Tide, Wings};

const MIN_WIDTH: f32 = BREAKPOINT_SCENE_WIDTH;
const MIN_HEIGHT: f32 = BREAKPOINT_SCENE_HEIGHT;
const TIDE: Duration = Duration::from_millis(160);

struct Wash {
    wallpaper: Option<Div>,
    shade: Div,
}

fn phase(since: Option<Instant>, length: Duration, cx: &App) -> f32 {
    match since {
        Some(at) if !cx.reduce_motion() => {
            crate::design_system::spring_phase(at.elapsed().as_secs_f32() / length.as_secs_f32())
        }
        _ => 1.,
    }
}

// Both scene-list routes use the same column split after subtracting the sidebar.
fn scene_list_fits(width: f32, height: f32, scale: f32) -> bool {
    width >= BREAKPOINT_RESOURCE_WIDTH * scale && height >= 480. * scale
}

fn main_page_switch(previous: Option<Route>, target: Route) -> bool {
    target.is_main_page() && previous.is_some_and(|from| from.is_main_page() && from != target)
}

impl AppShell {
    pub(in crate::desktop) fn fits_stage(&self, window: &Window) -> bool {
        let (_, _, width, height) = crate::desktop::app_shell::safe_viewport(window);
        let scale = self.appearance.ui_scale();
        width >= MIN_WIDTH * scale && height >= MIN_HEIGHT * scale
    }

    pub(in crate::desktop) fn compact_stage_fits(&self, window: &Window) -> bool {
        let (_, _, w, h) = crate::desktop::app_shell::safe_viewport(window);
        let scale = self.appearance.ui_scale();
        w > h && w >= BREAKPOINT_LANDSCAPE_WIDTH * scale && h >= BREAKPOINT_LANDSCAPE_HEIGHT * scale
    }

    /// A pack creates a world and has no install target.
    fn selected_landscape(&self, cx: &Context<Self>) -> World {
        let target = match self.route {
            Route::Detail(id) | Route::Launch(id) | Route::PackUpdate(id) => {
                self.library.instance(id)
            }
            Route::Resources => self
                .resources
                .read(cx)
                .landscape_target(cx)
                .and_then(|id| self.library.instance(id)),
            Route::Multiplayer => self
                .multiplayer_instance(cx)
                .and_then(|id| self.library.instance(id)),
            _ => None,
        };

        target
            .or_else(|| self.home_current())
            .map(landscape)
            .unwrap_or(match self.route {
                Route::Multiplayer => World::Sakura,
                _ => World::Spruce,
            })
    }

    fn scenery(&self, window: &Window) -> Option<Scenery> {
        let scale = self.appearance.ui_scale();
        let (_, _, width, height) = crate::desktop::app_shell::safe_viewport(window);
        let compact = self.appearance.compact;
        let fits = match self.route {
            Route::Resources | Route::Multiplayer if compact => self.compact_stage_fits(window),
            Route::Resources | Route::Multiplayer => scene_list_fits(width, height, scale),
            _ => self.fits_stage(window),
        };
        if !fits && !matches!(self.route, Route::Launch(_)) {
            return None;
        }

        let (set, shot, wings) = match self.route {
            Route::Launch(id) if self.game_launch.session(id).is_some() => {
                self.library.instance(id)?;
                let mut wings = Wings::new(width, scale);
                wings.left = 0.;
                let available = (width - 2. * wings.inset) / scale;
                wings.right =
                    Self::launch_inspector_width(available) * scale * self.launch_disclosure();
                let shot = if self.appearance.wallpaper_ready() {
                    Shot::Panorama
                } else {
                    Shot::Cabin
                };

                (Set::Launch(id), shot, wings)
            }
            Route::Resources => (
                Set::Resources,
                Shot::Panorama,
                Wings::scene_list(width, scale, compact),
            ),
            Route::Multiplayer => (
                Set::Multiplayer,
                Shot::Cabin,
                Wings::scene_list(width, scale, compact),
            ),
            _ => return None,
        };

        Some(Scenery { set, shot, wings })
    }

    /// A phone marks the page in the rail beside it. Its heading then gives way to content.
    /// Pages below another one keep their own back action.
    pub(in crate::desktop) fn rail_names_page(&self) -> bool {
        self.appearance.compact
            && matches!(
                self.route,
                Route::Instances
                    | Route::Resources
                    | Route::Multiplayer
                    | Route::Settings
                    | Route::Accounts
            )
    }

    pub(in crate::desktop) fn island_content(&self) -> f32 {
        self.home.tide.pose.map_or(1., |pose| pose.content)
    }

    pub(super) fn flight_slot(&self, target: Slot, phone: bool) -> Option<Flight> {
        self.home
            .tide
            .pose
            .filter(|p| p.phase < 1.)
            .map(|p| p.flight(target, phone))
    }

    /// A route change starts at the current projection, including an interrupted flight.
    fn update_flight(&mut self, staged: bool, main_switch: bool, window: &Window, cx: &App) {
        let tide = &mut self.home.tide;
        let previous = tide.route.replace(self.route);
        // The multiplayer diorama has a local viewport and enters inside its own panel.
        let room = self.appearance.compact && self.route == Route::Multiplayer
            || self.route == Route::Resources
            || previous == Some(Route::Resources);
        if main_switch || room || cx.reduce_motion() || !staged && self.route != Route::Home {
            tide.flight = None;
        } else if let Some(from) = previous
            && from != self.route
        {
            let scene = self.home.scene.read(cx);
            let start = scene.visible().then(|| scene.slot());
            let phone_fit = if self.appearance.compact && start.is_some() {
                scene.phone_fit()
            } else {
                0.
            };
            let path = Path { start, phone_fit };
            tide.flight = Some((Instant::now(), path));
        }

        tide.pose = tide
            .flight
            .map(|(at, path)| path.sample(at.elapsed(), self.appearance.compact))
            .filter(|pose| pose.phase < 1. || pose.content < 1.);
        if tide.pose.is_some() {
            window.request_animation_frame();
        } else {
            tide.flight = None;
        }
    }

    /// Match the chrome to the page before any of its colors are read.
    pub(in crate::desktop) fn update_stage(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Scenery> {
        self.update_launch_display(window, cx);
        let next = self.scenery(window);
        let staged = next.is_some();
        if self
            .home
            .tide
            .current
            .is_some_and(|s| s.set == Set::Multiplayer)
            && next.is_none_or(|s| s.set != Set::Multiplayer)
        {
            // The room uses a local viewport. Keep the worker and its cached world
            // but never present that viewport as a window-sized outgoing frame.
            self.release_scene(window, cx);
        }
        let main_switch = main_page_switch(self.home.tide.route, self.route);
        self.update_flight(staged, main_switch, window, cx);
        let changed = next.map(|s| s.set) != self.home.tide.current.map(|s| s.set);

        // Local islands leave the whole canvas underneath the interface clear.
        let now = Instant::now();
        let fade = self
            .home
            .tide
            .fade
            .get_or_insert_with(|| Spring::rest(0., now));
        let target = f32::from(next.is_some_and(|s| s.set != Set::Multiplayer));
        let duration = if cx.reduce_motion() {
            Duration::ZERO
        } else {
            TIDE
        };
        *fade = if main_switch {
            Spring::rest(target, now)
        } else {
            fade.aim(target, now, duration)
        };
        self.home.tide.wash_opacity = fade.position(now).clamp(0., 1.);
        let fading = fade.moving(now);

        if self.appearance.staged != staged {
            self.home.tide.turned = (!main_switch).then_some(now);
            self.appearance.staged = staged;
        }

        if !staged || main_switch {
            self.home.tide.entered = None;
        } else if changed {
            self.home.tide.entered = Some(now);
        }

        if let Some(scenery) = next {
            self.home.tide.last = Some(scenery);
        }

        self.home.tide.current = next;
        let turning = phase(self.home.tide.turned, TIDE, cx) < 1.;
        if fading || turning || staged && self.entry(cx) < 1. {
            window.request_animation_frame();
        }

        if !staged && !turning && self.route != Route::Home {
            self.release_scene(window, cx);
        }

        next
    }

    /// Progress of the panels that arrive beside a new scene.
    pub(in crate::desktop) fn entry(&self, cx: &App) -> f32 {
        self.home.tide.pose.map_or_else(
            || {
                let t = phase(self.home.tide.entered, ENTRY, cx);
                if self.appearance.compact {
                    t.max(0.1)
                } else {
                    t
                }
            },
            |pose| pose.content,
        )
    }

    /// The scene and its local readability masks follow the same theme transition.
    pub(in crate::desktop) fn tide_canvas(&self, cx: &App) -> Hsla {
        if self.appearance.staged {
            self.home.lighting.frame.colors.canvas
        } else {
            crate::design_system::palette(cx).canvas
        }
    }

    /// A plain page that follows a scene surfaces while the scene sinks.
    pub(in crate::desktop) fn surfacing(&self) -> f32 {
        if self.appearance.staged {
            return 1.;
        }

        1. - self.home.tide.wash_opacity
    }

    /// Keep the old scene below a plain page until that page has faded in.
    pub(in crate::desktop) fn departing_scene(&self) -> Option<Div> {
        let scenery = self.home.tide.last?;
        let rest = self.home.tide.wash_opacity;
        if self.route == Route::Home || self.appearance.staged || rest <= 0. {
            return None;
        }

        if scenery.set == Set::Multiplayer {
            return None;
        }

        let wash = self.scene_wash(scenery.wings);
        let layer = div().absolute().inset_0().overflow_hidden().opacity(rest);

        Some(
            layer
                .children(wash.wallpaper)
                .child(self.home.scene.clone())
                .child(wash.shade),
        )
    }

    pub(in crate::desktop) fn release_scene(&mut self, window: &mut Window, cx: &mut App) {
        self.home.framed = None;

        if self.home.scene.read(cx).visible() {
            self.home
                .scene
                .update(cx, |stage, cx| stage.hide(window, cx));
        }
    }

    /// Return the camera to the island that the home page shows.
    pub(in crate::desktop) fn return_scene(&mut self, cx: &mut Context<Self>) {
        self.home.framed = None;

        let scene = self.home.scene.read(cx);
        if scene.visible() && !scene.rig().framing_overview() {
            self.camera(Command::View(Shot::Panorama), cx);
        }
    }

    pub(in crate::desktop) fn page_scene(
        &mut self,
        scenery: Scenery,
        home: Layout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let Scenery { shot, wings, .. } = scenery;
        let world = self.selected_landscape(cx);
        let size = page_viewport(window);
        let (width, height) = (f32::from(size.width), f32::from(size.height));
        // The market renders only its own pane. No list occlusion mask is needed.
        let market = scenery.set == Set::Resources;
        let wide = match scenery.set {
            Set::Launch(_) => wings.launch_slot(width, height, shot, self.launch_disclosure()),
            Set::Resources => {
                let mut slot = wings.scene_slot(home);
                slot.y += home.header;
                slot
            }
            Set::Multiplayer => {
                self.home.framed = None;
                let slot = Self::company_slot(wings, home);
                let placement = Placement {
                    home: slot,
                    wide: slot,
                    full: true,
                    gathering: true,
                    night: self.home.lighting.frame.thumbnail,
                    world,
                    paused: self.overlay.is_some() || self.has_server_form(),
                    ..Placement::default()
                };
                self.home
                    .scene
                    .update(cx, |stage, cx| stage.place(placement, window, cx));
                self.sync_company(window, cx);
                return div().absolute().inset_0();
            }
        };
        let placement = Placement {
            home: Slot {
                y: home.stage.y + home.header,
                ..home.stage
            },
            wide,
            full: true,
            flight: if market {
                None
            } else {
                self.flight_slot(wide, false)
            },
            backdrop: true,
            overview_only: false,
            phone_home: false,
            gathering: false,
            market,
            panels: [None; 2],
            viewport: Some([width, height]),
            night: self.home.lighting.frame.thumbnail,
            world,
            paused: self.overlay.is_some()
                || self.has_tool_dialog()
                || self.has_appearance_dialog(),
        };
        let scene = self.home.scene.read(cx);
        let same = scene.visible()
            && scene.world() == world
            && scene.opening_shot().is_none_or(|pending| pending == shot);
        let ready = scene.ready(world);

        // Apply the entry shot only once. Redrawing the page must not undo a gesture.
        if market {
            // The market lens is fixed. A panorama cue would request two redundant frames.
            self.home.framed = None;
        } else if self.home.framed != Some((world, shot)) && (!same || ready) {
            self.home.framed = Some((world, shot));
            if same {
                self.camera(Command::View(shot), cx);
            } else {
                self.home
                    .scene
                    .update(cx, |scene, cx| scene.open(shot, window, cx));
            }
        }

        self.home
            .scene
            .update(cx, |scene, cx| scene.place(placement, window, cx));

        let t = self.home.tide.wash_opacity;
        let wash = self.scene_wash(wings);
        let shade = if market {
            1.
        } else {
            t * self.island_content()
        };

        div()
            .absolute()
            .inset_0()
            .overflow_hidden()
            .children(wash.wallpaper.map(|layer| layer.opacity(t)))
            .child(self.home.scene.clone())
            .child(wash.shade.opacity(shade))
    }

    fn scene_wash(&self, wings: Wings) -> Wash {
        let shade = self.home.lighting.frame.colors.canvas;
        if matches!(self.home.tide.last.map(|s| s.set), Some(Set::Launch(_))) {
            let layer = || div().absolute().inset_0();
            let wallpaper = self.appearance.backdrop().map(|(image, opacity)| {
                layer()
                    .child(
                        gpui_kit::img(image)
                            .size_full()
                            .object_fit(gpui_kit::ObjectFit::Cover)
                            .opacity(opacity),
                    )
                    .child(layer().bg(shade.opacity(0.62)))
            });
            let edge = |a, b| {
                linear_gradient(
                    180.,
                    linear_color_stop(shade.opacity(a), 0.),
                    linear_color_stop(shade.opacity(b), 1.),
                )
            };
            let shade = layer()
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .top_0()
                        .h_full()
                        .w(gpui_kit::relative(0.58))
                        .max_w(METRIC_FADE_LAUNCH_SIDE * wings.scale)
                        .opacity(1. - self.launch_disclosure())
                        .bg(linear_gradient(
                            90.,
                            linear_color_stop(shade.opacity(0.90), 0.48),
                            linear_color_stop(shade.opacity(0.), 1.),
                        )),
                )
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .w_full()
                        .h(METRIC_FADE_LAUNCH_TOP * wings.scale)
                        .max_h(gpui_kit::relative(0.24))
                        .bg(edge(0.86, 0.)),
                )
                .child(
                    div()
                        .absolute()
                        .bottom_0()
                        .left_0()
                        .w_full()
                        .h(METRIC_FADE_LAUNCH_BOTTOM * wings.scale)
                        .max_h(gpui_kit::relative(0.65))
                        .bg(linear_gradient(
                            180.,
                            linear_color_stop(shade.opacity(0.), 0.),
                            linear_color_stop(shade, 0.66),
                        )),
                );
            return Wash { wallpaper, shade };
        }
        if matches!(self.home.tide.last.map(|s| s.set), Some(Set::Resources)) {
            // Match the paper behind the controls to the right-hand list.
            let edge = wings.inset + wings.right;
            let layer = || div().absolute().inset_0();
            let fade = |angle, start, end| {
                linear_gradient(
                    angle,
                    linear_color_stop(shade, start),
                    linear_color_stop(shade.opacity(0.), end),
                )
            };
            let paper = layer()
                .child(
                    div()
                        .absolute()
                        .right_0()
                        .top_0()
                        .h_full()
                        .w(px(edge))
                        .bg(shade),
                )
                .children((!self.appearance.compact).then(|| {
                    div()
                        .absolute()
                        .top_0()
                        .w_full()
                        .h(METRIC_FADE_SCENE_TOP * wings.scale)
                        .bg(fade(180., 60. / logical::METRIC_FADE_SCENE_TOP, 1.))
                }));
            return Wash {
                wallpaper: None,
                shade: paper,
            };
        }

        let (height, fade) = (120., 0.26);
        let edge = wings.inset + wings.left;
        let layer = || div().absolute().inset_0();
        let shade = layer()
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .h_full()
                    .w(px(edge))
                    .bg(linear_gradient(
                        90.,
                        linear_color_stop(shade.opacity(0.9), 0.),
                        linear_color_stop(shade.opacity(0.68), 1.),
                    )),
            )
            .child(
                div()
                    .absolute()
                    .left(px(edge))
                    .top_0()
                    .h_full()
                    .w(METRIC_FADE_SCENE_EDGE * wings.scale)
                    .bg(linear_gradient(
                        90.,
                        linear_color_stop(shade.opacity(0.68), 0.),
                        linear_color_stop(shade.opacity(0.), 1.),
                    )),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .w_full()
                    .h(px(height * wings.scale))
                    .bg(linear_gradient(
                        180.,
                        linear_color_stop(shade.opacity(0.72), fade),
                        linear_color_stop(shade.opacity(0.), 1.),
                    )),
            );

        Wash {
            wallpaper: None,
            shade,
        }
    }
}
