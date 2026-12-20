use gpui_kit::{App, Global};

pub struct StartupAppearance {
    pub colors: [i32; 13],
    pub page_padding_dp: f32,
    pub track_height_dp: f32,
    pub reduce_motion: bool,
}

pub struct Navigation {
    pub publish_back: fn(bool),
    pub long_press: fn(),
}

struct BackHandler {
    enabled: Option<bool>,
    navigation: Navigation,
}
impl Global for BackHandler {}

pub fn set_can_handle_back(cx: &mut App, enabled: bool) {
    let state = cx.global_mut::<BackHandler>();
    if state.enabled != Some(enabled) {
        state.enabled = Some(enabled);
        (state.navigation.publish_back)(enabled);
    }
}

pub fn long_press_feedback(cx: &App) {
    (cx.global::<BackHandler>().navigation.long_press)();
}

struct NativeAppearance(fn([i32; 4], StartupAppearance));

impl Global for NativeAppearance {}

pub fn register(
    cx: &mut App,
    navigation: Navigation,
    native_appearance: fn([i32; 4], StartupAppearance),
) {
    cx.set_global(BackHandler {
        enabled: None,
        navigation,
    });
    cx.set_global(NativeAppearance(native_appearance));
}

pub(crate) fn set_native_appearance(cx: &App, editor: [i32; 4], startup: StartupAppearance) {
    (cx.global::<NativeAppearance>().0)(editor, startup);
}
