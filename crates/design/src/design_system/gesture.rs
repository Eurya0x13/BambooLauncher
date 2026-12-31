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
