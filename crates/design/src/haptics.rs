// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
//! MochiHaptics.kt: only detents are rate limited, separately for each control.
use crate::design_system::tokens::MOTION_HAPTIC_TICK_GAP;
use std::time::Instant;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub enum HapticProfile {
    #[default]
    IosLike,
    Rich,
    Off,
}

/// Stable JNI values consumed by BambooGpuiActivity.hapticKind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum Haptic {
    ClockTick = 0,
    SegmentTick = 1,
    ToggleOn = 2,
    ToggleOff = 3,
    LongPress = 4,
    Confirm = 5,
    Reject = 6,
    GestureThreshold = 7,
    TapOpen = 8,
    RichTick = 9,
    RichConfirm = 10,
    RichHold = 11,
    RichReject = 12,
    RichThreshold = 13,
}

impl HapticProfile {
    pub(crate) fn effect(self, kind: Haptic) -> Option<Haptic> {
        match (self, kind) {
            (Self::Off, _) | (Self::IosLike, Haptic::TapOpen) => None,
            (Self::Rich, Haptic::ClockTick | Haptic::SegmentTick) => Some(Haptic::RichTick),
            (Self::Rich, Haptic::Confirm) => Some(Haptic::RichConfirm),
            (Self::Rich, Haptic::LongPress) => Some(Haptic::RichHold),
            (Self::Rich, Haptic::Reject) => Some(Haptic::RichReject),
            (Self::Rich, Haptic::GestureThreshold) => Some(Haptic::RichThreshold),
            _ => Some(kind),
        }
    }
}

#[derive(Clone, Copy, Default)]
pub struct Detents(Option<Instant>);

impl Detents {
    pub(crate) fn admit(&mut self, now: Instant) -> bool {
        if self
            .0
            .is_some_and(|last| now.saturating_duration_since(last) < MOTION_HAPTIC_TICK_GAP)
        {
            return false;
        }
        self.0 = Some(now);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn profiles_gate_opening_and_off_silences_every_action() {
        for kind in [
            Haptic::ClockTick,
            Haptic::SegmentTick,
            Haptic::ToggleOn,
            Haptic::ToggleOff,
            Haptic::LongPress,
            Haptic::Confirm,
            Haptic::Reject,
            Haptic::GestureThreshold,
            Haptic::TapOpen,
        ] {
            assert!(HapticProfile::Off.effect(kind).is_none());
            assert!(HapticProfile::Rich.effect(kind).is_some());
            assert_eq!(
                HapticProfile::default().effect(kind).is_some(),
                kind != Haptic::TapOpen
            );
        }
    }

    #[test]
    fn rich_routes_only_launcher_actions_to_compositions() {
        use Haptic::*;
        for (action, effect) in [
            (ClockTick, RichTick),
            (SegmentTick, RichTick),
            (Confirm, RichConfirm),
            (Reject, RichReject),
            (LongPress, RichHold),
            (GestureThreshold, RichThreshold),
        ] {
            assert_eq!(HapticProfile::Rich.effect(action), Some(effect));
            assert_eq!(HapticProfile::IosLike.effect(action), Some(action));
            assert_eq!(HapticProfile::Off.effect(effect), None);
        }
    }

    #[test]
    fn rapid_crossings_do_not_starve_another_control_or_extend_the_gap() {
        let now = Instant::now();
        let mut rail = Detents::default();
        let mut menu = Detents::default();
        assert!(rail.admit(now));
        assert!(menu.admit(now));
        assert!(!rail.admit(now + Duration::from_millis(23)));
        assert!(rail.admit(now + Duration::from_millis(24)));
    }
}
