use crate::design_system::tokens::MOTION_HAPTIC_TICK_GAP;
use gpui_kit::{App, Global};
use std::{cell::Cell, time::Instant};

pub struct StartupAppearance {
    pub colors: [i32; 13],
    pub page_padding_dp: f32,
    pub track_height_dp: f32,
    pub reduce_motion: bool,
}

/// Stable JNI values consumed by LauncherActivity.hapticKind.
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
}

pub struct Navigation {
    pub publish_back: fn(bool),
    pub haptic: fn(Haptic),
}

struct BackHandler {
    enabled: Option<bool>,
    navigation: Navigation,
    last_tick: Cell<Option<Instant>>,
}
impl Global for BackHandler {}

pub fn set_can_handle_back(cx: &mut App, enabled: bool) {
    let state = cx.global_mut::<BackHandler>();
    if state.enabled != Some(enabled) {
        state.enabled = Some(enabled);
        (state.navigation.publish_back)(enabled);
    }
}

pub fn feedback(cx: &App, kind: Haptic) {
    let host = cx.global::<BackHandler>();
    if matches!(kind, Haptic::ClockTick | Haptic::SegmentTick) {
        let now = Instant::now();
        if let Some(last) = host.last_tick.get()
            && now.duration_since(last) < MOTION_HAPTIC_TICK_GAP
        {
            return;
        }

        host.last_tick.set(Some(now));
    }
    (host.navigation.haptic)(kind);
}

pub fn long_press_feedback(cx: &App) {
    feedback(cx, Haptic::LongPress);
}

pub fn tick_feedback(cx: &App) {
    feedback(cx, Haptic::ClockTick);
}

struct NativeAppearance(fn(StartupAppearance));

impl Global for NativeAppearance {}

pub fn register(cx: &mut App, navigation: Navigation, native_appearance: fn(StartupAppearance)) {
    cx.set_global(BackHandler {
        enabled: None,
        navigation,
        last_tick: Cell::new(None),
    });
    cx.set_global(NativeAppearance(native_appearance));
}

pub(crate) fn set_native_appearance(cx: &App, startup: StartupAppearance) {
    (cx.global::<NativeAppearance>().0)(startup);
}
