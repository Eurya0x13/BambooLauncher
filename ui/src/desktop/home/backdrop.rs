//! The home landscape continues behind the pages that stand on a scene.
//! Moving between them moves the camera. Plain pages fade in over the scene.
use super::*;
use crate::design_system::{Curve, sized_icon, tokens::*};
use crate::desktop::catalog::ResourceKind;
use crate::desktop::widgets::menu;
use bamboo_ui_home::motion::Slot;
use gpui_kit::StyledImage as _;
use gpui_kit::{MouseButton, linear_color_stop, linear_gradient, rgb};

const MIN_WIDTH: f32 = 1180.;
const MIN_HEIGHT: f32 = 640.;
const TIDE: Duration = Duration::from_millis(440);
const ENTRY: Duration = Duration::from_millis(460);

/// The page that a scene carries. Tabs and dialogs do not change it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Set {
    Instance(ItemId),
    Launch(ItemId),
    Resources,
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
    sky: Div,
    shade: Div,
}

/// The light workspace and the dark scene take turns through one shared fade.
#[derive(Default)]
pub(in crate::desktop) struct Tide {
    current: Option<Scenery>,
    last: Option<Scenery>,
    turned: Option<Instant>,
    entered: Option<Instant>,
    from: Option<Hsla>,
}

fn phase(since: Option<Instant>, length: Duration, cx: &App) -> f32 {
    match since {
        Some(at) if !cx.reduce_motion() => {
            rise((at.elapsed().as_secs_f32() / length.as_secs_f32()).min(1.))
        }
        _ => 1.,
    }
}

/// Phone settings use the whole width. The form takes all that the rail leaves.
fn phone_settings(free: f32) -> (f32, f32) {
    let rail = (free * 0.28).clamp(168., 240.);
    (rail, free - rail - 16.)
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
        Self::split(width, scale, |free| {
            (
                (free * 0.456).clamp(540., 700.),
                (free * 0.265).clamp(320., 420.),
            )
        })
    }

    fn accounts(width: f32, scale: f32) -> Self {
        Self::split(width, scale, |free| {
            (340., (free * 0.324).clamp(380., 480.))
        })
    }

    fn multiplayer(width: f32, scale: f32) -> Self {
        Self::split(width, scale, |free| {
            let side = (free * 0.324).clamp(380., 480.);
            (side, side)
        })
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

    #[cfg(target_os = "android")]
    pub(in crate::desktop) fn mobile_stage_fits(&self, window: &Window) -> bool {
        let (_, _, w, h) = crate::desktop::app_shell::mobile_viewport(window);
        let scale = self.appearance.ui_scale();
        w > h && w >= BREAKPOINT_LANDSCAPE_WIDTH * scale && h >= BREAKPOINT_LANDSCAPE_HEIGHT * scale
    }

    fn scenery(&self, window: &Window, cx: &Context<Self>) -> Option<Scenery> {
        // On a phone the island would take its space from the settings form.
        let plain = cfg!(target_os = "android") || self.appearance.has_backdrop();
        if self.route == Route::Settings && plain {
            return None;
        }

        if !self.fits_stage(window) {
            return None;
        }

        let width = f32::from(window.viewport_size().width);
        let scale = self.appearance.ui_scale();
        let backdrop = |target: Option<&Instance>, fallback: World| {
            target
                .or_else(|| self.home_current())
                .map(landscape)
                .unwrap_or(fallback)
        };

        let (set, world, shot, wings) = match self.route {
            Route::Launch(id) if self.game_launch.session(id).is_some() => {
                let mut wings = Wings::new(width, scale);
                wings.left = 0.;
                wings.right = 380. * scale * self.launch_disclosure();
                let shot = if self.appearance.has_backdrop() {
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
                Wings::new(width, scale),
            ),
            Route::Resources => (
                Set::Resources,
                backdrop(
                    // Packs create a new instance. Ignore the hidden installation target.
                    if self.resources.kind == ResourceKind::Pack {
                        None
                    } else {
                        self.resources.target(&self.library, cx)
                    },
                    World::Spruce,
                ),
                Shot::Pond,
                Wings::resources(width, scale),
            ),
            Route::Multiplayer => (
                Set::Multiplayer,
                backdrop(
                    self.multiplayer_instance(cx)
                        .and_then(|id| self.library.instance(id)),
                    World::Sakura,
                ),
                Shot::Cabin,
                Wings::multiplayer(width, scale),
            ),
            Route::Accounts | Route::Skins => (
                Set::Accounts,
                backdrop(None, World::Frost),
                Shot::Cabin,
                Wings::accounts(width, scale),
            ),
            Route::Settings => (
                Set::Settings,
                backdrop(None, World::Spruce),
                Shot::Cabin,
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

    /// Match the chrome to the page before any of its colors are read.
    pub(in crate::desktop) fn update_stage(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Scenery> {
        self.update_launch_display(window, cx);
        let next = self.scenery(window, cx);
        let staged = next.is_some();
        let changed = next.map(|s| s.set) != self.home.tide.current.map(|s| s.set);

        if self.appearance.staged != staged {
            self.home.tide.from = Some(crate::design_system::palette(cx).canvas);
            self.home.tide.turned = Some(Instant::now());
            self.appearance.staged = staged;
            self.apply_theme(window, cx);
        }

        if changed {
            self.home.tide.entered = Some(Instant::now());

            // A quick return can reuse the outgoing scene and its manually chosen shot.
            if matches!(next.map(|s| s.set), Some(Set::Instance(_))) {
                self.home.framed = None;
            }
        }

        if let Some(scenery) = next {
            self.home.tide.last = Some(scenery);
        }

        self.home.tide.current = next;
        let turning = phase(self.home.tide.turned, TIDE, cx) < 1.;
        if turning || staged && self.entry(cx) < 1. {
            window.request_animation_frame();
        }

        if !staged && !turning && self.route != Route::Home {
            self.release_scene(window, cx);
        }

        next
    }

    /// Progress of the panels that arrive beside a new scene.
    pub(in crate::desktop) fn entry(&self, cx: &App) -> f32 {
        phase(self.home.tide.entered, ENTRY, cx)
    }

    /// The color that the previous page leaves below the incoming scene.
    pub(in crate::desktop) fn tide_canvas(&self, cx: &App) -> Hsla {
        let canvas = crate::design_system::palette(cx).canvas;
        let turning = phase(self.home.tide.turned, TIDE, cx) < 1.;

        match self.home.tide.from {
            Some(from) if turning && self.appearance.staged => from,
            _ => canvas,
        }
    }

    /// A plain page that follows a scene surfaces while the scene sinks.
    pub(in crate::desktop) fn surfacing(&self, cx: &App) -> f32 {
        if self.appearance.staged {
            return 1.;
        }

        let t = phase(self.home.tide.turned, TIDE, cx);
        t * t
    }

    /// Panels slide in from their own side. The subject keeps its place.
    pub(in crate::desktop) fn enter_from(&self, panel: Div, side: f32, cx: &App) -> Div {
        let t = self.entry(cx);

        div()
            .absolute()
            .inset_0()
            .left(px(side * 30. * (1. - t)))
            .right(px(-side * 30. * (1. - t)))
            .opacity(t)
            .child(panel)
    }

    /// Keep the old scene below a plain page until that page has faded in.
    pub(in crate::desktop) fn departing_scene(&self, cx: &App) -> Option<Div> {
        let scenery = self.home.tide.last?;
        let rest = 1. - phase(self.home.tide.turned, TIDE, cx);
        if self.appearance.staged || rest <= 0. {
            return None;
        }

        let wash = self.scene_wash(scenery.wings);
        let layer = div().absolute().inset_0().overflow_hidden().opacity(rest);
        if self.route == Route::Home {
            return Some(layer.child(wash.sky));
        }

        Some(
            layer
                .child(wash.sky)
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

        if self.home.scene.read(cx).visible() {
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
        let size = window.viewport_size();
        let (width, height) = (f32::from(size.width), f32::from(size.height));
        let panels = if self.entry(cx) >= 1. {
            use crate::desktop::staging::{BOTTOM, RESOURCE_HEAD, TOP};

            let resources = scenery.set == Set::Resources;
            let head = if resources { RESOURCE_HEAD } else { 0. };
            // Stay inside the rounded corners and the antialiased panel stroke.
            let inset = 20. * wings.scale;
            let top = home.header + (TOP + head) * wings.scale + inset;
            let panel = |x: f32, w: f32| Slot {
                x: (x + inset) / width,
                y: top / height,
                width: (w - 2. * inset) / width,
                height: (height - top - BOTTOM * wings.scale - inset) / height,
            };
            let right = matches!(
                scenery.set,
                Set::Instance(_) | Set::Resources | Set::Settings
            );

            [
                resources.then(|| panel(wings.inset, wings.left)),
                right.then(|| panel(width - wings.inset - wings.right, wings.right)),
            ]
        } else {
            [None; 2]
        };

        let mut wide = match scenery.set {
            Set::Settings => wings.settings_slot(width, height),
            _ => wings.slot(width, height),
        };
        if matches!(scenery.set, Set::Launch(_)) {
            wide.y = 0.;
            if self.appearance.has_backdrop() {
                wide.width = height * 0.72;
                wide.height = wide.width;
                wide.x = (width - wide.width) * 0.5 - wings.right * 0.28;
                wide.y = height * 0.38 - wide.height * 0.5;
            }
        }
        let placement = Placement {
            home: Slot {
                y: home.stage.y + home.header,
                ..home.stage
            },
            wide,
            full: true,
            backdrop: true,
            flight: None,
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
        };
        let scene = self.home.scene.read(cx);
        let same = scene.visible() && scene.world() == world;
        let ready = scene.ready(world);

        if self.home.framed != Some((world, shot)) && (!same || ready) {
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

        let t = phase(self.home.tide.turned, TIDE, cx);
        let wash = self.scene_wash(wings);

        div()
            .absolute()
            .inset_0()
            .overflow_hidden()
            .child(wash.sky.opacity(t))
            .child(self.home.scene.clone())
            .child(wash.shade.opacity(t))
    }

    fn scene_wash(&self, wings: Wings) -> Wash {
        let night = self.home.lighting.frame.thumbnail;
        let sky = Hsla::from(rgb(0xd5e4de)).blend(Hsla::from(rgb(0x0a1114)).opacity(night));
        let shade = self.home.lighting.frame.colors.canvas;
        if matches!(self.home.tide.last.map(|s| s.set), Some(Set::Launch(_))) {
            let layer = || div().absolute().inset_0();
            let sky = layer()
                .bg(sky)
                .children(self.appearance.backdrop().map(|(image, opacity)| {
                    gpui_kit::img(image)
                        .size_full()
                        .object_fit(gpui_kit::ObjectFit::Cover)
                        .opacity(opacity)
                }))
                .child(layer().bg(shade.opacity(0.62)));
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
                        .top_0()
                        .left_0()
                        .w_full()
                        .h(px(110. * wings.scale))
                        .bg(edge(0.86, 0.)),
                )
                .child(
                    div()
                        .absolute()
                        .bottom_0()
                        .left_0()
                        .w_full()
                        .h(px(445. * wings.scale))
                        .bg(linear_gradient(
                            180.,
                            linear_color_stop(shade.opacity(0.), 0.),
                            linear_color_stop(shade.opacity(0.96), 0.68),
                        )),
                );
            return Wash { sky, shade };
        }
        // Keep the category strip readable over both sunlit water and night scenery.
        let categories = self.home.tide.last.is_some_and(|s| s.set == Set::Resources);
        let (height, fade) = if categories {
            (195., 0.53)
        } else {
            (120., 0.26)
        };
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
                    .w(px(170. * wings.scale))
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
            sky: layer().bg(sky),
            shade,
        }
    }

    /// Names the current shot and offers the others, below the subject.
    pub(in crate::desktop) fn scene_lens(&self, id: ItemId, cx: &Context<Self>) -> AnyElement {
        let world = self.library.instance(id).map(landscape).unwrap_or_default();
        let labels = self.shot_labels(world, cx);
        let shot = self.home.scene.read(cx).rig().shot;
        let label = labels[shot as usize];
        let c = self.home.lighting.frame.colors;
        let owner = cx.weak_entity();
        let trigger = Button::animated("scene-lens", label, 240, move |f| {
            TEXT_LABEL
                .apply(row())
                .relative()
                .top(px(f.depth))
                .gap(SPACE_S2)
                .h(ui_length(px(38.)))
                .px(SPACE_S3)
                .bg(c.surface.blend(c.surface_hover.opacity(f.hover)))
                .g2(Curve::Control)
                .text_color(c.text)
                .child(sized_icon(IconName::Camera, ICON_INLINE))
                .child(label)
                .child(sized_icon(IconName::ChevronDown, ICON_INLINE))
        });

        menu::attach(
            "scene-lens-menu",
            trigger,
            MouseButton::Left,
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
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
