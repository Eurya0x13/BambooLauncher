//! The home landscape continues behind the pages that stand on a scene.
//! Moving between them moves the camera. Plain pages fade in over the scene.
use super::*;
use crate::design_system::{Curve, sized_icon, tokens::*};
use crate::desktop::catalog::ResourceKind;
use crate::desktop::staging::units;
use crate::desktop::widgets::menu;
use bamboo_ui_home::{motion::Slot, stage::Flight};
use gpui_kit::StyledImage as _;
use gpui_kit::{linear_color_stop, linear_gradient};

const MIN_WIDTH: f32 = BREAKPOINT_SCENE_WIDTH;
const MIN_HEIGHT: f32 = BREAKPOINT_SCENE_HEIGHT;
const TIDE: Duration = Duration::from_millis(160);
pub(super) const ENTRY: Duration = Duration::from_millis(160);
const CROSSING: Duration = Duration::from_millis(260);
const CAMERA: Duration = bamboo_ui_home::motion::SCENE_DURATION;

/// The page that a scene carries. Tabs and dialogs do not change it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Set {
    Instance(ItemId),
    Launch(ItemId),
    Resources,
    Library,
    Accounts,
    Multiplayer,
    Settings,
}

/// A landscape, the subject the camera watches, and the panels beside it.
#[derive(Clone, Copy)]
pub(in crate::desktop) struct Scenery {
    set: Set,
    world: World,
    shot: Shot,
    pub wings: Wings,
}

struct Wash {
    wallpaper: Option<Div>,
    shade: Div,
}

/// Scene transitions use one reversible fade above the shared canvas.
#[derive(Default)]
pub(in crate::desktop) struct Tide {
    current: Option<Scenery>,
    last: Option<Scenery>,
    turned: Option<Instant>,
    entered: Option<Instant>,
    fade: Option<Spring>,
    wash_opacity: f32,
    route: Option<Route>,
    flight: Option<(Instant, Path)>,
    pose: Option<FlightPose>,
    /// The top bar carries the heading of the current page.
    titled: bool,
}

#[derive(Clone, Copy)]
struct Path {
    start: Option<Slot>,
    phone_fit: f32,
    // Track the fraction across the window so a quick reversal does not take
    // as long as traversing the entire distance between the two islands.
    crossing: Option<(f32, f32)>,
}

#[derive(Clone, Copy)]
struct FlightPose {
    start: Option<Slot>,
    phone_fit: f32,
    across: Option<f32>,
    phase: f32,
    movement: f32,
    content: f32,
}

impl Path {
    fn new(start: Option<Slot>, from: Route, to: Route, pose: Option<FlightPose>) -> Self {
        let crossing = match (from, to) {
            (Route::Home, Route::Instances) => Some((0., 1.)),
            (Route::Instances, Route::Home) => Some((1., 0.)),
            _ => None,
        }
        .map(|(from, to)| (pose.and_then(|p| p.across).unwrap_or(from), to));

        Self {
            start,
            crossing,
            phone_fit: 0.,
        }
    }

    fn sample(self, elapsed: Duration) -> FlightPose {
        self.sample_for(elapsed, cfg!(target_os = "android"))
    }

    fn sample_for(self, elapsed: Duration, touch: bool) -> FlightPose {
        use crate::design_system::spring_phase;

        // Let the island land before placing the library. In the other scenes,
        // the side panels can settle alongside the second half of the camera move.
        let (travel, delay) = match self.crossing {
            Some((from, to)) => {
                let time = CROSSING.mul_f32((to - from).abs().sqrt());
                (time, time)
            }
            None => (CAMERA, CAMERA - ENTRY),
        };
        let phase = if elapsed >= travel {
            1.
        } else {
            elapsed.as_secs_f32() / travel.as_secs_f32()
        };
        let movement = if self.crossing.is_some() {
            // An early peak and a short, flat landing. Both endpoints are at rest.
            (1. - (1. - phase).powi(3) * (1. + 3. * phase)).clamp(0., 1.)
        } else {
            spring_phase(phase)
        };
        let content = if touch {
            // Keep touch controls visible from the first frame, including on reversal.
            let time = elapsed.as_secs_f32() / 0.20;
            0.1 + 0.9 * spring_phase(time)
        } else {
            spring_phase(elapsed.saturating_sub(delay).as_secs_f32() / ENTRY.as_secs_f32())
        };

        FlightPose {
            start: self.start,
            phone_fit: self.phone_fit,
            across: self.crossing.map(|(a, b)| a + (b - a) * movement),
            phase,
            movement,
            content,
        }
    }
}

impl FlightPose {
    fn flight(self, target: Slot, phone: bool) -> Flight {
        Flight {
            slot: self.frame(target),
            phase: self.phase,
            phone_fit: self.phone_fit + (f32::from(phone) - self.phone_fit) * self.movement,
            crossing: self.across.is_some() && phone && self.phone_fit == 1.,
        }
    }

    fn frame(self, end: Slot) -> Slot {
        let start = self.start.unwrap_or_else(|| {
            let [x, y] = end.center();
            Slot {
                x: x - end.width * 0.38,
                y: y - end.height * 0.38 + end.height * 0.12,
                width: end.width * 0.76,
                height: end.height * 0.76,
            }
        });
        let t = self.movement;
        if t <= 0. {
            return start;
        }
        if t >= 1. {
            return end;
        }

        let mix = |a: f32, b: f32| a + (b - a) * t;
        let [x, y] = start.center();
        let [u, v] = end.center();
        let width = mix(start.width, end.width);
        let height = mix(start.height, end.height);
        // Quadratic curvature keeps a reversed segment on the original arc.
        // A bend proportional to distance would add a new dip at each reversal.
        let bow = 0.12 * (x - u).powi(2) / start.width.max(end.width).max(1.);
        // The phone library sits close to the gesture bar. Limit the bend so
        // both directions stay between the two endpoints throughout the crossing.
        let bow = if self.across.is_some() && self.phone_fit > 0. {
            bow.min((v - y).abs() * 0.22)
        } else {
            bow
        };

        Slot {
            x: mix(x, u) - width * 0.5,
            y: mix(y, v) - height * 0.5 + bow * 4. * t * (1. - t),
            width,
            height,
        }
    }
}

pub(super) fn island_slots(home: Layout) -> (Slot, Slot) {
    use bamboo_ui_instances::rows::{Grid, Shelf};

    let (w, h) = (px(home.width), px(home.height));
    let shelf = Shelf::new(w, h, home.scale, false);
    let grid = Grid::new(w, h, home.scale, shelf);
    let rail = f32::from(grid.padding * home.scale + grid.left);
    let mut hero = home.stage;
    if grid.wide {
        let height = hero.height.min(rail / 1.12);
        hero.y += (hero.height - height) * 0.5;
        hero.height = height;
    }
    hero.y += home.header;

    let library = Slot {
        x: (rail - hero.width) * 0.5,
        y: home.height * 0.55 - hero.height * 0.5,
        ..hero
    };
    (hero, library)
}

fn phase(since: Option<Instant>, length: Duration, cx: &App) -> f32 {
    match since {
        Some(at) if !cx.reduce_motion() => {
            crate::design_system::spring_phase(at.elapsed().as_secs_f32() / length.as_secs_f32())
        }
        _ => 1.,
    }
}

/// Phone settings use the whole width. The form takes all that the rail leaves.
fn phone_settings(free: f32) -> (f32, f32) {
    let rail = (free * 0.28).clamp(168., 240.);
    (rail, free - rail - 16.)
}

/// The phone catalog leaves a touchable strip of the scene beside the list.
fn phone_resources(free: f32) -> f32 {
    (free * 0.87)
        .clamp(MEASURE_RESOURCE_PANEL_MIN, MEASURE_RESOURCE_PANEL_MAX)
        .min(free - MEASURE_RESOURCE_SCENE_MIN)
}

/// The room controls and the live players share the phone equally.
fn phone_multiplayer(free: f32) -> f32 {
    (free * 0.5).clamp(315., 520.)
}

/// Panels stand on both sides. The window between them belongs to the subject.
#[derive(Clone, Copy)]
pub(in crate::desktop) struct Wings {
    pub inset: f32,
    pub left: f32,
    pub right: f32,
    pub scale: f32,
}

impl Wings {
    pub fn new(width: f32, scale: f32) -> Self {
        Self::split(width, scale, |free| (340., (free * 0.47).clamp(480., 640.)))
    }

    fn split(width: f32, scale: f32, sides: impl FnOnce(f32) -> (f32, f32)) -> Self {
        let w = width / scale;
        let inset = if cfg!(target_os = "android") {
            (w * 0.033).clamp(14., 38.)
        } else {
            desktop_gutter(w)
        };
        let (left, right) = sides(w - inset * 2.);

        Self {
            inset: inset * scale,
            left: left * scale,
            right: right * scale,
            scale,
        }
    }

    fn resources(width: f32, scale: f32) -> Self {
        if cfg!(target_os = "android") {
            return Self::split(width, scale, |free| (phone_resources(free), 0.));
        }

        let w = width / scale;
        let inset = if w <= 930. {
            18.
        } else if w <= 1240. {
            24.
        } else {
            40.
        };
        let river = if w <= 930. {
            92.
        } else {
            ((w - 880.) * 0.46 + 104.).clamp(104., 440.)
        };

        Self {
            inset: inset * scale,
            left: (w - inset - river) * scale,
            right: 0.,
            scale,
        }
    }

    pub(in crate::desktop) fn accounts(width: f32, scale: f32) -> Self {
        Self::split(width, scale, bamboo_ui_accounts::layout::panes)
    }

    fn multiplayer(width: f32, scale: f32) -> Self {
        if cfg!(target_os = "android") {
            return Self::split(width, scale, |free| (0., phone_multiplayer(free)));
        }

        Self::split(width, scale, |free| (0., (free * 0.39).clamp(378., 560.)))
    }

    pub(in crate::desktop) fn settings(width: f32, scale: f32) -> Self {
        if cfg!(target_os = "android") {
            return Self::split(width, scale, phone_settings);
        }

        Self::split(width, scale, |free| {
            let rail = if free < 720. {
                54.
            } else {
                (free * 0.23).clamp(192., 260.)
            };
            let body = (free * 0.56).clamp(660., 840.).min(free - rail - 18.);

            (rail, body)
        })
    }

    /// Keep the island low beside the rail, clear of the heading and form.
    fn settings_slot(self, width: f32, height: f32) -> Slot {
        let edge = width - self.inset - self.right;
        let clearance = (height / self.scale - 800.).clamp(0., 96.);
        let side = (self.gap(width) + (clearance - 24.) * self.scale).min(height * 0.52);
        let x = edge - side - 12. * self.scale;

        Slot {
            x,
            y: height * 0.68 - side * 0.5,
            width: side,
            height: side,
        }
    }

    /// The width that stays open for the subject.
    pub fn gap(self, width: f32) -> f32 {
        width - self.inset * 2. - self.left - self.right
    }

    /// Keep the focal point out of the progress strip as the available height shrinks.
    fn launch_slot(self, width: f32, height: f32, shot: Shot, disclosure: f32) -> Slot {
        let room = ((height / self.scale - 360.) / 280.).clamp(0., 1.);
        let title = width * 0.24 * (1. - room) * (1. - disclosure);
        let mut slot = Self {
            left: self.left + title,
            ..self
        }
        .slot(width, height);

        if shot == Shot::Panorama {
            let side = (height * 0.72).min((width - self.left - self.right - title).max(1.));
            slot.x = slot.center()[0] - side * 0.5;
            slot.y = height * 0.38 - side * 0.5;
            slot.width = side;
            slot.height = side;
        } else {
            slot.height *= 0.78 + 0.22 * room;
        }
        slot
    }

    /// Center the subject between the panels. Overscan one side of the viewport
    /// instead of shifting the projection, so zooming keeps the same anchor.
    fn slot(self, width: f32, height: f32) -> Slot {
        let start = self.inset + self.left;
        let end = width - self.inset - self.right;
        let center = (start + end) * 0.5;
        let half = center.max(width - center);

        Slot {
            x: center - half,
            y: 0.,
            width: half * 2.,
            height,
        }
    }
}

impl AppShell {
    pub(in crate::desktop) fn fits_stage(&self, window: &Window) -> bool {
        let size = window.viewport_size();
        let scale = self.appearance.ui_scale();

        !cfg!(target_os = "android")
            && f32::from(size.width) >= MIN_WIDTH * scale
            && f32::from(size.height) >= MIN_HEIGHT * scale
    }

    #[cfg(not(target_os = "android"))]
    fn library_stage(&self, window: &Window) -> bool {
        let scale = self.appearance.ui_scale();
        !self.library.instances.is_empty()
            && !self.appearance.wallpaper_ready()
            && bamboo_ui_instances::rows::Grid::has_scene(
                f32::from(window.viewport_size().width) / scale,
                f32::from(window.viewport_size().height) / scale,
            )
    }

    #[cfg(target_os = "android")]
    fn library_stage(&self, window: &Window) -> bool {
        !self.library.instances.is_empty()
            && !self.appearance.wallpaper_ready()
            && self.mobile_library_fits(window)
    }

    #[cfg(target_os = "android")]
    pub(in crate::desktop) fn mobile_stage_fits(&self, window: &Window) -> bool {
        let (_, _, w, h) = crate::desktop::app_shell::mobile_viewport(window);
        let scale = self.appearance.ui_scale();
        w > h && w >= BREAKPOINT_LANDSCAPE_WIDTH * scale && h >= BREAKPOINT_LANDSCAPE_HEIGHT * scale
    }

    /// The navigation skyline and the stage follow the same instance even on pages that
    /// have room for only the navigation. A pack creates a world and has no install target.
    pub(super) fn selected_landscape(&self, cx: &Context<Self>) -> World {
        let target = match self.route {
            Route::Detail(id) | Route::Launch(id) | Route::PackUpdate(id) => {
                self.library.instance(id)
            }
            Route::Resources if self.resources.kind != ResourceKind::Pack => {
                self.resources.target(&self.library, cx)
            }
            Route::Multiplayer => self
                .multiplayer_instance(cx)
                .and_then(|id| self.library.instance(id)),
            _ => None,
        };

        target
            .or_else(|| self.home_current())
            .map(landscape)
            .unwrap_or(match self.route {
                Route::Accounts => World::Frost,
                Route::Multiplayer => World::Sakura,
                _ => World::Spruce,
            })
    }

    fn scenery(&self, window: &Window, cx: &Context<Self>) -> Option<Scenery> {
        // On a phone the island would take its space from the settings form.
        let plain = cfg!(target_os = "android") || self.appearance.wallpaper_ready();
        if self.route == Route::Settings && plain {
            return None;
        }

        let library = self.route == Route::Instances && self.library_stage(window);
        let scale = self.appearance.ui_scale();
        #[cfg(not(target_os = "android"))]
        let (width, fits) = {
            let size = window.viewport_size();
            let single = match self.route {
                Route::Accounts => {
                    size.width > size.height
                        && f32::from(size.width) >= BREAKPOINT_LANDSCAPE_WIDTH * scale
                        && f32::from(size.height) >= BREAKPOINT_LANDSCAPE_HEIGHT * scale
                }
                Route::Resources | Route::Multiplayer => {
                    f32::from(size.width) >= 880. * scale && f32::from(size.height) >= 480. * scale
                }
                _ => false,
            };
            (f32::from(size.width), single || self.fits_stage(window))
        };
        #[cfg(target_os = "android")]
        let (width, fits) = {
            let (_, _, width, _) = crate::desktop::app_shell::mobile_viewport(window);
            let fits = match self.route {
                Route::Detail(_) => self.mobile_detail_fits(window),
                Route::Resources | Route::Multiplayer | Route::Accounts => {
                    self.mobile_stage_fits(window)
                }
                _ => false,
            };
            (width, fits)
        };
        if !library && !fits && !matches!(self.route, Route::Launch(_)) {
            return None;
        }

        let (set, world, shot, wings) = match self.route {
            Route::Launch(id) if self.game_launch.session(id).is_some() => {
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

                (
                    Set::Launch(id),
                    landscape(self.library.instance(id)?),
                    shot,
                    wings,
                )
            }
            Route::Detail(id) => (
                Set::Instance(id),
                landscape(self.library.instance(id)?),
                Shot::Fox,
                #[cfg(not(target_os = "android"))]
                Wings::new(width, scale),
                #[cfg(target_os = "android")]
                self.mobile_detail_wings(window),
            ),
            Route::Instances if library => (
                Set::Library,
                self.selected_landscape(cx),
                Shot::Panorama,
                Wings::new(width, scale),
            ),
            Route::Resources => (
                Set::Resources,
                self.selected_landscape(cx),
                Shot::Pond,
                Wings::resources(width, scale),
            ),
            Route::Multiplayer => (
                Set::Multiplayer,
                self.selected_landscape(cx),
                Shot::Cabin,
                Wings::multiplayer(width, scale),
            ),
            Route::Accounts => (
                Set::Accounts,
                self.selected_landscape(cx),
                Shot::Cabin,
                Wings::accounts(width, scale),
            ),
            Route::Settings => (
                Set::Settings,
                self.selected_landscape(cx),
                Shot::Panorama,
                Wings::settings(width, scale),
            ),
            _ => return None,
        };

        Some(Scenery {
            set,
            world,
            shot,
            wings,
        })
    }

    /// Whether the phone bar shows the current page heading. Pages hide their own when it does.
    /// Updated before any page is built. Always false on desktop.
    pub(in crate::desktop) fn bar_names_page(&self) -> bool {
        self.home.tide.titled
    }

    #[cfg(target_os = "android")]
    fn update_bar_title(&mut self, window: &Window) {
        let (_, _, width, height) = crate::desktop::app_shell::mobile_viewport(window);
        let scale = self.appearance.ui_scale();
        let layout = Layout::new(width.max(1.), height.max(1.), scale, true);
        let fits = super::bar::PhoneBar::new(layout).is_some();
        self.home.tide.titled = fits && super::bar::bar_title(self.route).is_some();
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
    fn update_flight(&mut self, staged: bool, window: &Window, cx: &App) {
        let tide = &mut self.home.tide;
        let previous = tide.route.replace(self.route);
        // The multiplayer diorama has a local viewport and enters inside its own panel.
        let room = cfg!(target_os = "android") && self.route == Route::Multiplayer;
        if room || cx.reduce_motion() || !staged && self.route != Route::Home {
            tide.flight = None;
        } else if let Some(from) = previous
            && from != self.route
        {
            let scene = self.home.scene.read(cx);
            let start = scene.visible().then(|| scene.slot());
            let mut path = Path::new(start, from, self.route, tide.pose);
            if cfg!(target_os = "android") && scene.visible() {
                path.phone_fit = scene.phone_fit();
            }
            tide.flight = Some((Instant::now(), path));
        }

        tide.pose = tide
            .flight
            .map(|(at, path)| path.sample(at.elapsed()))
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
        #[cfg(target_os = "android")]
        self.update_bar_title(window);
        let next = self.scenery(window, cx);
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
        // Phone settings and narrow resources use enter_from without a scene.
        let phone_panel = cfg!(target_os = "android")
            && matches!(
                self.route,
                Route::Settings | Route::Resources | Route::Accounts
            );
        let entering_panel = phone_panel && !staged && self.home.tide.route != Some(self.route);
        self.update_flight(staged, window, cx);
        let changed = next.map(|s| s.set) != self.home.tide.current.map(|s| s.set);

        // Local islands leave the whole canvas underneath the interface clear.
        let now = Instant::now();
        let fade = self
            .home
            .tide
            .fade
            .get_or_insert_with(|| Spring::rest(0., now));
        let target =
            f32::from(next.is_some_and(|s| {
                !matches!(s.set, Set::Library | Set::Multiplayer | Set::Settings)
            }));
        let duration = if cx.reduce_motion() {
            Duration::ZERO
        } else {
            TIDE
        };
        *fade = fade.aim(target, now, duration);
        self.home.tide.wash_opacity = fade.position(now).clamp(0., 1.);
        let fading = fade.moving(now);

        if self.appearance.staged != staged {
            self.home.tide.turned = Some(Instant::now());
            self.appearance.staged = staged;
            self.apply_theme(window, cx);
        }

        if changed || entering_panel {
            self.home.tide.entered = Some(now);

            // A quick return can reuse the outgoing scene and its manually chosen shot.
            if matches!(
                next.map(|s| s.set),
                Some(Set::Instance(_) | Set::Library | Set::Settings)
            ) {
                self.home.framed = None;
            }
        }

        if let Some(scenery) = next {
            self.home.tide.last = Some(scenery);
        }

        self.home.tide.current = next;
        let turning = phase(self.home.tide.turned, TIDE, cx) < 1.;
        if fading || turning || (staged || phone_panel) && self.entry(cx) < 1. {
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
                if cfg!(target_os = "android") {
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

    /// Panels slide in from their own side. The subject keeps its place.
    pub(in crate::desktop) fn enter_from(&self, panel: Div, side: f32, cx: &App) -> Div {
        let t = self.entry(cx);
        let scale = self.appearance.ui_scale();
        let (offset, rise) = if cfg!(target_os = "android") {
            (px(side * 18. * scale * (1. - t)), px(0.))
        } else {
            let travel = crate::desktop::page_scaffold::PageTurn::landing(t);
            let lift = if side > 0. { 7. } else { 3. };
            (px(side * 23. * scale * travel), px(lift * scale * travel))
        };

        div()
            .absolute()
            .left(offset)
            .right(-offset)
            .top(rise)
            .bottom(-rise)
            .opacity(t)
            .child(panel)
    }

    /// Keep the old scene below a plain page until that page has faded in.
    pub(in crate::desktop) fn departing_scene(&self) -> Option<Div> {
        let scenery = self.home.tide.last?;
        let rest = self.home.tide.wash_opacity;
        if self.route == Route::Home || self.appearance.staged || rest <= 0. {
            return None;
        }

        if matches!(scenery.set, Set::Library | Set::Multiplayer | Set::Settings) {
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
        let Scenery {
            world, shot, wings, ..
        } = scenery;
        if scenery.set == Set::Multiplayer {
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
        let size = window.viewport_size();
        let (width, height) = (f32::from(size.width), f32::from(size.height));
        // Panels use safe-area coordinates. The GPU camera covers the whole window.
        #[cfg(target_os = "android")]
        let preview = self.detail.preview;
        #[cfg(target_os = "android")]
        let wings = {
            let (left, _, safe_width, _) = crate::desktop::app_shell::mobile_viewport(window);
            // Without its panels, the subject stands in the middle of the safe area.
            let (rail, panel) = if preview {
                (0., 0.)
            } else {
                (wings.left, wings.right)
            };
            Wings {
                left: rail + left,
                right: panel + width - safe_width - left,
                ..wings
            }
        };
        let panels = if self.entry(cx) >= 1. {
            use crate::desktop::staging::{BOTTOM, RESOURCE_HEAD, TOP};

            let resources = scenery.set == Set::Resources;
            let head = if resources { RESOURCE_HEAD + 82. } else { 0. };
            // Stay inside the rounded corners and the antialiased panel stroke.
            let inset = 20. * wings.scale;
            let top = home.header + (TOP + head) * wings.scale + inset;
            let panel = |x: f32, w: f32| Slot {
                x: (x + inset) / width,
                y: top / height,
                width: (w - 2. * inset) / width,
                height: (height - top - BOTTOM * wings.scale - inset) / height,
            };
            let right = matches!(scenery.set, Set::Instance(_));

            [
                (resources && !cfg!(target_os = "android")).then(|| panel(wings.inset, wings.left)),
                (right && !cfg!(target_os = "android"))
                    .then(|| panel(width - wings.inset - wings.right, wings.right)),
            ]
        } else {
            [None; 2]
        };

        let overview = matches!(scenery.set, Set::Library | Set::Settings);
        let wide = match scenery.set {
            #[cfg(not(target_os = "android"))]
            Set::Library => island_slots(home).1,
            #[cfg(target_os = "android")]
            Set::Library => self.mobile_library_slot(window, home),
            Set::Settings => wings.settings_slot(width, height),
            Set::Launch(_) => wings.launch_slot(width, height, shot, self.launch_disclosure()),
            _ => wings.slot(width, height),
        };
        let placement = if overview {
            let phone = cfg!(target_os = "android") && matches!(scenery.set, Set::Library);
            let mut placement = self.island_preview(wide, world, phone);
            placement.overview_only = true;
            placement.paused |= self.has_tool_dialog() || self.has_appearance_dialog();
            placement
        } else {
            Placement {
                home: Slot {
                    y: home.stage.y + home.header,
                    ..home.stage
                },
                wide,
                full: true,
                flight: self.flight_slot(wide, false),
                backdrop: true,
                overview_only: false,
                phone_home: false,
                gathering: false,
                panels,
                viewport: Some([width, height]),
                night: self.home.lighting.frame.thumbnail,
                world,
                paused: self.overlay.is_some()
                    || self.has_tool_dialog()
                    || self.has_appearance_dialog(),
            }
        };
        let scene = self.home.scene.read(cx);
        let same = scene.visible()
            && scene.world() == world
            && scene.opening_shot().is_none_or(|pending| pending == shot);
        let ready = scene.ready(world);

        // Apply the entry shot only once. Redrawing the page must not undo a gesture.
        if self.home.framed != Some((world, shot)) && (!same || ready) {
            self.home.framed = Some((world, shot));
            if same && (!overview || !scene.rig().framing_overview()) {
                self.camera(Command::View(shot), cx);
            } else if !same {
                self.home
                    .scene
                    .update(cx, |scene, cx| scene.open(shot, window, cx));
            }
        }

        self.home
            .scene
            .update(cx, |scene, cx| scene.place(placement, window, cx));

        let t = self.home.tide.wash_opacity;
        if overview {
            return div()
                .absolute()
                .inset_0()
                .overflow_hidden()
                .child(self.home.scene.clone());
        }

        let wash = self.scene_wash(wings);
        let shade = t * self.island_content();
        #[cfg(target_os = "android")]
        let shade = if preview { 0. } else { shade };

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
            // Keep the controls on paper and feather the river into its right edge.
            let edge = wings.inset + wings.left;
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
                        .left_0()
                        .top_0()
                        .h_full()
                        .w(px(edge))
                        .bg(shade),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(edge))
                        .top_0()
                        .h_full()
                        .right_0()
                        .bg(fade(90., 0., 0.34)),
                )
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .w_full()
                        .h(METRIC_FADE_SCENE_TOP * wings.scale)
                        .bg(fade(180., 60. / logical::METRIC_FADE_SCENE_TOP, 1.)),
                );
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

    /// Names the current shot and offers the others, below the subject.
    /// `room` limits the picker in a narrow strip, where the camera glyph gives way too.
    pub(in crate::desktop) fn scene_lens(
        &self,
        id: ItemId,
        room: Option<f32>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let world = self.library.instance(id).map(landscape).unwrap_or_default();
        let labels = self.shot_labels(world, cx);
        let shot = self.home.scene.read(cx).rig().shot;
        let label = labels[shot as usize];
        let c = self.home.lighting.frame.colors;
        let owner = cx.weak_entity();
        // On a phone it stands beside the preview control, at the same physical height.
        let height = if cfg!(target_os = "android") {
            let scale = self.appearance.ui_scale().min(1.);
            units(logical::METRIC_TOUCH_HIT / scale)
        } else {
            ui_length(BUTTON_MEDIUM)
        };
        let padding = if room.is_some() { SPACE_S2 } else { SPACE_S3 };
        let text = room.map(|room| {
            let taken = padding * 2. + SPACE_S1 + ICON_INLINE;
            units((room - f32::from(taken)).max(1.))
        });
        let trigger = move |open| {
            Button::animated("scene-lens", label, 240, move |f| {
                let name = div().min_w_0().truncate().child(label);
                TEXT_LABEL
                    .apply(row())
                    .relative()
                    .top(px(f.icon_depth))
                    .gap(if room.is_some() { SPACE_S1 } else { SPACE_S2 })
                    .h(height)
                    .px(padding)
                    .bg(c.surface.blend(c.surface_hover.opacity(f.hover)))
                    .g2(Curve::Control)
                    .text_color(c.text)
                    .when(room.is_none(), |row| {
                        row.child(sized_icon(IconName::Camera, ICON_INLINE))
                    })
                    .child(name.when_some(text, |name, width| name.max_w(width)))
                    .child(menu::Arrow {
                        id: "scene-lens-arrow",
                        open,
                        size: ICON_INLINE,
                        scale: f.icon_scale(),
                    })
            })
        };

        let picker = menu::dropdown(
            "scene-lens-menu",
            trigger,
            tr!("切换镜头").to_owned(),
            move |popup, cx| {
                Shot::ALL
                    .into_iter()
                    .zip(labels)
                    .enumerate()
                    .map(|(index, (target, label))| {
                        let owner = owner.clone();
                        let glyph = if target == shot {
                            IconName::Check
                        } else {
                            IconName::Camera
                        };

                        menu::entry(
                            index,
                            label,
                            glyph,
                            false,
                            popup.clone(),
                            cx,
                            move |_, cx| {
                                let _ = owner.update(cx, |view, cx| {
                                    view.camera(Command::View(target), cx);
                                });
                            },
                        )
                    })
                    .collect()
            },
        );

        // The space beside the picker remains available to drag the landscape.
        div().flex().occlude().child(picker).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phone_crossing_keeps_both_endpoints_and_stays_above_the_gesture_bar() {
        let layout = Layout::new(773., 360., 1., true);
        let mut hero = layout.stage;
        hero.x += 27.;
        hero.y += layout.header;
        let library = Slot {
            x: 27.,
            y: 126.5,
            width: 243.,
            height: 197.,
        };
        let mut path = Path::new(Some(hero), Route::Home, Route::Instances, None);
        path.phone_fit = 1.;

        for ms in (0..=260).step_by(5) {
            let pose = path.sample_for(Duration::from_millis(ms), true);
            let flight = pose.flight(library, true);
            assert!(flight.crossing);
            assert_eq!(flight.phone_fit, 1.);
            assert!(flight.slot.y + flight.slot.height <= 350.01);
            assert!(flight.slot.y >= layout.header);
            assert!(pose.content > 0.);
            if ms >= 200 {
                assert_eq!(pose.content, 1.);
            }
        }

        let pose = path.sample_for(CROSSING / 3, true);
        let turn = pose.frame(library);
        let mut back = Path::new(Some(turn), Route::Instances, Route::Home, Some(pose));
        back.phone_fit = 1.;
        assert_eq!(back.sample_for(Duration::ZERO, true).frame(hero), turn);
        assert_eq!(back.sample_for(CROSSING, true).frame(hero), hero);
        assert_eq!(path.sample_for(CROSSING, true).frame(library), library);
    }

    #[test]
    fn phone_fit_reverses_from_the_interrupted_camera() {
        let hero = Layout::new(773., 360., 1., true).stage;
        let detail = Wings::new(773., 1.).slot(800., 360.);
        let mut path = Path::new(Some(hero), Route::Home, Route::Detail(1), None);
        path.phone_fit = 1.;
        let pose = path.sample_for(CAMERA / 2, true);
        let turn = pose.flight(detail, false);
        assert!(!turn.crossing);
        assert_eq!(turn.phone_fit, 0.5);

        let mut back = Path::new(Some(turn.slot), Route::Detail(1), Route::Home, Some(pose));
        back.phone_fit = turn.phone_fit;
        let initial = back.sample_for(Duration::ZERO, true).flight(hero, true);
        assert_eq!(initial.slot, turn.slot);
        assert_eq!(initial.phone_fit, turn.phone_fit);
        assert_eq!(
            back.sample_for(CAMERA, true).flight(hero, true).phone_fit,
            1.
        );
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn library_and_home_land_before_their_content_appears() {
        for (from, to) in [
            (Route::Home, Route::Instances),
            (Route::Instances, Route::Home),
        ] {
            let path = Path::new(None, from, to, None);
            let halfway = path.sample(CROSSING / 2);
            let landed = path.sample(CROSSING);

            assert!(halfway.movement > 0. && halfway.movement < 1.);
            assert_eq!(halfway.content, 0.);
            assert_eq!(landed.movement, 1.);
            assert_eq!(landed.content, 0.);
            assert_eq!(path.sample(CROSSING + ENTRY / 2).content, 0.5);
            assert_eq!(path.sample(CROSSING + ENTRY).content, 1.);
        }
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn side_panels_finish_with_the_camera_even_when_interrupted() {
        let mut slot = Slot {
            x: 450.,
            y: 140.,
            width: 450.,
            height: 370.,
        };
        let mut route = Route::Home;

        for (next, wings) in [
            (Route::Resources, Wings::resources(1440., 1.)),
            (Route::Multiplayer, Wings::multiplayer(1440., 1.)),
            (Route::Settings, Wings::settings(1440., 1.)),
            (Route::Resources, Wings::resources(1440., 1.)),
        ] {
            let end = if next == Route::Settings {
                wings.settings_slot(1440., 900.)
            } else {
                wings.slot(1440., 900.)
            };
            let path = Path::new(Some(slot), route, next, None);
            assert_eq!(path.sample(Duration::ZERO).frame(end), slot);
            assert_eq!(path.sample(CAMERA - ENTRY / 2).content, 0.5);
            assert_eq!(path.sample(CAMERA).content, 1.);
            assert_eq!(path.sample(CAMERA).frame(end), end);

            slot = path.sample(CAMERA / 3).frame(end);
            route = next;
        }
    }

    #[test]
    fn island_follows_an_arc_without_resizing_even_when_reversed() {
        for (w, h) in [(1060., 1100.), (1280., 720.), (1440., 900.), (1920., 1080.)] {
            let (home, library) = island_slots(Layout::new(w, h, 1., false));
            let path = Path::new(Some(home), Route::Home, Route::Instances, None);
            let pose = path.sample(CROSSING / 3);
            let turn = pose.frame(library);
            let t = (turn.x - home.x) / (library.x - home.x);

            assert_eq!(library.span(), home.span());
            assert_eq!(turn.span(), home.span());
            for scale in [1., 1.25, 1.5, 2.] {
                assert_eq!(library.buffer(scale), home.buffer(scale));
                assert_eq!(turn.buffer(scale), home.buffer(scale));
            }
            assert!(turn.y > home.y + t * (library.y - home.y) + 20.);
            assert!(library.center()[0] * 2. >= library.span() - 0.01);
            let back = Path::new(Some(turn), Route::Instances, Route::Home, Some(pose));
            assert_eq!(back.sample(Duration::ZERO).frame(home), turn);
            assert_eq!(back.sample(CROSSING * 3 / 4).frame(home), home);

            let reversed = back.sample(CROSSING / 4);
            let reference = FlightPose {
                movement: reversed.across.unwrap(),
                ..pose
            }
            .frame(library);
            let point = reversed.frame(home);
            assert!((point.x - reference.x).abs() < 0.001);
            assert!((point.y - reference.y).abs() < 0.001);
        }
    }

    #[test]
    fn phone_pages_give_the_width_to_their_content() {
        for free in 560..=1080 {
            let free = free as f32;
            let (rail, body) = phone_settings(free);
            assert!((rail + body + 16. - free).abs() < 0.01);
            assert!(rail >= 156. && body >= 376.);

            let list = phone_resources(free);
            assert!(list >= 469. && free - list >= 72.);

            // The scene keeps 28 px of air beside the room controls.
            let room = phone_multiplayer(free);
            assert!(room >= 315. && free - room - 28. >= 217.);
        }
    }

    #[test]
    fn resources_keep_the_pond_beside_the_list_at_every_scale() {
        for (width, inset, river) in [(880., 18., 92.), (1440., 40., 361.6), (1920., 40., 440.)] {
            for scale in [1., 1.25, 1.5, 2.] {
                let wings = Wings::resources(width * scale, scale);
                let edge = (wings.inset + wings.left) / scale;
                let slot = wings.slot(width * scale, 480. * scale);
                let center = slot.center()[0] / scale;

                assert_eq!(wings.inset / scale, inset);
                assert!((width - edge - river).abs() < 0.01);
                assert!(center > edge + river * 0.34 && center < width - inset);
            }
        }
    }

    #[test]
    fn settings_scene_stays_below_the_title_and_clear_of_the_controls() {
        for scale in [0.8, 1., 1.25, 1.5] {
            for (w, h) in [(1180., 640.), (1280., 720.), (1440., 900.), (2560., 1440.)] {
                let (width, height) = (w * scale, h * scale);
                let wings = Wings::settings(width, scale);
                let slot = wings.settings_slot(width, height);
                let edge = width - wings.inset - wings.right;

                assert!(wings.right >= 660. * scale);
                assert!(slot.width > 0. && slot.x > 0.);
                assert!(slot.y > height * 0.40);
                assert!(slot.y + slot.height < height);
                assert!(slot.x + slot.width <= edge - 11. * scale);
            }
        }
    }

    #[test]
    fn launch_camera_tracks_the_inspector_above_the_progress_strip() {
        for (w, h) in [(540., 260.), (800., 360.), (1280., 720.)] {
            for scale in [0.8, 1., 1.25] {
                let mut wings = Wings::new(w * scale, scale);
                wings.left = 0.;
                let room = w - 2. * wings.inset / scale;
                let sheet = AppShell::launch_inspector_width(room) * scale;

                for shot in [Shot::Cabin, Shot::Panorama] {
                    let mut last_x = w * scale;
                    for amount in [0., 0.5, 1.] {
                        wings.right = sheet * amount;
                        let slot = wings.launch_slot(w * scale, h * scale, shot, amount);
                        assert_eq!(slot.width == slot.height, shot == Shot::Panorama);
                        let [x, y] = slot.center();

                        assert!(x > wings.inset && x < last_x);
                        assert!(x < w * scale - wings.right - wings.inset);
                        assert!(y > 0. && y < (h - 100.) * scale);
                        last_x = x;
                    }
                }
            }
        }
    }

    #[test]
    fn subject_stays_centered_between_panels() {
        type Split = fn(f32, f32) -> Wings;
        let pages: [Split; 4] = [
            Wings::new,
            Wings::resources,
            Wings::accounts,
            Wings::multiplayer,
        ];

        for (w, h) in [(1180., 640.), (1280., 720.), (1440., 900.), (2560., 1440.)] {
            for (scale, page) in [1., 1.25].into_iter().flat_map(|s| pages.map(|p| (s, p))) {
                let (w, h) = (w * scale, h * scale);
                let wings = page(w, scale);
                let slot = wings.slot(w, h);
                let start = wings.inset + wings.left;
                let end = w - wings.inset - wings.right;

                assert!(end - start >= 199. * scale);
                assert!((slot.center()[0] - (start + end) * 0.5).abs() < 0.1);
                assert!(slot.x <= 0.1 && slot.x + slot.width >= w - 0.1);
            }
        }
    }
}
