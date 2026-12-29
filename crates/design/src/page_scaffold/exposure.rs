//! The library grid fades intact. On split pages the landscape leads and the
//! controls follow, with the same curve in either direction.
use std::time::Duration;

use gpui_kit::Rems;

use crate::design_system::smooth;
use crate::design_system::tokens::{MOTION_RELAY_RESPONSE, SPACE_S4, ui_length};

#[derive(Clone, Copy, PartialEq)]
pub struct PageExposure {
    pub scene: f32,
    pub controls: f32,
}

impl PageExposure {
    pub fn sample(weight: f32, split: bool) -> Self {
        if !split {
            let alpha = smooth(weight);
            return Self {
                scene: alpha,
                controls: alpha,
            };
        }
        Self {
            scene: smooth(weight / 0.86),
            controls: smooth((weight - 0.43) / 0.57),
        }
    }

    /// The response is one undamped period. Spring takes the time to settle.
    pub fn duration() -> Duration {
        MOTION_RELAY_RESPONSE.mul_f32(9.6 / std::f32::consts::TAU)
    }

    pub fn rise(self) -> Rems {
        ui_length(SPACE_S4 * (1. - self.controls))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_stays_whole_while_split_controls_follow_the_scene() {
        let mut previous = PageExposure::sample(0., true);
        for step in 0..=100 {
            let t = step as f32 / 100.;
            let split = PageExposure::sample(t, true);
            let grid = PageExposure::sample(t, false);
            assert_eq!(grid.scene, grid.controls);
            assert!(split.scene >= split.controls);
            assert!(split.scene >= previous.scene);
            assert!(split.controls >= previous.controls);
            assert!(split.rise().0 <= previous.rise().0);
            previous = split;
        }
        assert_eq!(PageExposure::sample(0.43, true).controls, 0.);
        assert_eq!(PageExposure::sample(0.86, true).scene, 1.);
        assert_eq!(previous.controls, 1.);
        assert_eq!(previous.rise(), Rems::ZERO);
    }
}
