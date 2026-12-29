//! Draw the small toolbar glyphs as coverage paths at the final display scale.
//! A sprite scaled or rotated after rasterization loses its one-pixel details.
use crate::design_system::{IconName, control_glyph};
use gpui_kit::{
    AnyElement, IntoElement as _, Path, PathBuilder, Pixels, Point, Styled as _, Transformation,
    canvas, point, px, radians, size,
};
use std::cell::RefCell;
use svgtypes::{SimplePathSegment as Part, SimplifyingPathParser};

#[derive(Clone, Copy, PartialEq)]
struct Pose {
    center: Point<Pixels>,
    scale: f32,
    angle: f32,
}

struct Glyph {
    parts: Vec<Part>,
    stroke: f32,
    last: Option<(Pose, Path)>,
}

impl Glyph {
    fn new(data: &str, stroke: f32) -> Self {
        let parts = SimplifyingPathParser::from(data)
            .collect::<Result<Vec<_>, _>>()
            .expect("valid embedded toolbar path");
        Self {
            parts,
            stroke,
            last: None,
        }
    }

    fn path(&mut self, pose: Pose) -> Option<Path> {
        if let Some((last, ref path)) = self.last
            && last == pose
        {
            return Some(path.clone());
        }

        let (sin, cos) = pose.angle.to_radians().sin_cos();
        let at = |x: f64, y: f64| {
            let dx = (x as f32 - 12.) * pose.scale;
            let dy = (y as f32 - 12.) * pose.scale;
            pose.center + point(px(cos * dx - sin * dy), px(sin * dx + cos * dy))
        };
        let mut path = if self.stroke == 0. {
            PathBuilder::fill()
        } else {
            PathBuilder::stroke(px(self.stroke * pose.scale))
        };

        for part in &self.parts {
            match *part {
                Part::MoveTo { x, y } => path.move_to(at(x, y)),
                Part::LineTo { x, y } => path.line_to(at(x, y)),
                Part::CurveTo {
                    x1,
                    y1,
                    x2,
                    y2,
                    x,
                    y,
                } => {
                    path.cubic_bezier_to(at(x, y), at(x1, y1), at(x2, y2));
                }
                Part::Quadratic { x1, y1, x, y } => path.curve_to(at(x, y), at(x1, y1)),
                Part::ClosePath => path.close(),
            }
        }

        let path = path.build().ok()?;
        self.last = Some((pose, path.clone()));
        Some(path)
    }
}

type Key = &'static std::thread::LocalKey<RefCell<Glyph>>;

fn outline(icon: IconName) -> Option<Key> {
    // Storage is bounded by the icon set, independent of screen size and frame count.
    macro_rules! shape {
        ($width:expr, $($data:literal),+ $(,)?) => {{
            thread_local! {
                static CACHE: RefCell<Glyph> =
                    RefCell::new(Glyph::new(concat!($($data),+), $width));
            }
            &CACHE
        }};
    }

    Some(match icon {
        IconName::Minus => shape!(1.75, "M4 12h16"),
        IconName::Moon => shape!(1.75, "M20.7 14A9 9 0 0 1 10 3.3 9 9 0 1 0 20.7 14Z"),
        IconName::Sun => shape!(
            1.75,
            "M17 12a5 5 0 1 0-10 0 5 5 0 0 0 10 0M12 1v4m0 14v4M1 12h4m14 0h4M4 4l3 ",
            "3m10 10 3 3m0-16-3 3M7 17l-3 3",
        ),
        IconName::Settings => shape!(
            1.75,
            "M9 3l.5-1h5l.8 3 2 .9 3-.7 2 4-2 2v2l2 2-2 4-3-.7-2 .9-.8 ",
            "3h-5l-.8-3-2-.9-3 .7-2-4 2-2v-2l-2-2 2-4 3 .7 2-.9Z M15.5 12a3.5 3.5 0 1 ",
            "0-7 0 3.5 3.5 0 1 0 7 0",
        ),
        IconName::ChevronDown => shape!(1.75, "M5 9l7 7 7-7"),
        IconName::ChevronRight => shape!(1.75, "M9 5l7 7-7 7"),
        IconName::ChevronLeft => shape!(1.75, "M15 5l-7 7 7 7"),
        IconName::ArrowUpRight => shape!(1.75, "M5 19 19 5 M6 5h13v13"),
        IconName::Plus => shape!(1.75, "M12 3v18M3 12h18"),
        IconName::Check => shape!(1.75, "M3 12l6 6L21 6"),
        IconName::Close | IconName::X => shape!(1.75, "M5 5l14 14M5 19 19 5"),
        IconName::Play => shape!(0., "M6 3v18l14-9Z"),
        IconName::Ellipsis => shape!(3., "M3 12h3m4 0h3m4 0h3"),
        IconName::Search => shape!(1.75, "M17 10a7 7 0 1 1-14 0 7 7 0 0 1 14 0Zm-2 5 6 6"),
        IconName::List => shape!(1.75, "M3 5h3m3 0h12M3 12h3m3 0h12M3 19h3m3 0h12"),
        IconName::LayoutGrid => shape!(1.75, "M3 3h7v7H3Zm11 0h7v7h-7ZM3 14h7v7H3Zm11 0h7v7h-7Z"),
        IconName::Download => shape!(1.75, "M12 2v13m-5-5 5 5 5-5M3 14v6h18v-6"),
        IconName::Orbit => shape!(
            1.75,
            "M11 16c-5-.2-9-2-9-5s5-5 10-5 10 2 10 5c0 2.2-2.7 4-6 4.6M7 12l4 4-4 4",
        ),
        IconName::RotateCcw => shape!(1.75, "M3 5v6h6M3 11a9 9 0 1 1 2 7"),
        IconName::Maximize => shape!(1.75, "M3 10V3h7m4 0h7v7M3 14v7h7m4 0h7v-7"),
        IconName::Minimize | IconName::Shrink => {
            shape!(1.75, "M10 3v7H3m18 0h-7V3M3 14h7v7m4 0v-7h7",)
        }
        IconName::CornerDownLeft => shape!(1.75, "M21 5v10H3m5-5-5 5 5 5"),
        IconName::Hand => shape!(
            1.75,
            "M8 14V5a1.6 1.6 0 0 1 3.2 0v6-8a1.6 1.6 0 0 1 3.2 0v8-6a1.6 1.6 0 0 1 3.2 ",
            "0v7-4a1.6 1.6 0 0 1 3.2 0v7l-3 6H9l-6-9q0-3 2.5-1Z",
        ),
        IconName::Package => shape!(1.75, "M12 2 3 7v10l9 5 9-5V7ZM3 7l9 5 9-5M12 12v10"),
        IconName::ShieldCheck => shape!(
            1.75,
            "M12 2 3 6v5c0 6 5 10 9 11 4-1 9-5 9-11V6ZM8 12l3 3 5-6",
        ),
        IconName::Copy => shape!(1.75, "M3 15V3h12v4M8 8h13v13H8Z"),
        IconName::Pencil => shape!(1.75, "M3 21l1-5L17 3l4 4L8 20Zm11-15 4 4"),
        IconName::Trash => shape!(1.75, "M3 6h18M9 5V3h6v2M6 6v15h12V6m-8 3v9m4-9v9"),
        IconName::Pause => shape!(3., "M7 4v16M17 4v16"),
        IconName::Folder => shape!(1.75, "M2 5h8l3 3h9v12H2Z"),
        _ => return None,
    })
}

pub fn glyph(icon: IconName, side: f32, degrees: f32, scale: f32) -> AnyElement {
    let Some(source) = outline(icon.clone()) else {
        let transform =
            Transformation::rotate(radians(degrees.to_radians())).with_scaling(size(scale, scale));

        return control_glyph(icon, px(side))
            .size(px(side))
            .transform(transform)
            .into_any_element();
    };

    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let pose = Pose {
                center: bounds.center(),
                scale: side / 24. * scale,
                angle: degrees,
            };

            if pose.scale > 0.
                && let Some(path) = source.with(|glyph| glyph.borrow_mut().path(pose))
            {
                let color = window.text_style().color;
                window.paint_path(path, color);
            }
        },
    )
    .size(px(side))
    .into_any_element()
}
