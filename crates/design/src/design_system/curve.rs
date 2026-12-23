//! Match CSS corner-shape: superellipse(1.44) on the visible face only.
use super::tokens::*;
use gpui_kit::{
    Bounds, Hsla, ParentElement, PathBuilder, Pixels, Styled, Window, canvas, point, px,
};
use std::sync::LazyLock;

#[derive(Clone, Copy)]
pub enum Curve {
    Thumb,
    Chip,
    Control,
    Focus,
    Panel,
    Floating,
    FloatingTop,
    FloatingLeft,
    Top,
    Left,
    Right,
}

impl Curve {
    pub fn paint(self, rect: Bounds<Pixels>, color: Hsla, window: &mut Window) {
        let mut path = PathBuilder::fill();
        outline(&mut path, rect, self.radii(), 0.);
        if let Ok(shape) = path.build() {
            window.paint_path(shape, color);
        }
    }

    fn radii(self) -> [f32; 4] {
        let control = f32::from(RADIUS_CONTROL);
        let panel = f32::from(RADIUS_PANEL);
        let floating = f32::from(RADIUS_FLOATING);
        match self {
            Self::Thumb => [f32::from(RADIUS_SM); 4],
            Self::Chip => [f32::from(RADIUS_CHIP); 4],
            Self::Focus => [control + f32::from(STROKE_FOCUS + STROKE_FOCUS_OFFSET); 4],
            Self::Control => [control; 4],
            Self::Panel => [panel; 4],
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

                if let Some(fill) = bg {
                    let mut path = PathBuilder::fill();
                    outline(&mut path, bounds, radii, 0.);
                    if let Ok(shape) = path.build() {
                        window.paint_path(shape, fill);
                    }
                }
                if let Some(color) = border.filter(|color| color.a > 0.) {
                    let mut path = PathBuilder::stroke(width);
                    outline(&mut path, bounds, radii, f32::from(width) * 0.5);
                    if let Ok(shape) = path.build() {
                        window.paint_path(shape, color);
                    }
                }
            },
        )
        .absolute()
        .inset(if border.is_some() { -width } else { px(0.) });

        self.child(layer)
    }
}

impl<T: Styled + ParentElement> Continuous for T {}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn adjoining_edges_stay_square() {
        assert_eq!(Curve::Left.radii(), [10., 0., 0., 10.]);
        assert_eq!(Curve::Right.radii(), [0., 10., 10., 0.]);
        assert_eq!(Curve::Top.radii(), [18., 18., 0., 0.]);
        assert_eq!(Curve::FloatingLeft.radii(), [21., 0., 0., 21.]);
        assert_eq!(Curve::FloatingTop.radii(), [21., 21., 0., 0.]);
    }
}
