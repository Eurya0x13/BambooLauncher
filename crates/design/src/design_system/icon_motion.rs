//! A fixed 24-unit view box keeps icon gestures independent of text and hit geometry.
//! Derive every part from the same reversible spring, including delayed movements.
use super::{ButtonMotion, IconName};
use gpui_kit::{
    AnyElement, Bounds, Hsla, IntoElement, Length, LineCap, LineJoin, PathBuilder, PathStyle,
    Pixels, Point, Styled, Window, canvas, fill, point, px, size,
};
use std::f32::consts::PI;

type XY = (f32, f32);

struct Drawing<'a> {
    window: &'a mut Window,
    center: Point<Pixels>,
    unit: Pixels,
    ink: Hsla,
}

impl Drawing<'_> {
    fn at(&self, (x, y): XY) -> Point<Pixels> {
        self.center + point(self.unit * (x - 12.), self.unit * (y - 12.))
    }

    fn paint(&mut self, path: PathBuilder, alpha: f32) {
        if alpha > 0.
            && let Ok(path) = path.build()
        {
            self.window.paint_path(path, self.ink.opacity(alpha));
        }
    }

    fn stroke(&self) -> PathBuilder {
        let mut path = PathBuilder::stroke(self.unit * 1.85);
        if let PathStyle::Stroke(style) = &mut path.style {
            style.line_cap = LineCap::Round;
            style.line_join = LineJoin::Round;
        }
        path
    }

    fn line(&mut self, points: &[XY]) {
        let mut path = self.stroke();
        path.move_to(self.at(points[0]));
        for &p in &points[1..] {
            path.line_to(self.at(p));
        }
        self.paint(path, 1.);
    }

    fn pill(&mut self, start: XY, end: XY, r: f32, opacity: f32) {
        if opacity <= 0. {
            return;
        }

        let radius = self.unit * r;
        let pad = point(radius, radius);
        let origin = self.at(start) - pad;
        let span = self.at(end) + pad - origin;
        let bounds = Bounds::new(origin, size(span.x, span.y));
        self.window
            .paint_quad(fill(bounds, self.ink.opacity(opacity)).corner_radii(radius));
    }

    fn oval(&mut self, x: f32, y: f32, rx: f32, ry: f32) {
        let mut path = self.stroke();
        let radii = point(self.unit * rx, self.unit * ry);
        path.move_to(self.at((x - rx, y)));
        path.arc_to(radii, px(0.), false, true, self.at((x + rx, y)));
        path.arc_to(radii, px(0.), false, true, self.at((x - rx, y)));
        path.close();
        self.paint(path, 1.);
    }

    fn house(&mut self, t: f32) {
        // Lift the roof and swing the front door inward.
        let y = 10. - 2. * t;
        self.line(&[(3., y), (3., 21.), (21., 21.), (21., y)]);
        self.line(&[(3. - t, y + t), (12., 3. - 2. * t), (21. + t, y + t)]);
        self.line(&[(9., 21.), (9., 12.), (15., 12.), (15., 21.)]);
        if t <= 0. {
            return;
        }

        let edge = 15. - 4. * t;
        self.line(&[
            (9., 12.),
            (edge, 12. + 2. * t),
            (edge, 21. + 2. * t),
            (9., 21.),
        ]);
        self.pill((12., 15.), (12., 18.), 2., 0.42 * t);
    }

    fn package(&mut self, t: f32) {
        // Turn a closed cube about its vertical axis. Only the two near sides are visible.
        let angle = (26. * t).to_radians();
        let (s, c) = angle.sin_cos();
        let vertex = |x: f32, y: f32| (12. + 9. * x, 7. + 5. * y);
        let left = vertex(-c, -s);
        let right = vertex(c, s);
        let front = vertex(-s, c);
        let back = vertex(s, -c);
        let below = |(x, y): XY| (x, y + 10.);

        self.line(&[left, back, right, front, left]);
        self.line(&[left, below(left), below(front), below(right), right]);
        self.line(&[front, below(front)]);
    }

    fn arc(&mut self, center: XY, r: f32, start: f32, sweep: f32) {
        if sweep < 0.01 {
            return;
        }

        let tip = |a: f32| self.at((center.0 + r * a.cos(), center.1 + r * a.sin()));
        let mut p = self.stroke();
        let radius = self.unit * r;
        p.move_to(tip(start));
        p.arc_to(
            point(radius, radius),
            px(0.),
            sweep > PI,
            true,
            tip(start + sweep),
        );
        self.paint(p, 1.);
    }

    fn search(&mut self, t: f32) {
        // Magnify the lens and reveal a short travelling reflection along its rim.
        let r = 7. + 1.7 * t;
        let x = 10. + 0.5 * t;
        let edge = x + r * std::f32::consts::FRAC_1_SQRT_2;
        self.oval(x, x, r, r);
        self.line(&[(edge, edge), (21. + t, 21. + t)]);
        self.arc((x, x), r - 3.8, PI * (0.75 + 0.27 * t), 1.3 * t);
    }

    fn download(&mut self, t: f32) {
        let tip = 14. + 3. * t - 3. * (PI * t).sin();
        self.line(&[(12., tip - 11.), (12., tip)]);
        self.line(&[(6., tip - 5.5), (12., tip), (18., tip - 5.5)]);
        let lip = 15. - 3. * t;
        self.line(&[(3., lip), (3., 21.), (21., 21.), (21., lip)]);
    }

    fn plus(&mut self, t: f32) {
        let r = 8. - 3. * t;
        self.line(&[(12. - r, 12.), (12. + r, 12.)]);
        self.line(&[(12., 12. - r), (12., 12. + r)]);
        for start in [0., PI] {
            self.arc((12., 12.), 10., start, PI * t);
        }
    }

    fn compass(&mut self, t: f32) {
        self.oval(12., 12., 9.5, 9.5);
        let (s, c) = (PI * (-0.25 - 0.32 * t)).sin_cos();
        let point = |x: f32, y: f32| (12. + c * x - s * y, 12. + s * x + c * y);
        let tip = point(6.3, 0.);
        self.line(&[tip, point(0., 2.4), point(-6.3, 0.), point(0., -2.4), tip]);
    }

    fn gauge(&mut self, t: f32) {
        self.arc((12., 14.), 9., PI * 0.85, PI * 1.3);
        let (s, c) = (PI * (1.26 + 0.54 * t)).sin_cos();
        self.line(&[(12., 14.), (12. + 6. * c, 14. + 6. * s)]);
        self.pill((12., 14.), (12., 14.), 1.6, 1.);
    }

    fn swords(&mut self, t: f32) {
        // The hilts stay in place while the blades cross at their tips.
        for direction in [-1., 1.] {
            let pivot = 12. + 5. * direction;
            let (s, c) = (PI * (0.25 - 0.1 * t)).sin_cos();
            let point = |x: f32, y: f32| (pivot + direction * (c * x - s * y), 17. - s * x - c * y);
            self.line(&[point(0., -4.), point(0., 0.)]);
            self.line(&[point(-3., 0.), point(3., 0.)]);
            self.line(&[
                point(-1.5, 0.),
                point(-1.5, 15.),
                point(0., 18.),
                point(1.5, 15.),
                point(1.5, 0.),
            ]);
        }
    }

    fn wand(&mut self, t: f32) {
        let tip = (15. + t, 6. - t);
        self.line(&[
            (2., 19.),
            tip,
            (tip.0 + 3., tip.1 + 3.),
            (5., 22.),
            (2., 19.),
        ]);
        self.line(&[(11. + t, 10. - t), (14. + t, 13. - t)]);
        for (x, y, r) in [(7., 5., 2.), (19., 16., 1.4), (20., 3., 1.)] {
            let r = r * (1. + 0.5 * t);
            self.line(&[(x - r, y), (x + r, y)]);
            self.line(&[(x, y - r), (x, y + r)]);
        }
    }

    fn layers(&mut self, t: f32) {
        let y = 8. - 2. * t;
        self.line(&[(2., y), (12., y - 4.), (22., y), (12., y + 4.), (2., y)]);
        for y in [12., 16. + 2. * t] {
            self.line(&[(2., y), (12., y + 4.), (22., y)]);
        }
    }

    fn favorite(&mut self, t: f32) {
        let mut outline = self.stroke();
        let mut fill = PathBuilder::fill();
        for i in 0..10 {
            let a = PI * (0.2 * i as f32 - 0.5 + 0.4 * t);
            let r = if i % 2 == 0 { 10. + t } else { 5. + t };
            let v = self.at((12. + r * a.cos(), 12. + r * a.sin()));
            if i == 0 {
                outline.move_to(v);
                fill.move_to(v);
            } else {
                outline.line_to(v);
                fill.line_to(v);
            }
        }
        outline.close();
        fill.close();
        self.paint(fill, t);
        self.paint(outline, 1.);
    }

    fn refresh(&mut self, t: f32) {
        for angle in [PI * t, PI * (1. + t)] {
            let (s, c) = angle.sin_cos();
            let rotate = |x: f32, y: f32| (12. + x * c - y * s, 12. + x * s + y * c);
            self.arc((12., 12.), 9., angle + PI + 0.18, PI - 0.53);
            self.line(&[rotate(4., -3.), rotate(9., -3.), rotate(9., -6.4)]);
        }
    }

    fn settings(&mut self, t: f32) {
        for (x, y) in [(7. + 10. * t, 7.), (17. - 10. * t, 17.)] {
            self.line(&[(2., y), (x - 3., y)]);
            self.oval(x, y, 3., 3.);
            self.line(&[(x + 3., y), (22., y)]);
        }
    }

    fn wrench(&mut self, t: f32) {
        // Tighten around the jaw, keeping its pivot fixed.
        let (s, c) = (-0.52 * t).sin_cos();
        let rotate = |(x, y): XY| {
            let length = 1. - 0.16 * t;
            (
                15. + (x * c - y * s) * length,
                8. + (x * s + y * c) * length,
            )
        };
        let points = [
            (-5., 1.),
            (-5., -2.),
            (-2., -5.),
            (2., -5.),
            (-1., -2.),
            (2., 1.),
            (5., -2.),
            (5., 2.),
            (2., 5.),
            (-1., 5.),
            (-10., 14.),
            (-13., 11.),
            (-5., 1.),
        ];
        self.line(&points.map(rotate));
    }

    fn logs(&mut self, t: f32) {
        self.line(&[
            (5., 18.),
            (5., 3.),
            (19., 3.),
            (19., 21.),
            (5., 21.),
            (5., 18.),
        ]);
        for i in 0..3 {
            let y = 8. + 4. * i as f32;
            let amount = ((t - 0.2 * i as f32) / 0.6).clamp(0., 1.);
            self.line(&[(9., y), (11. + 4. * amount, y)]);
        }
    }

    fn server(&mut self, t: f32) {
        for (i, y) in [6., 18.].into_iter().enumerate() {
            let offset = (1. - 2. * i as f32) * 1.5 * t;
            let x = 3. + offset;
            let r = x + 18.;
            self.line(&[
                (x, y - 3.5),
                (r, y - 3.5),
                (r, y + 3.5),
                (x, y + 3.5),
                (x, y - 3.5),
            ]);
            self.pill((x + 3., y), (x + 3., y), 1.2, 1.);
            let load = ((t - i as f32 * 0.3) / 0.7).clamp(0., 1.);
            self.pill((x + 7., y), (x + 7. + 8. * load, y), 1.1, load);
        }
    }

    fn puzzle(&mut self, t: f32) {
        // Extend the two tabs in sequence, then light the centre.
        let mut p = self.stroke();
        let top = (t / 0.65).min(1.);
        let right = ((t - 0.25) / 0.65).clamp(0., 1.);
        let y = 6. + top;
        let x = 18. - right;
        p.move_to(self.at((4., y)));
        p.line_to(self.at((9., y)));
        let cap = 1. - 2. * top;
        p.cubic_bezier_to(self.at((13., y)), self.at((6., cap)), self.at((16., cap)));
        p.line_to(self.at((x, y)));
        p.line_to(self.at((x, 11.)));
        let cap = 23. + 2. * right;
        p.cubic_bezier_to(self.at((x, 15.)), self.at((cap, 8.)), self.at((cap, 18.)));
        p.line_to(self.at((x, 20.)));
        p.line_to(self.at((13., 20.)));
        p.cubic_bezier_to(self.at((9., 20.)), self.at((16., 14.)), self.at((6., 14.)));
        p.line_to(self.at((4., 20.)));
        p.line_to(self.at((4., 15.)));
        p.cubic_bezier_to(self.at((4., 11.)), self.at((10., 18.)), self.at((10., 8.)));
        p.close();
        self.paint(p, 1.);
        let glow = ((t - 0.55) / 0.45).clamp(0., 1.);
        self.pill((11., 13.), (11., 13.), 2. * glow, glow);
    }

    fn image(&mut self, t: f32) {
        self.line(&[(3., 3.), (21., 3.), (21., 21.), (3., 21.), (3., 3.)]);
        let peak = 11. - 4. * t;
        self.line(&[(6., 21.), (16., peak), (21., peak + 5.)]);
        self.oval(8. + 2. * t, 9. - 2. * t, 2., 2.);
        if t > 0. {
            self.line(&[
                (3., 19.),
                (3. + 4. * t, 19. - 5. * t),
                (3. + 6. * t, 19. - 2. * t),
            ]);
        }
    }

    fn sun(&mut self, t: f32) {
        self.oval(12., 12., 4. + t, 4. + t);
        self.pill((12., 12.), (12., 12.), 3.2, t);
        for i in 0..8 {
            let angle = (i as f32 + t) * PI / 4.;
            let (s, c) = angle.sin_cos();
            let ray = |r: f32| (12. + c * r, 12. + s * r);
            let stretch = (PI * t).sin() * if i % 2 == 0 { 2. } else { -1. };
            self.line(&[ray(8. - stretch), ray(10. + t + stretch)]);
        }
    }

    fn database(&mut self, t: f32) {
        for i in 0..3 {
            let y = 6. + 6. * i as f32 + (i as f32 - 1.) * 2. * t;
            if i == 0 {
                self.oval(12., y, 9., 3.);
            } else {
                let mut p = self.stroke();
                p.move_to(self.at((3., y)));
                p.arc_to(
                    point(self.unit * 9., self.unit * 3.),
                    px(0.),
                    false,
                    false,
                    self.at((21., y)),
                );
                self.paint(p, 1.);
            }
            if i < 2 {
                for x in [3., 21.] {
                    self.line(&[(x, y), (x, y + 6. - t)]);
                }
            }
        }
    }

    fn globe(&mut self, t: f32) {
        self.oval(12., 12., 10., 10.);
        self.line(&[(2., 12.), (22., 12.)]);
        // Wrap each meridian behind the limb as the sphere turns.
        for i in 0..2 {
            let phase = (i as f32 - 0.5) * PI / 2. + t * PI * 0.7;
            let longitude = (phase + PI / 2.).rem_euclid(PI) - PI / 2.;
            let dx = longitude.sin() * 9.;
            let mut p = self.stroke();
            p.move_to(self.at((12., 2.)));
            p.cubic_bezier_to(
                self.at((12., 22.)),
                self.at((12. + dx * 1.33, 5.)),
                self.at((12. + dx * 1.33, 19.)),
            );
            // Hide the wrap as a meridian passes behind the outer edge.
            self.paint(p, (longitude.cos() * 3.).clamp(0., 1.));
        }
    }

    fn play(&mut self, t: f32) {
        let x = 6. + 4. * t;
        let corners = [(x, 4.), (20. + 2. * t, 12.), (x, 20.)];
        for (mut p, alpha) in [(self.stroke(), 1.), (PathBuilder::fill(), t)] {
            p.move_to(self.at(corners[0]));
            p.line_to(self.at(corners[1]));
            p.line_to(self.at(corners[2]));
            p.close();
            self.paint(p, alpha);
        }
        for i in [-1., 0., 1.] {
            let y = 12. + 4. * i;
            self.pill((5. - 3. * t + i * i, y), (6., y), 0.9, t);
        }
    }

    fn more(&mut self, t: f32) {
        // Each dot unfurls into one row of the menu it opens.
        for i in 0..3 {
            let u = ((t - 0.16 * i as f32) / 0.68).clamp(0., 1.);
            let offset = (i as f32 - 1.) * 7.;
            let x = (12. + offset) * (1. - u) + 4. * u;
            let y = 12. + offset * u;
            self.pill((x, y), (x, y), 2.2 - 0.7 * u, 1.);
            self.pill((x + 5. * u, y), (x + 16. * u, y), 1.3, u);
        }
    }
}

pub fn action_glyph(
    name: IconName,
    side: impl Clone + Into<Length>,
    motion: ButtonMotion,
) -> AnyElement {
    let draw: fn(&mut Drawing<'_>, f32) = match name {
        IconName::Compass => |p, t| p.compass(t),
        IconName::Gauge => |p, t| p.gauge(t),
        IconName::Swords => |p, t| p.swords(t),
        IconName::WandSparkles => |p, t| p.wand(t),
        IconName::Layers => |p, t| p.layers(t),
        IconName::House => |p, t| p.house(t),
        IconName::Package => |p, t| p.package(t),
        IconName::Search => |p, t| p.search(t),
        IconName::Download => |p, t| p.download(t),
        IconName::Plus => |p, t| p.plus(t),
        IconName::Star => |p, t| p.favorite(t),
        IconName::RefreshCw => |p, t| p.refresh(t),
        IconName::Settings2 => |p, t| p.settings(t),
        IconName::Wrench => |p, t| p.wrench(t),
        IconName::ScrollText => |p, t| p.logs(t),
        IconName::Server => |p, t| p.server(t),
        IconName::Puzzle => |p, t| p.puzzle(t),
        IconName::Image => |p, t| p.image(t),
        IconName::Sun => |p, t| p.sun(t),
        IconName::Database => |p, t| p.database(t),
        IconName::Globe => |p, t| p.globe(t),
        IconName::Play => |p, t| p.play(t),
        IconName::Ellipsis => |p, t| p.more(t),
        _ => {
            let scale = motion.icon_scale() * (1. + 0.12 * motion.icon_hover);
            let transform = gpui_kit::Transformation::scale(size(scale, scale));
            return gpui_kit::component::Icon::new(name)
                .size(side)
                .transform(transform)
                .into_any_element();
        }
    };

    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let ink = window.text_style().color;
            let mut pen = Drawing {
                window,
                center: bounds.center(),
                unit: bounds.size.width * (motion.icon_scale() / 24.),
                ink,
            };
            draw(&mut pen, motion.icon_hover.clamp(0., 1.));
        },
    )
    .size(side)
    .into_any_element()
}
