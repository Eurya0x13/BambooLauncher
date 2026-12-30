//! Match CSS corner-shape: superellipse(1.44) on the visible face only.
use super::tokens::*;
use gpui_kit::{
    Bounds, Hsla, ParentElement, Path, PathBuilder, Pixels, Styled, Window, canvas, point, px,
};
use std::{cell::RefCell, collections::HashMap, sync::LazyLock};

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct PathKey {
    origin: [u32; 2],
    size: [u32; 2],
    radii: [u32; 4],
    stroke: u32,
}

impl PathKey {
    fn new(rect: Bounds<Pixels>, radii: [f32; 4], stroke: Option<f32>) -> Self {
        Self {
            origin: [
                f32::from(rect.origin.x).to_bits(),
                f32::from(rect.origin.y).to_bits(),
            ],
            size: [
                f32::from(rect.size.width).to_bits(),
                f32::from(rect.size.height).to_bits(),
            ],
            radii: radii.map(f32::to_bits),
            stroke: stroke.map_or(0, |width| width.to_bits().max(1)),
        }
    }
}

struct PathCache {
    newer: HashMap<PathKey, Path>,
    older: HashMap<PathKey, Path>,
}

impl PathCache {
    const LIMIT: usize = 1024;

    fn new() -> Self {
        Self {
            newer: HashMap::new(),
            older: HashMap::new(),
        }
    }

    fn get_or_build(
        &mut self,
        rect: Bounds<Pixels>,
        radii: [f32; 4],
        stroke: Option<Pixels>,
    ) -> Option<Path> {
        let key = PathKey::new(rect, radii, stroke.map(f32::from));
        if let Some(path) = self.newer.get(&key) {
            return Some(path.clone());
        }
        if let Some((k, path)) = self.older.remove_entry(&key) {
            self.insert(k, path.clone());
            return Some(path);
        }

        let (mut builder, inset) = match stroke {
            Some(width) => (PathBuilder::stroke(width), f32::from(width) * 0.5),
            None => (PathBuilder::fill(), 0.),
        };
        outline(&mut builder, rect, radii, inset);
        let built = builder.build().ok()?;
        self.insert(key, built.clone());
        Some(built)
    }

    fn insert(&mut self, key: PathKey, path: Path) {
        if self.newer.len() >= Self::LIMIT {
            self.older = std::mem::take(&mut self.newer);
        }
        self.newer.insert(key, path);
    }
}

thread_local! {
    static PATH_CACHE: RefCell<PathCache> = RefCell::new(PathCache::new());
}

fn cached_path(rect: Bounds<Pixels>, radii: [f32; 4], stroke: Option<Pixels>) -> Option<Path> {
    PATH_CACHE.with_borrow_mut(|cache| cache.get_or_build(rect, radii, stroke))
}

#[derive(Clone, Copy)]
pub enum Curve {
    Thumb,
    Chip,
    Control,
    ControlInset(Pixels),
    /// Use the largest G2 corners that fit the short axis.
    Pill,
    PillRight,
    /// The two halves of a slider have different outside and inside radii.
    Rail(Pixels, Pixels),
    Uniform(Pixels),
    Focus,
    Panel,
    PanelInset(Pixels),
    /// Single continuous outline around all visible rows.
    Group,
    Floating,
    FloatingTop,
    FloatingLeft,
    Top,
    BottomLeft,
    BottomRight,
    Left,
    Right,
}

impl Curve {
    /// CSS superellipse(1.44), also used by the picker's implicit surface.
    pub const EXPONENT: f32 = 2.713_208_7;

    pub fn paint(
        self,
        rect: Bounds<Pixels>,
        color: impl Into<gpui_kit::Background>,
        window: &mut Window,
    ) {
        if let Some(shape) = cached_path(rect, self.scaled_radii(window), None) {
            window.paint_path(shape, color);
        }
    }

    /// Clip a cached bitmap using the same sampled outline as the vector path.
    /// Only pixels outside or across an edge need a new alpha. Coordinates are
    /// device pixels. Sub-row coverage keeps shallow edges smooth at 1x.
    pub fn mask_image(
        self,
        width: u32,
        height: u32,
        density: f32,
        mut clip: impl FnMut(u32, u32, u8),
    ) {
        const SAMPLES: usize = 8;
        let limit = width.min(height) as f32 * 0.5;
        for (corner, logical) in self.radii().into_iter().enumerate() {
            let r = (logical * density).min(limit);
            for y in 0..r.ceil() as u32 {
                let starts: [f32; SAMPLES] = std::array::from_fn(|i| {
                    let dy = y as f32 + (i as f32 + 0.5) / SAMPLES as f32;
                    let v = (1. - dy / r).clamp(0., 1.);
                    let hi = ARC.partition_point(|p| p[1] < v).clamp(1, STEPS);
                    let [x0, y0] = ARC[hi - 1];
                    let [x1, y1] = ARC[hi];
                    let t = (v - y0) / (y1 - y0);
                    r * (1. - (x0 + (x1 - x0) * t))
                });
                for x in 0..starts[0].ceil() as u32 {
                    let covered: f32 = starts
                        .iter()
                        .map(|start| (x as f32 + 1. - start).clamp(0., 1.))
                        .sum();
                    let alpha = (covered * (255. / SAMPLES as f32)).round() as u8;
                    let col = if matches!(corner, 0 | 3) {
                        x
                    } else {
                        width - x - 1
                    };
                    let row = if corner < 2 { y } else { height - y - 1 };
                    clip(col, row, alpha);
                }
            }
        }
    }

    /// The distance from a face to the outer edge of its focus ring.
    pub(super) fn focus_outset() -> Pixels {
        STROKE_FOCUS + STROKE_FOCUS_OFFSET
    }

    /// Keep the same corner-to-height ratio in a navigation slot of any height.
    pub fn navigation(height: Pixels) -> Self {
        let factor = (f32::from(height) / f32::from(BUTTON_MEDIUM)).max(0.);
        Self::Uniform(control_radius() * factor)
    }

    /// A face inside a Control that shares its corner center.
    pub(super) fn control_inset(inset: Pixels) -> Self {
        Self::ControlInset(inset)
    }

    /// The outline of a standard focus ring drawn outside this face.
    pub(super) fn focus_ring(self) -> Self {
        let outset = Self::focus_outset();

        match self {
            Self::Control => Self::ControlInset(-outset),
            Self::ControlInset(inset) => Self::ControlInset(inset - outset),
            Self::Group => Self::Uniform(RADIUS_GROUP_OUTER + outset),
            Self::Pill => Self::Pill,
            Self::Thumb
            | Self::Chip
            | Self::Panel
            | Self::PanelInset(_)
            | Self::Uniform(_)
            | Self::Floating
            | Self::Focus => Self::Uniform(px(self.radii()[0]) + outset),
            _ => Self::Focus,
        }
    }

    /// Controls grow with the interface scale, so their corners grow with them. A window
    /// at the base size keeps the token radius, and a short face still clamps to half its height.
    fn scaled_radii(self, window: &Window) -> [f32; 4] {
        self.radii_at((f32::from(window.rem_size()) / 16.).max(1.))
    }

    fn radii(self) -> [f32; 4] {
        self.radii_at(1.)
    }

    fn radii_at(self, scale: f32) -> [f32; 4] {
        #[cfg(feature = "dev-shell")]
        let values = {
            let g = super::dev::geometry();
            [g.control, g.panel, g.floating, g.sm, g.chip]
        };
        #[cfg(not(feature = "dev-shell"))]
        let values = [
            RADIUS_CONTROL,
            RADIUS_PANEL,
            RADIUS_FLOATING,
            RADIUS_SM,
            RADIUS_CHIP,
        ];
        let [control, panel, floating, thumb, chip] = values.map(f32::from);
        let control = control * scale;
        match self {
            Self::Thumb => [thumb; 4],
            Self::Chip => [chip; 4],
            Self::Focus => [control + f32::from(Self::focus_outset()); 4],
            Self::Control => [control; 4],
            Self::ControlInset(pad) => [(control - f32::from(pad)).max(0.); 4],
            Self::Pill => [f32::MAX; 4],
            Self::PillRight => [0., f32::MAX, f32::MAX, 0.],
            Self::Rail(left, right) => [left, right, right, left].map(f32::from),
            Self::Uniform(radius) => [f32::from(radius).max(0.); 4],
            Self::Panel => [panel; 4],
            Self::PanelInset(pad) => [(panel - f32::from(pad)).max(0.); 4],
            Self::Group => [f32::from(RADIUS_GROUP_OUTER) * scale; 4],
            Self::Floating => [floating; 4],
            Self::FloatingTop => [floating, floating, 0., 0.],
            Self::FloatingLeft => [floating, 0., 0., floating],
            Self::Top => [panel, panel, 0., 0.],
            Self::BottomLeft => [0., 0., 0., panel],
            Self::BottomRight => [0., 0., panel, 0.],
            Self::Left => [control, 0., 0., control],
            Self::Right => [0., control, control, 0.],
        }
    }
}

// CSS uses the exponent 2^k. At n > 2 both tangent and curvature match the
// straight edges. Sample once, including the exact endpoints on both axes.
const STEPS: usize = 16;
static ARC: LazyLock<[[f32; 2]; STEPS + 1]> = LazyLock::new(|| arc(Curve::EXPONENT));

fn arc(exponent: f32) -> [[f32; 2]; STEPS + 1] {
    let power = 2. / exponent;
    std::array::from_fn(|i| {
        let angle = std::f32::consts::FRAC_PI_2 * i as f32 / STEPS as f32;
        [angle.cos().max(0.).powf(power), angle.sin().powf(power)]
    })
}

fn outline(path: &mut PathBuilder, rect: Bounds<Pixels>, radii: [f32; 4], inset: f32) {
    let mut first = true;
    trace(rect, radii, inset, |at| {
        if first {
            path.move_to(at);
            first = false;
        } else {
            path.line_to(at);
        }
    });
    path.close();
}

fn trace(
    rect: Bounds<Pixels>,
    radii: [f32; 4],
    inset: f32,
    mut visit: impl FnMut(gpui_kit::Point<Pixels>),
) {
    let w = f32::from(rect.size.width);
    let h = f32::from(rect.size.height);
    // Only one corner takes up the width of a face with a square side.
    let one_side = radii[0] + radii[3] == 0. || radii[1] + radii[2] == 0.;
    let limit = if one_side {
        w.min(h * 0.5)
    } else {
        w.min(h) * 0.5
    };
    for (i, radius) in radii.into_iter().enumerate() {
        let r = radius.min(limit).max(inset);
        let center = point(
            px(if i == 0 || i == 3 { r } else { w - r }),
            px(if i < 2 { r } else { h - r }),
        );
        for &[x, y] in ARC.iter().take(if radius == 0. { 1 } else { STEPS + 1 }) {
            let (dx, dy) = match i {
                0 => (-x, -y),
                1 => (y, -x),
                2 => (x, y),
                _ => (-y, x),
            };
            let at = rect.origin + center + point(px(dx * (r - inset)), px(dy * (r - inset)));
            visit(at);
        }
    }
}

impl Curve {
    /// Emit the maximum-radius face before applying the switch's two-axis transform.
    pub(super) fn trace_pill(width: f32, height: f32, mut visit: impl FnMut(f32, f32)) {
        let origin = point(px(-width * 0.5), px(-height * 0.5));
        let rect = Bounds::new(origin, gpui_kit::size(px(width), px(height)));
        trace(rect, Self::Pill.radii(), 0., |p| {
            visit(p.x.into(), p.y.into())
        });
    }
}

/// Paint what lies outside a rounded sheet. The page below stays rectangular, so scenes,
/// wallpapers and fades all end on the same outline.
pub fn sheet_corners(radius: Pixels, color: Hsla) -> impl gpui_kit::IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let r = f32::from(ui_length(radius).to_pixels(window.rem_size()));
            let w = f32::from(bounds.size.width);
            let h = f32::from(bounds.size.height);
            for (x, y, side, rise) in [
                (0., 0., 1., 1.),
                (w, 0., -1., 1.),
                (w, h, -1., -1.),
                (0., h, 1., -1.),
            ] {
                // Overlap the shell by a fraction, so no seam shows along the edges.
                let corner = bounds.origin + point(px(x - side * 0.5), px(y - rise * 0.5));
                let mut path = PathBuilder::fill();
                path.move_to(corner);
                for &[dx, dy] in ARC.iter() {
                    let at = point(px(x + side * r * (1. - dx)), px(y + rise * r * (1. - dy)));
                    path.line_to(bounds.origin + at);
                }
                path.close();
                if let Ok(path) = path.build() {
                    window.paint_path(path, color);
                }
            }
        },
    )
    .absolute()
    .inset_0()
}

pub trait Continuous: Styled + ParentElement {
    /// Call after setting fill and optional uniform 1px border, before children.
    fn g2(self, curve: Curve) -> Self {
        self.g2_stroke(curve, px(1.))
    }

    fn g2_stroke(self, curve: Curve, width: Pixels) -> Self {
        paint_face(self, curve, width, -width)
    }
}

fn paint_face<T: Continuous>(mut element: T, curve: Curve, width: Pixels, inset: Pixels) -> T {
    let bg = element
        .style()
        .background
        .take()
        .and_then(|fill| fill.color())
        .filter(|fill| !fill.is_transparent());
    let border = element.style().border_color.take();
    if bg.is_none() && border.is_none_or(|color| color.a == 0.) {
        return element;
    }

    let layer = canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            if bounds.size.width <= px(0.) || bounds.size.height <= px(0.) {
                return;
            }

            let radii = curve.scaled_radii(window);
            if let Some(fill) = bg
                && let Some(shape) = cached_path(bounds, radii, None)
            {
                window.paint_path(shape, fill);
            }
            if let Some(color) = border.filter(|color| color.a > 0.)
                && let Some(shape) = cached_path(bounds, radii, Some(width))
            {
                window.paint_path(shape, color);
            }
        },
    )
    .absolute()
    .inset(if border.is_some() { inset } else { SPACE_S0 });

    element.child(layer)
}

impl<T: Styled + ParentElement> Continuous for T {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grouped_card_uses_one_outer_radius_at_every_scale() {
        for scale in [1., 1.25, 2.] {
            let radii = Curve::Group.radii_at(scale);
            assert_eq!(radii, [f32::from(RADIUS_GROUP_OUTER) * scale; 4]);
            // Single-line groups cap the corners at half their actual height.
            for height in [METRIC_SETTINGS_ROW, METRIC_SETTINGS_ROW_SUPPORTING] {
                let h = height * scale;
                let rect = Bounds::new(point(px(0.), px(0.)), gpui_kit::size(h * 4., h));
                let mut outline = Vec::new();
                trace(rect, radii, 0., |at| outline.push(at));
                let radius = px(radii[0]).min(h * 0.5);
                assert_eq!(outline[0].y, radius);
                assert!(outline.iter().all(|p| p.y >= px(0.) && p.y <= h));
            }
        }
    }

    #[test]
    fn navigation_scales_with_the_slot() {
        let base = Curve::Control.radii()[0];
        for ratio in [0., 0.5, 0.8, 1., 1.25] {
            let curve = Curve::navigation(BUTTON_MEDIUM * ratio);
            assert!((curve.radii()[0] - base * ratio).abs() < 0.001);
            let outset = f32::from(Curve::focus_outset());
            assert_eq!(
                curve.focus_ring().radii(),
                curve.radii().map(|r| r + outset)
            );
        }
    }

    #[test]
    fn inner_panel_corners_share_the_outer_center() {
        for inset in [3., 4., 5., 8.] {
            let inner = Curve::PanelInset(px(inset)).radii();
            assert_eq!(inner.map(|r| r + inset), Curve::Panel.radii());
        }

        assert_eq!(Curve::PanelInset(RADIUS_PANEL * 2.).radii(), [0.; 4]);
    }

    #[test]
    fn focus_rings_share_the_face_center() {
        let outset = f32::from(STROKE_FOCUS + STROKE_FOCUS_OFFSET);

        for face in [
            Curve::Thumb,
            Curve::Chip,
            Curve::Control,
            Curve::Panel,
            Curve::PanelInset(px(4.)),
        ] {
            assert_eq!(face.focus_ring().radii(), face.radii().map(|r| r + outset));
        }

        // A touch picker is padded by the ring, so the ring of a cell meets the group's edge.
        let cell = Curve::control_inset(Curve::focus_outset());
        assert_eq!(cell.radii().map(|r| r + outset), Curve::Control.radii());
        assert_eq!(cell.focus_ring().radii(), Curve::Control.radii());
    }

    #[test]
    fn control_corners_follow_the_interface_scale() {
        let control = f32::from(RADIUS_CONTROL);
        assert_eq!(Curve::Control.radii_at(1.5), [control * 1.5; 4]);

        let inner = Curve::control_inset(px(4.)).radii_at(1.5);
        assert_eq!(inner, [control * 1.5 - 4.; 4]);
        assert_eq!(Curve::Panel.radii_at(1.5), Curve::Panel.radii());
    }

    #[test]
    fn maximum_corners_share_the_control_outline_and_keep_the_split_edge_square() {
        let rect = Bounds::new(
            point(px(0.), px(0.)),
            gpui_kit::size(px(124.), BUTTON_MEDIUM),
        );
        let points = |curve: Curve| {
            let mut result = Vec::new();
            trace(rect, curve.radii(), 0., |p| result.push(p));
            result
        };
        let outline = points(Curve::Pill);
        assert_eq!(points(Curve::Control), outline);
        let right = points(Curve::PillRight);
        assert_eq!(right.first(), Some(&rect.origin));
        assert_eq!(right.last(), Some(&rect.bottom_left()));
        assert_eq!(
            &right[1..right.len() - 1],
            &outline[STEPS + 1..(STEPS + 1) * 3]
        );
    }

    #[test]
    fn control_keeps_its_superellipse_when_clamped_or_pressed() {
        for scale in [1., 1.25, 2.] {
            for h in [32., 37., 38., 39., 40., 44.] {
                let rect = Bounds::new(
                    point(px(0.), px(0.)),
                    gpui_kit::size(px(124. * scale), px(h * scale)),
                );
                let radii = Curve::Control.radii_at(scale);
                let r = radii[0].min(h * scale * 0.5);
                let mut points = Vec::new();
                trace(rect, radii, 0., |p| points.push(p));
                let diagonal = points[STEPS / 2];
                assert!(f32::from(diagonal.x) < r * 0.25);
                assert!(f32::from(diagonal.y) < r * 0.25);
            }
        }
    }

    #[test]
    fn samples_follow_css_superellipse() {
        assert_eq!(ARC[0], [1., 0.]);
        assert_eq!(ARC[STEPS], [0., 1.]);

        let n = 1.44_f32.exp2();
        for &[x, y] in ARC.iter() {
            assert!((x.powf(n) + y.powf(n) - 1.).abs() < 2e-6);
        }
    }

    #[test]
    fn bitmap_corners_match_the_panel_at_both_densities() {
        for density in [1, 3] {
            let n = 64 * density;
            let mut alpha = vec![255; (n * n) as usize];
            Curve::Panel.mask_image(n, n, density as f32, |x, y, a| {
                alpha[(y * n + x) as usize] = a;
            });
            let at = |x: u32, y: u32| alpha[(y * n + x) as usize];
            assert_eq!(at(0, 0), 0);
            assert_eq!(at(f32::from(RADIUS_PANEL) as u32 * density, 0), 255);
            // This point is inside the continuous corner and outside a circular one.
            let inside = (f32::from(RADIUS_PANEL) * 0.25 * density as f32).floor() as u32;
            assert!(at(inside, inside) > 127);
            assert!(alpha.iter().any(|&a| a > 0 && a < 255));
            for y in 0..n {
                for x in 0..n {
                    assert_eq!(at(x, y), at(n - 1 - x, n - 1 - y));
                }
            }
        }
    }

    #[test]
    fn adjoining_edges_stay_square() {
        let control = f32::from(RADIUS_CONTROL);
        assert_eq!(Curve::Left.radii(), [control, 0., 0., control]);
        assert_eq!(Curve::Right.radii(), [0., control, control, 0.]);
        let panel = f32::from(RADIUS_PANEL);
        assert_eq!(Curve::Top.radii(), [panel, panel, 0., 0.]);
        assert_eq!(Curve::BottomLeft.radii(), [0., 0., 0., panel]);
        assert_eq!(Curve::BottomRight.radii(), [0., 0., panel, 0.]);
        let floating = f32::from(RADIUS_FLOATING);
        assert_eq!(Curve::FloatingLeft.radii(), [floating, 0., 0., floating]);
        assert_eq!(Curve::FloatingTop.radii(), [floating, floating, 0., 0.]);
    }

    #[test]
    fn path_cache_reuses_identical_shapes_and_separates_strokes() {
        let mut cache = PathCache::new();
        let rect = Bounds::new(point(px(12.), px(24.)), gpui_kit::size(px(140.), px(42.)));
        let radii = Curve::Control.radii();
        assert!(cache.get_or_build(rect, radii, None).is_some());
        assert_eq!(cache.newer.len(), 1);
        assert!(cache.get_or_build(rect, radii, None).is_some());
        assert_eq!(cache.newer.len(), 1);
        assert!(cache.get_or_build(rect, radii, Some(px(1.))).is_some());
        assert_eq!(cache.newer.len(), 2);
    }
}
