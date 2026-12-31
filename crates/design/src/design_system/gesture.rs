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

/// Register a single-axis control. GPUI gives the parent the original delta
/// and velocity when a horizontal control yields to a vertical scroll.
/// Vertical overlays (e.g. the top toast) own their stream until release.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AxisDrag {
    Horizontal,
    Vertical,
}

impl AxisDrag {
    /// Equal displacements favor vertical page scrolling.
    pub fn dominant(delta: gpui_kit::Point<Pixels>, slop: Pixels) -> Option<Self> {
        let x = delta.x.abs();
        let y = delta.y.abs();
        if x.max(y) <= slop {
            None
        } else if x > y {
            Some(Self::Horizontal)
        } else {
            Some(Self::Vertical)
        }
    }

    /// Return true when accepting a new contact or handling the current one.
    /// Capture stays with the original owner even outside its painted bounds.
    pub fn observe(
        self,
        hit: gpui_kit::Hitbox,
        window: &mut Window,
        mut handle: impl FnMut(&gpui_kit::TouchDragEvent, &mut Window, &mut gpui_kit::App) -> bool
        + 'static,
    ) {
        use gpui_kit::{TouchDragEvent, TouchPhase};
        window.on_mouse_event(move |e: &TouchDragEvent, phase, window, cx| {
            if !phase.bubble() {
                return;
            }
            let started = e.phase == TouchPhase::Started;
            if started {
                if window.default_prevented()
                    || !window.is_window_active()
                    || !hit.is_hovered(window)
                {
                    return;
                }
            } else if window.default_prevented() || !window.is_window_active() {
                let cancel = TouchDragEvent {
                    phase: TouchPhase::Cancelled,
                    ..e.clone()
                };
                handle(&cancel, window, cx);
                return;
            }
            if !handle(e, window, cx) {
                return;
            }
            if started && self == Self::Horizontal {
                window.claim_horizontal_touch_drag();
            } else {
                window.prevent_default();
            }
            cx.stop_propagation();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{point, px};

    #[test]
    fn axis_selection_matches_native_scroll_at_slop_and_ties() {
        let axis = |x, y| AxisDrag::dominant(point(px(x), px(y)), px(11.));
        assert_eq!(axis(-11., 11.), None);
        assert_eq!(axis(-12., 12.), Some(AxisDrag::Vertical));
        assert_eq!(axis(11., -12.), Some(AxisDrag::Vertical));
        assert_eq!(axis(-13., -12.), Some(AxisDrag::Horizontal));
    }
}
