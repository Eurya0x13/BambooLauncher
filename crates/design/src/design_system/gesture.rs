//! Shared window gesture configuration. Pointer distances use GPUI logical
//! pixels, independently of the launcher's font and layout scale.
use gpui_kit::{GestureTuning, Pixels, Window};
use std::time::Duration;

/// The same platform settings used by the window's touch recognizer.
pub fn gesture_tuning(window: &Window) -> GestureTuning {
    window.gesture_tuning()
}

/// Snapshot the thresholds at finger-down so a repaint cannot alter an
/// in-progress gesture. Mouse contacts retain their own desktop policy.
#[derive(Clone, Copy)]
pub(super) struct TouchThresholds {
    pub slop: Pixels,
    pub tap_timeout: Duration,
}

impl TouchThresholds {
    pub fn new(window: &Window) -> Self {
        let tuning = gesture_tuning(window);
        Self {
            slop: tuning.touch_slop,
            tap_timeout: tuning.tap_timeout,
        }
    }

    #[cfg(test)]
    pub const TEST: Self = Self {
        slop: gpui_kit::px(8.),
        tap_timeout: Duration::from_millis(100),
    };
}

/// Resolve the first drag direction before GPUI can start a parent pan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AxisDrag {
    Horizontal,
    Vertical,
}

impl AxisDrag {
    /// Mouse drag ownership and thumb travel start at the same distance.
    pub fn mouse_slop(scale: f32) -> Pixels {
        gpui_kit::px(5. * scale)
    }

    /// Use the same radius as GPUI. Otherwise a diagonal inside the square
    /// but outside the circle starts a parent pan before a child can claim it.
    /// Equal displacements favor vertical page scrolling.
    pub fn dominant(delta: gpui_kit::Point<Pixels>, slop: Pixels) -> Option<Self> {
        let x = delta.x.abs();
        let y = delta.y.abs();
        if delta.magnitude() <= f64::from(slop) {
            None
        } else if x > y {
            Some(Self::Horizontal)
        } else {
            Some(Self::Vertical)
        }
    }

    /// Project the radius onto the winning axis once, at the first drag sample.
    /// Subtracting the full radius would move the thumb backwards on a diagonal.
    pub(crate) fn horizontal_threshold(dx: f32, dy: f32, slop: f32) -> f32 {
        let distance = dx.hypot(dy);
        if distance > slop {
            slop * (dx.abs() / distance)
        } else {
            slop
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{point, px};

    #[test]
    fn diagonal_crosses_the_same_radius_as_the_native_pan() {
        let direction = |x, y| AxisDrag::dominant(point(px(x), px(y)), px(8.));
        assert_eq!(direction(6., 5.), None);
        assert_eq!(direction(7., 5.), Some(AxisDrag::Horizontal));
        assert_eq!(direction(5., 7.), Some(AxisDrag::Vertical));
        assert_eq!(direction(-6., -6.), Some(AxisDrag::Vertical));
        assert!(AxisDrag::horizontal_threshold(-7., 5., 8.) < 7.);
    }

    #[test]
    fn axis_selection_matches_native_scroll_at_slop_and_ties() {
        let axis = |x, y| AxisDrag::dominant(point(px(x), px(y)), px(11.));
        assert_eq!(axis(-11., 0.), None);
        assert_eq!(axis(-11., 11.), Some(AxisDrag::Vertical));
        assert_eq!(axis(-12., 12.), Some(AxisDrag::Vertical));
        assert_eq!(axis(11., -12.), Some(AxisDrag::Vertical));
        assert_eq!(axis(-13., -12.), Some(AxisDrag::Horizontal));
    }
}
