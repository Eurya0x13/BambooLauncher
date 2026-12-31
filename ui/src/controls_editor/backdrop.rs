//! Static visual references from LayoutEditorActivity's PreviewBackdropView.
//! The board above this canvas owns the contacts, alignment grid and reticle.
use crate::design_system::tokens::{Palette, STROKE_DIVIDER, logical};
use gpui_kit::{
    Bounds, Hsla, IntoElement, PathBuilder, Pixels, Point, Styled as _, Window, canvas, fill,
    linear_color_stop, linear_gradient, point, px, size,
};

pub(super) fn backdrop(testing: bool, colors: Palette) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let width = f32::from(bounds.size.width);
            let height = f32::from(bounds.size.height);
            if width <= 0. || height <= 0. {
                return;
            }
            let scene = Scene {
                origin: bounds.origin,
                width,
                height,
                focal: (width * 0.53).min(height * 0.94),
            };
            if testing {
                scene.range(colors, window);
            } else {
                scene.layout(colors, window);
            }
        },
    )
    .absolute()
    .inset_0()
}

struct Scene {
    origin: Point<Pixels>,
    width: f32,
    height: f32,
    focal: f32,
}

impl Scene {
    fn at(&self, x: f32, y: f32) -> Point<Pixels> {
        self.origin + point(px(x), px(y))
    }

    fn rect(&self, l: f32, t: f32, r: f32, b: f32) -> Bounds<Pixels> {
        Bounds::new(self.at(l, t), size(px(r - l), px(b - t)))
    }

    fn layout(&self, colors: Palette, window: &mut Window) {
        let end = colors.canvas.blend(colors.accent.opacity(0.13));
        let angle = 180. - (self.width * 0.45).atan2(self.height).to_degrees();
        let gradient = linear_gradient(
            angle,
            linear_color_stop(colors.canvas, 0.),
            linear_color_stop(end, 1.),
        );
        window.paint_quad(fill(self.rect(0., 0., self.width, self.height), gradient));

        // Nine reference slots only. They never claim touches from HUD controls.
        let slot = (logical::ICON_LARGE + 2. * logical::STROKE_DIVIDER).min(self.width / 14.);
        let bottom = self.height - logical::SPACE_COMPACT;
        let top = bottom - slot;
        if top < 0. {
            return;
        }
        let left = (self.width - 9. * slot) * 0.5;
        let mut lines = PathBuilder::stroke(STROKE_DIVIDER);
        for y in [top, bottom] {
            lines.move_to(self.at(left, y));
            lines.line_to(self.at(left + 9. * slot, y));
        }
        for i in 0..=9 {
            let x = left + i as f32 * slot;
            lines.move_to(self.at(x, top));
            lines.line_to(self.at(x, bottom));
        }
        if let Ok(path) = lines.build() {
            window.paint_path(path, colors.text_muted.opacity(0.42));
        }
    }

    // A level camera at 1.6 world units. The vanishing point coincides with
    // the board's reticle even when the window has asymmetric safe insets.
    fn x(&self, side: f32, depth: f32) -> f32 {
        self.width * 0.5 + self.focal * side / depth
    }

    fn y(&self, height: f32, depth: f32) -> f32 {
        self.height * 0.5 + self.focal * (1.6 - height) / depth
    }

    fn range(&self, colors: Palette, window: &mut Window) {
        let dark = colors.canvas.l < 0.5;
        let blue = |amount| colors.canvas.blend(colors.info.opacity(amount));
        let horizon = self.height * 0.5;
        let sky = blue(if dark { 0.17 } else { 0.46 });
        let haze = blue(if dark { 0.52 } else { 0.08 });
        let wall = blue(if dark { 0.28 } else { 0.23 });
        let floor = wall.blend(colors.text.opacity(if dark { 0.12 } else { 0.27 }));
        let ground = if dark { blue(0.14) } else { floor };
        for (top, bottom, start, end) in [
            (0., horizon, sky, haze),
            (horizon, self.height, wall, ground),
        ] {
            let gradient = linear_gradient(
                180.,
                linear_color_stop(start, 0.),
                linear_color_stop(end, 1.),
            );
            window.paint_quad(fill(self.rect(0., top, self.width, bottom), gradient));
        }

        let far = 16.;
        let base = self.y(0., far);
        let top = self.y(5., far);
        window.paint_quad(fill(self.rect(0., top, self.width, base), wall));
        let rim = top + 2. * logical::STROKE_DIVIDER;
        window.paint_quad(fill(self.rect(0., top, self.width, rim), haze));

        // Clip each ray before tessellation. Projecting the full near plane
        // would make the path bounds dozens of times wider than the viewport.
        let mut lines = PathBuilder::stroke(STROKE_DIVIDER * 0.55);
        for i in -24..=24 {
            let side = i as f32;
            let edge = self.x(side, far);
            if !(0. ..=self.width).contains(&edge) {
                continue;
            }
            let near = 1_f32
                .max(self.focal * side.abs() / (self.width * 0.5))
                .max(self.focal * 1.6 / horizon);
            lines.move_to(self.at(edge, top));
            lines.line_to(self.at(edge, base));
            lines.line_to(self.at(self.x(side, near), self.y(0., near)));
        }
        let wall_rows = (0..5).map(|i| self.y(i as f32, far));
        let floor_rows = (1..16).map(|i| self.y(0., i as f32));
        for y in wall_rows.chain(floor_rows).filter(|y| *y <= self.height) {
            lines.move_to(self.at(0., y));
            lines.line_to(self.at(self.width, y));
        }
        if let Ok(path) = lines.build() {
            window.paint_path(path, colors.text.opacity(0.12));
        }

        let front = blue(if dark { 0.42 } else { 0.12 });
        let side = if dark { blue(0.21) } else { ground };
        let lid = if dark { blue(0.64) } else { colors.surface };
        // Far to near, leaving the center lane open for aiming.
        for (left, right, near, far, height) in [
            (-9., -6., 12., 15., 5.5),
            (5., 8., 11., 15., 4.5),
            (-4., -1., 10., 13., 1.1),
            (2., 4., 9., 11., 1.8),
            (-6., -3., 6., 9., 2.3),
            (4., 7., 5., 8., 1.25),
            (-3., -1.6, 4., 5.5, 0.8),
        ] {
            let l = self.x(left, near);
            let r = self.x(right, near);
            let t = self.y(height, near);
            let b = self.y(0., near);
            let inner = if left > 0. { left } else { right };
            let sx = self.x(inner, near);
            let back = self.x(inner, far);
            let back_top = self.y(height, far);
            let foot = self.rect(l, b, r, b + self.focal * 0.06 / near);
            window.paint_quad(fill(foot, colors.shadow.opacity(0.18)));
            self.face(
                window,
                side,
                [(sx, t), (back, back_top), (back, self.y(0., far)), (sx, b)],
            );
            if height < 1.6 {
                self.face(
                    window,
                    lid,
                    [
                        (l, t),
                        (self.x(left, far), back_top),
                        (self.x(right, far), back_top),
                        (r, t),
                    ],
                );
            }
            window.paint_quad(fill(self.rect(l, t, r, b), front));
            let trim = self.rect(l, t, r, t + self.focal * 0.07 / near);
            window.paint_quad(fill(trim, colors.accent));
        }
    }

    fn face(&self, window: &mut Window, ink: Hsla, points: [(f32, f32); 4]) {
        let mut path = PathBuilder::fill();
        path.move_to(self.at(points[0].0, points[0].1));
        for &(x, y) in &points[1..] {
            path.line_to(self.at(x, y));
        }
        path.close();
        if let Ok(path) = path.build() {
            window.paint_path(path, ink);
        }
    }
}
