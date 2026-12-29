// SPDX-License-Identifier: Apache-2.0
//! Use the shared G2 outline for the track and its focus ring. The round handle
//! stretches continuously using MochiContinuity and Kyant Capsule's G2Continuity.
use super::*;
use gpui_kit::Background;
use std::f32::consts::{FRAC_1_SQRT_2, SQRT_2};

#[derive(Clone, Copy)]
pub(super) struct Capsule {
    pub center: Point<Pixels>,
    pub width: f32,
    pub height: f32,
    pub sx: f32,
    pub sy: f32,
}

impl Capsule {
    pub fn at(self, x: f32, y: f32) -> Point<Pixels> {
        self.center + point(px(x * self.sx), px(y * self.sy))
    }

    pub fn inset(self, amount: f32) -> Self {
        Self {
            width: self.width - amount * 2.,
            height: self.height - amount * 2.,
            ..self
        }
    }

    pub fn paint_track(self, color: impl Into<Background>, stroke: f32, window: &mut Window) {
        let mut path = PathBuilder::fill();
        self.track_contour(&mut path);
        if stroke > 0. {
            // Even-odd fill keeps the inner border under the same two-axis transform.
            self.inset(stroke).track_contour(&mut path);
        }
        if let Ok(shape) = path.build() {
            window.paint_path(shape, color);
        }
    }

    fn track_contour(self, path: &mut PathBuilder) {
        let mut first = true;
        Curve::trace_pill(self.width, self.height, |x, y| {
            if first {
                path.move_to(self.at(x, y));
                first = false;
            } else {
                path.line_to(self.at(x, y));
            }
        });
        path.close();
    }

    pub fn paint_thumb(self, color: Background, window: &mut Window) {
        let mut path = PathBuilder::fill();
        self.thumb_contour(&mut path);
        if let Ok(shape) = path.build() {
            window.paint_path(shape, color);
        }
    }

    fn thumb_contour(self, path: &mut PathBuilder) {
        let radius = self.height * 0.5;
        let run = self.width * 0.5 - radius;
        let radii = point(px(radius * self.sx), px(radius * self.sy));
        if run <= 0. {
            path.move_to(self.at(-radius, 0.));
            path.arc_to(radii, px(0.), false, true, self.at(radius, 0.));
            path.arc_to(radii, px(0.), false, true, self.at(-radius, 0.));
            path.close();
            return;
        }

        let [extension, first, second, arc] = shoulder(radius, run);
        for side in [1., -1.] {
            let at = |x: f32, y: f32| self.at(side * (run + x), side * y);
            let start = at(-extension, -radius);
            if side > 0. {
                path.move_to(start);
            } else {
                path.line_to(start);
            }
            path.cubic_bezier_to(at(arc, -arc), at(first, -radius), at(second, -radius));
            path.arc_to(radii, px(0.), false, true, at(arc, arc));
            path.cubic_bezier_to(
                at(-extension, radius),
                at(second, radius),
                at(first, radius),
            );
        }
        path.close();
    }
}

/// G2ContinuityProfile.Capsule has a 45° join and zero curvature at the straight end.
/// Short faces taper the extension and curvature toward the circle profile.
fn shoulder(radius: f32, run: f32) -> [f32; 4] {
    let full = 0.5286651 * 0.75 * radius;
    let part = (run / full).min(1.);
    let curvature = 1. + 0.0732051 * part;
    let tangent = SQRT_2 - 1.;
    let control = tangent - 1.5 * curvature * tangent * tangent * SQRT_2;
    [
        run.min(full),
        radius * control,
        radius * tangent,
        radius * FRAC_1_SQRT_2,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shoulder_meets_the_arc_tangentially_and_never_crosses_the_midpoint() {
        for run in [0.1, 1., 10.] {
            let [ext, a, b, arc] = shoulder(16., run);
            assert!(ext <= run && a > 0. && a < b && b < arc);
            assert!((arc - b - (16. - arc)).abs() < 1e-5);
        }
        assert!((shoulder(16., 10.)[0] - 6.343981).abs() < 1e-5);
    }
}
