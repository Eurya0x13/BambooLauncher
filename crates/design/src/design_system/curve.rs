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
    Uniform(Pixels),
    Focus,
    Panel,
    PanelInset(Pixels),
    Floating,
    FloatingTop,
    FloatingLeft,
    Top,
    Left,
    Right,
}

impl Curve {
    pub fn paint(self, rect: Bounds<Pixels>, color: Hsla, window: &mut Window) {
        if let Some(shape) = cached_path(rect, self.radii(), None) {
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
        let limit = (width.min(height) / 2) as f32;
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

    /// A face inside a Control that shares its corner center.
    pub(super) fn control_inset(inset: Pixels) -> Self {
        Self::Uniform(RADIUS_CONTROL - inset)
    }

    /// The outline of a standard focus ring drawn outside this face.
    pub(super) fn focus_ring(self) -> Self {
        let outset = Self::focus_outset();

        match self {
            Self::Thumb
            | Self::Chip
            | Self::Control
            | Self::Panel
            | Self::PanelInset(_)
            | Self::Uniform(_)
            | Self::Floating
            | Self::Focus => Self::Uniform(px(self.radii()[0]) + outset),
            _ => Self::Focus,
        }
    }

    fn radii(self) -> [f32; 4] {
        let control = f32::from(RADIUS_CONTROL);
        let panel = f32::from(RADIUS_PANEL);
        let floating = f32::from(RADIUS_FLOATING);
        match self {
            Self::Thumb => [f32::from(RADIUS_SM); 4],
            Self::Chip => [f32::from(RADIUS_CHIP); 4],
            Self::Focus => [control + f32::from(Self::focus_outset()); 4],
            Self::Control => [control; 4],
            Self::Uniform(radius) => [f32::from(radius).max(0.); 4],
            Self::Panel => [panel; 4],
            Self::PanelInset(pad) => [(panel - f32::from(pad)).max(0.); 4],
            Self::Floating => [floating; 4],
            Self::FloatingTop => [floating, floating, 0., 0.],
            Self::FloatingLeft => [floating, 0., 0., floating],
            Self::Top => [panel, panel, 0., 0.],
            Self::Left => [control, 0., 0., control],
            Self::Right => [0., control, control, 0.],
        }
    }
}

// CSS uses the exponent 2^k. At n > 2 both tangent and curvature match the
// straight edges. Sample once, including the exact endpoints on both axes.
const STEPS: usize = 16;
static ARC: LazyLock<[[f32; 2]; STEPS + 1]> = LazyLock::new(|| {
    let power = 2. / 1.44_f32.exp2();
    std::array::from_fn(|i| {
        let angle = std::f32::consts::FRAC_PI_2 * i as f32 / STEPS as f32;
        [angle.cos().max(0.).powf(power), angle.sin().powf(power)]
    })
});

fn outline(path: &mut PathBuilder, rect: Bounds<Pixels>, radii: [f32; 4], inset: f32) {
    let w = f32::from(rect.size.width);
    let h = f32::from(rect.size.height);
    let limit = w.min(h) * 0.5;
    let mut first = true;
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
            if first {
                path.move_to(at);
                first = false;
            } else {
                path.line_to(at);
            }
        }
    }
    path.close();
}

pub trait Continuous: Styled + ParentElement {
    /// Call after setting fill and optional uniform 1px border, before children.
    fn g2(self, curve: Curve) -> Self {
        self.g2_stroke(curve, px(1.))
    }

    fn g2_stroke(mut self, curve: Curve, width: Pixels) -> Self {
        let bg = self
            .style()
            .background
            .take()
            .and_then(|fill| fill.color())
            .filter(|fill| !fill.is_transparent());
        let border = self.style().border_color.take();
        if bg.is_none() && border.is_none_or(|color| color.a == 0.) {
            return self;
        }

        let radii = curve.radii();
        let layer = canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                if bounds.size.width <= px(1.) || bounds.size.height <= px(1.) {
                    return;
                }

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
        .inset(if border.is_some() { -width } else { SPACE_S0 });

        self.child(layer)
    }
}

impl<T: Styled + ParentElement> Continuous for T {}

#[cfg(test)]
mod tests {
    use super::*;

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
            assert_eq!(at(18 * density, 0), 255);
            // This point is inside the continuous corner and outside a circular one.
            assert!(at(4 * density + density / 2, 4 * density + density / 2) > 127);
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
        assert_eq!(Curve::Top.radii(), [18., 18., 0., 0.]);
        assert_eq!(Curve::FloatingLeft.radii(), [21., 0., 0., 21.]);
        assert_eq!(Curve::FloatingTop.radii(), [21., 21., 0., 0.]);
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
