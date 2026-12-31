//! Deferred surfaces render separately from the Android shell. Only the
//! current window's sampled pose crosses that boundary; it owns no navigation.
use gpui_kit::{App, Global, Pixels, Window, WindowId};

#[derive(Clone, Copy, Default, PartialEq)]
pub struct BackPreview {
    pub page: Pixels,
    pub dialog: f32,
    pub composer: Pixels,
    pub drawer: f32,
}

struct Sample(WindowId, BackPreview);
impl Global for Sample {}

impl BackPreview {
    pub fn current(window: &Window, cx: &App) -> Self {
        cx.try_global::<Sample>()
            .filter(|sample| sample.0 == window.window_handle().window_id())
            .map_or_else(Self::default, |sample| sample.1)
    }

    pub fn publish(self, window: &Window, cx: &mut App) {
        if Self::current(window, cx) != self {
            cx.set_global(Sample(window.window_handle().window_id(), self));
        }
    }
}
