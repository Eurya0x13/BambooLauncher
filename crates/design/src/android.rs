pub use crate::haptics::{Detents, Haptic, HapticProfile};
use gpui_kit::{App, Global};
use std::{cell::Cell, time::Instant};

pub struct StartupAppearance {
    pub colors: [i32; 13],
    pub page_padding_dp: f32,
    pub track_height_dp: f32,
    pub reduce_motion: bool,
}

pub struct Navigation {
    pub publish_back: fn(bool),
    pub haptic: fn(Haptic),
}

struct BackHandler {
    enabled: Option<bool>,
    navigation: Navigation,
    profile: Option<HapticProfile>,
    game_ticks: Ticks,
}
impl Global for BackHandler {}

pub fn set_can_handle_back(cx: &mut App, enabled: bool) {
    let state = cx.global_mut::<BackHandler>();
    if state.enabled != Some(enabled) {
        state.enabled = Some(enabled);
        (state.navigation.publish_back)(enabled);
    }
}

/// Only the launcher installs a profile. The game and standalone editor have their own host.
pub fn set_profile(cx: &mut App, profile: HapticProfile) {
    cx.global_mut::<BackHandler>().profile = Some(profile);
}

pub fn launcher(cx: &App) -> bool {
    cx.global::<BackHandler>().profile.is_some()
}

pub fn feedback(cx: &App, kind: Haptic) {
    let host = cx.global::<BackHandler>();
    if let Some(effect) = host.profile.map_or(Some(kind), |p| p.effect(kind)) {
        (host.navigation.haptic)(effect);
    }
}

pub fn launcher_feedback(cx: &App, kind: Haptic) {
    if launcher(cx) {
        feedback(cx, kind);
    }
}

#[derive(Default)]
pub struct Ticks(Cell<Detents>);

impl Ticks {
    pub fn tick(&self, cx: &App) {
        self.emit(cx, Haptic::ClockTick);
    }

    pub fn segment(&self, cx: &App) {
        self.emit(cx, Haptic::SegmentTick);
    }

    fn emit(&self, cx: &App, game_kind: Haptic) {
        let mut detents = self.0.get();
        detents.emit(cx, game_kind);
        self.0.set(detents);
    }
}

impl Detents {
    pub fn tick(&mut self, cx: &App) {
        self.emit(cx, Haptic::ClockTick);
    }

    pub fn segment(&mut self, cx: &App) {
        self.emit(cx, Haptic::SegmentTick);
    }

    // Only the launcher maps all detents to Mochi's CLOCK_TICK. The separate
    // game host keeps both the original timing scope and the original JNI value.
    fn emit(&mut self, cx: &App, game_kind: Haptic) {
        let host = cx.global::<BackHandler>();
        if let Some(profile) = host.profile {
            if let Some(effect) = profile.effect(Haptic::ClockTick)
                && self.admit(Instant::now())
            {
                (host.navigation.haptic)(effect);
            }
        } else {
            let mut ticks = host.game_ticks.0.get();
            if ticks.admit(Instant::now()) {
                host.game_ticks.0.set(ticks);
                (host.navigation.haptic)(game_kind);
            }
        }
    }
}

pub fn long_press_feedback(cx: &App) {
    feedback(cx, Haptic::LongPress);
}

struct NativeAppearance(fn(StartupAppearance));

impl Global for NativeAppearance {}

pub fn register(cx: &mut App, navigation: Navigation, native_appearance: fn(StartupAppearance)) {
    cx.set_global(BackHandler {
        enabled: None,
        navigation,
        profile: None,
        game_ticks: Ticks::default(),
    });
    cx.set_global(NativeAppearance(native_appearance));
}

pub(crate) fn set_native_appearance(cx: &App, startup: StartupAppearance) {
    (cx.global::<NativeAppearance>().0)(startup);
}
