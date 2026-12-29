use super::*;
use crate::design_system::tokens::*;
use bamboo_ui_home::{motion::Slot, stage::Flight};

pub(in crate::desktop::home) const ENTRY: Duration = Duration::from_millis(160);
pub(super) const CAMERA: Duration = bamboo_ui_home::motion::SCENE_DURATION;

/// The page that a scene carries. Tabs and dialogs do not change it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Set {
    Launch(ItemId),
    Resources,
    Multiplayer,
}

/// The camera and panels are laid out before the page resolves its landscape.
#[derive(Clone, Copy)]
pub(in crate::desktop) struct Scenery {
    pub(super) set: Set,
    pub(super) shot: Shot,
    pub wings: Wings,
}

/// Scene transitions use one reversible fade above the shared canvas.
#[derive(Default)]
pub(in crate::desktop) struct Tide {
    pub(super) current: Option<Scenery>,
    pub(super) last: Option<Scenery>,
    pub(super) turned: Option<Instant>,
    pub(super) entered: Option<Instant>,
    pub(super) fade: Option<Spring>,
    pub(super) wash_opacity: f32,
    pub(super) route: Option<Route>,
    pub(super) flight: Option<(Instant, Path)>,
    pub(super) pose: Option<FlightPose>,
}

#[derive(Clone, Copy)]
pub(super) struct Path {
    pub(super) start: Option<Slot>,
    pub(super) phone_fit: f32,
}

#[derive(Clone, Copy)]
pub(super) struct FlightPose {
    pub(super) start: Option<Slot>,
    pub(super) phone_fit: f32,
    pub(super) phase: f32,
    pub(super) movement: f32,
    pub(super) content: f32,
}

impl Path {
    pub(super) fn sample(self, elapsed: Duration, touch: bool) -> FlightPose {
        use crate::design_system::spring_phase;

        let phase = (elapsed.as_secs_f32() / CAMERA.as_secs_f32()).min(1.);
        let movement = spring_phase(phase);
        let content = if touch {
            // Keep touch controls visible from the first frame, including on reversal.
            let time = elapsed.as_secs_f32() / 0.20;
            0.1 + 0.9 * spring_phase(time)
        } else {
            let delay = CAMERA - ENTRY;
            spring_phase(elapsed.saturating_sub(delay).as_secs_f32() / ENTRY.as_secs_f32())
        };

        FlightPose {
            start: self.start,
            phone_fit: self.phone_fit,
            phase,
            movement,
            content,
        }
    }
}

impl FlightPose {
    pub(super) fn flight(self, target: Slot, phone: bool) -> Flight {
        Flight {
            slot: self.frame(target),
            phase: self.phase,
            phone_fit: self.phone_fit + (f32::from(phone) - self.phone_fit) * self.movement,
        }
    }

    pub(super) fn frame(self, end: Slot) -> Slot {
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

        Slot {
            x: mix(x, u) - width * 0.5,
            y: mix(y, v) - height * 0.5 + bow * 4. * t * (1. - t),
            width,
            height,
        }
    }
}

/// The home island. A wide page keeps it clear of the summary.
pub(in crate::desktop::home) fn home_slot(home: Layout) -> Slot {
    let mut hero = home.stage;
    if home.width >= BREAKPOINT_LIBRARY_SCENE * home.scale {
        let height = hero.height.min(home.width * 0.31);
        hero.y += (hero.height - height) * 0.5;
        hero.height = height;
    }
    hero.y += home.header;
    hero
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
        Self::split(width, scale, false, |free| {
            (340., (free * 0.47).clamp(480., 640.))
        })
    }

    fn split(width: f32, scale: f32, compact: bool, sides: impl FnOnce(f32) -> (f32, f32)) -> Self {
        let w = width / scale;
        let inset = if compact {
            compact_gutter(w)
        } else {
            regular_gutter(w)
        };
        let (left, right) = sides(w - inset * 2.);

        Self {
            inset: inset * scale,
            left: left * scale,
            right: right * scale,
            scale,
        }
    }

    /// The market and the multiplayer lounge use the same two columns.
    pub(in crate::desktop) fn scene_width(self, width: f32) -> f32 {
        (self.gap(width) - logical::SPACE_S7 * self.scale).max(1.)
    }

    /// Keep the projected scene below the target action, even when the rail names the page.
    pub(in crate::desktop) fn scene_slot(self, chrome: Layout) -> Slot {
        let top = crate::desktop::staging::stage_top(chrome.compact) + f32::from(BUTTON_LARGE);
        let bottom = crate::desktop::staging::stage_bottom(chrome.compact);
        Slot {
            x: self.inset,
            y: top * self.scale,
            width: self.scene_width(chrome.width),
            height: (chrome.height - chrome.header - (top + bottom) * self.scale).max(1.),
        }
    }

    pub(super) fn scene_list(width: f32, scale: f32, compact: bool) -> Self {
        Self::split(width, scale, compact, |free| {
            let list = if compact {
                (free * 0.5).clamp(315., 520.)
            } else {
                (free * 0.39).clamp(378., 560.)
            };
            (0., list)
        })
    }

    /// The width that stays open for the subject.
    pub fn gap(self, width: f32) -> f32 {
        width - self.inset * 2. - self.left - self.right
    }

    /// Keep the focal point out of the progress strip as the available height shrinks.
    pub(super) fn launch_slot(self, width: f32, height: f32, shot: Shot, disclosure: f32) -> Slot {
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
    pub(super) fn slot(self, width: f32, height: f32) -> Slot {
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
