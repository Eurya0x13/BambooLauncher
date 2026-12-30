//! Entrance progress and layered shadows shared by menus, sheets and cards.
use crate::design_system::{
    Appearance, spring_progress,
    tokens::{SPACE_S3, ui_length},
};
use gpui_kit::{App, BoxShadow, Div, Hsla, Styled as _, Window, div, point, px};
use std::time::Instant;

pub fn night(cx: &App) -> bool {
    matches!(Appearance::current(cx), Appearance::Dark)
}

/// Only request frames for the lifetime of a transition. Delays share one clock.
pub fn progress(
    start: Option<Instant>,
    delay: f32,
    duration: f32,
    window: &Window,
    cx: &App,
) -> f32 {
    let Some(start) = start else { return 1. };
    if cx.reduce_motion() || duration <= 0. {
        return 1.;
    }
    let t = (start.elapsed().as_secs_f32() * 1000. - delay) / duration;
    if t >= 1. {
        return 1.;
    }

    window.request_animation_frame();
    spring_progress(t)
}

pub fn lift(t: f32) -> Div {
    div()
        .relative()
        .top(ui_length(SPACE_S3 * (1. - t)))
        .opacity(t.clamp(0., 1.))
}

pub fn shadow(color: Hsla, y: f32, blur: f32, spread: f32) -> BoxShadow {
    BoxShadow {
        color,
        offset: point(px(0.), px(y)),
        // CSS specifies the blur diameter. GPUI's shadow shader takes sigma.
        blur_radius: px(blur * 0.5),
        spread_radius: px(spread),
        inset: false,
    }
}

pub fn panel_shadow(cx: &App) -> Vec<BoxShadow> {
    let color = |v| Hsla::from(gpui_kit::rgb(v));
    if night(cx) {
        vec![
            shadow(color(0).opacity(0.47), 8., 14., -6.),
            shadow(color(0).opacity(0.87), 28., 64., -16.),
        ]
    } else {
        vec![
            shadow(color(0x112e23).opacity(0.16), 6., 14., -6.),
            shadow(color(0x11332e).opacity(0.25), 26., 60., -16.),
        ]
    }
}
