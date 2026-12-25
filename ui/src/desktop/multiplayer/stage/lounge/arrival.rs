//! An arriving player's portrait crosses from the roster to its projected head.
//! The curve is drawn in window coordinates, including both scroll and DPI scaling.
use gpui_kit::{
    Bounds, Div, Hsla, ParentElement as _, PathBuilder, Pixels, Point, RenderImage, Styled as _,
    Window, canvas, div, fill, point, px, size,
};
use std::{
    cell::Cell,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use crate::design_system::spring_phase;

pub(super) type Origin = Rc<Cell<Option<Point<Pixels>>>>;

const TRAVEL: f32 = 0.54;
const SWITCH: Duration = Duration::from_millis(365);
const LAND: f32 = 0.21;
const CROSSFADE: f32 = 0.07;

#[derive(Clone, Copy)]
pub(super) enum Arrival {
    Present,
    Switch(usize),
    Join(f32),
}

impl Arrival {
    /// The two ends of the spring are symmetric. Reversing midway retraces the
    /// same position without jumping to the other end of the bench.
    pub(super) fn switch_start(self, to: usize, since: Instant, now: Instant) -> Instant {
        if matches!(self, Self::Switch(from) if from == to) {
            now - SWITCH.saturating_sub(now.saturating_duration_since(since))
        } else {
            now
        }
    }

    /// Return the landing progress and the optional portrait in transit.
    pub(super) fn sample(self, elapsed: f32, reduced: bool) -> (f32, Option<Flight>) {
        if reduced {
            return (1., None);
        }
        match self {
            Self::Present => (1., None),
            Self::Switch(_) => (spring_phase(elapsed / SWITCH.as_secs_f32()), None),
            Self::Join(delay) => {
                let t = elapsed - delay;
                let landed = (t - TRAVEL + CROSSFADE) / LAND;
                let settle = spring_phase(landed.clamp(0., 1.));
                let flight = (0.0..TRAVEL + CROSSFADE).contains(&t).then(|| {
                    let p = (t / TRAVEL).min(1.);
                    Flight {
                        progress: p * p * (3. - 2. * p),
                        opacity: (t / 0.08).min(1.) * (1. - settle).clamp(0., 1.),
                    }
                });

                (settle, flight)
            }
        }
    }
}

pub(super) struct Flight {
    progress: f32,
    opacity: f32,
}

impl Flight {
    pub(super) fn draw(
        self,
        source: Origin,
        head: [f32; 2],
        face: Arc<RenderImage>,
        ink: Hsla,
        slot: usize,
    ) -> Div {
        div().absolute().inset_0().opacity(self.opacity).child(
            canvas(
                |_, _, _| (),
                move |area, _, window: &mut Window, _| {
                    let w = area.size.width;
                    let h = area.size.height;
                    let origin = area.origin;
                    let start = source
                        .get()
                        .filter(|p| p.y >= origin.y && p.y < area.bottom() && p.x >= area.right())
                        .unwrap_or(origin + point(w * 0.97, h * 0.30));
                    let end = origin + point(w * head[0], h * head[1]);
                    let rise = h * (0.24 + 0.06 * (slot % 3) as f32);
                    let arc = |t: f32| {
                        start + (end - start) * t - point(px(0.), rise * (4. * t * (1. - t)))
                    };
                    let unit = (w / 768.).clamp(px(0.7), px(1.4));
                    let p = self.progress;
                    // A tapering trail is easier to read over both snow and dark roof tiles.
                    for (color, stroke) in [(ink.opacity(0.54), 4.), (gpui_kit::white(), 1.65)] {
                        let mut path = PathBuilder::stroke(unit * stroke);
                        let from = (p - 0.58).max(0.);
                        path.move_to(arc(from));
                        for i in 1..=36 {
                            path.line_to(arc(from + (p - from) * i as f32 / 36.));
                        }
                        if let Ok(path) = path.build() {
                            window.paint_path(path, color);
                        }
                    }
                    let at = arc(p);
                    let r = unit * (16. + 6. * (p * std::f32::consts::PI).sin());
                    let rect = |r| Bounds::new(at - point(r, r), size(r * 2., r * 2.));
                    let outer = rect(r + unit * 2.);
                    window.paint_quad(fill(outer, gpui_kit::white()).corner_radii(unit * 8.));
                    let dest = rect(r);
                    let _ = window.paint_image(dest, dest, (unit * 6.).into(), face, 0, false);
                },
            )
            .absolute()
            .inset_0(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reversing_a_pose_is_continuous() {
        let start = Instant::now();
        let forward = Arrival::Switch(0);
        for ms in [1, 38, 96, 174, 219, 310, 365] {
            let now = start + Duration::from_millis(ms);
            let reverse = forward.switch_start(0, start, now);
            let p = forward.sample((now - start).as_secs_f32(), false).0;
            let q = Arrival::Switch(1)
                .sample((now - reverse).as_secs_f32(), false)
                .0;
            assert!((p + q - 1.).abs() < 0.0001);
        }
    }

    #[test]
    fn a_new_player_arrives_once_even_when_members_are_staggered() {
        let a = Arrival::Join(0.10);
        let (before, face) = a.sample(0.04, false);
        assert_eq!(before, 0.);
        assert!(face.is_none());
        assert!(a.sample(0.32, false).1.is_some());
        for (time, reduced) in [(1., false), (0., true)] {
            let (landed, face) = a.sample(time, reduced);
            assert_eq!(landed, 1.);
            assert!(face.is_none());
        }
        assert!(Arrival::Present.sample(0., false).1.is_none());
    }
}
