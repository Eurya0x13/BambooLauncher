mod preset;
pub(super) mod response;
mod velocity;
pub use preset::{MotionPreset, MotionSpring};
pub use velocity::VelocityTracker;
mod thumb;
pub(crate) use thumb::moving_thumb;

use std::{
    cell::Cell,
    time::{Duration, Instant},
};

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Bounds, Div, ElementId, IntoElement, ParentElement as _, Pixels, Point,
    RenderOnce, Styled, TouchPhase, Window, div,
};

use super::tokens::{MOTION_FAST, MOTION_NORMAL, SPACE_S2, ui_length};
use super::{Spring, spring::damped, spring_progress};

fn needs_frame(
    bounds: Bounds<Pixels>,
    mask: Bounds<Pixels>,
    visible: bool,
    active: bool,
    reduced: bool,
) -> bool {
    let area = bounds.intersect(&mask).size;
    visible && active && !reduced && area.width > Pixels::ZERO && area.height > Pixels::ZERO
}

/// Call from paint after sampling motion, when the animation still needs a frame.
pub(crate) fn repaint_visible(bounds: Bounds<Pixels>, window: &Window) {
    schedule_frame(bounds, window, false)
}

fn schedule_frame(bounds: Bounds<Pixels>, window: &Window, reduced: bool) {
    if needs_frame(
        bounds,
        window.content_mask().bounds,
        window.is_visible(),
        window.is_window_active(),
        reduced,
    ) {
        window.request_animation_frame();
    }
}

/// A layout-driven animation can start at zero width before its first visible frame.
/// Keep its wake target one device pixel wide without affecting the layout or hit box.
pub(crate) fn animation_frame() -> impl IntoElement {
    gpui_kit::canvas(
        |_, _, _| (),
        |mut bounds, _, window, cx| {
            if bounds.size.width == Pixels::ZERO {
                bounds.size.width = gpui_kit::px(1. / window.scale_factor());
            }
            schedule_frame(bounds, window, cx.reduce_motion());
        },
    )
    .absolute()
    .inset_0()
}

#[test]
fn clipping_and_inactivity_stop_until_visible_again() {
    use gpui_kit::{point, px, size};

    let area = |x, y| Bounds::new(point(px(x), px(y)), size(px(20.), px(20.)));
    let mask = area(0., 0.);
    for bounds in [
        area(20., 0.),
        area(-40., 0.),
        area(0., 20.),
        Bounds::default(),
    ] {
        assert!(!needs_frame(bounds, mask, true, true, false));
    }
    let partial = area(19., 19.);
    assert!(needs_frame(partial, mask, true, true, false));
    assert!(!needs_frame(partial, mask, false, true, false));
    assert!(!needs_frame(partial, mask, true, false, false));
    assert!(!needs_frame(partial, mask, true, true, true));
    assert!(needs_frame(partial, mask, true, true, false));
}

/// A window exit can still carry the held button. The active control keeps its
/// gesture until up, cancellation, focus loss or a move without the button.
pub fn lost_mouse_press(event: &gpui_kit::MouseExitEvent) -> bool {
    event.pressed_button != Some(gpui_kit::MouseButton::Left)
}

/// A control that claimed a touch on down may discover a vertical pan later.
/// Let the parent scroll at the original hit point, after the current dispatch.
pub fn forward_pan(
    start: Point<Pixels>,
    touch_phase: TouchPhase,
    dy: Pixels,
    window: &mut Window,
    cx: &mut App,
) {
    use gpui_kit::{PlatformInput, ScrollDelta, ScrollEvent, ScrollSource, point};
    let event = ScrollEvent {
        position: start,
        delta: ScrollDelta::Pixels(point(Pixels::ZERO, dy)),
        touch_phase,
        source: ScrollSource::Touch,
        ..Default::default()
    };
    window.defer(cx, move |window, cx| {
        window.dispatch_event(PlatformInput::Scroll(event), cx);
    });
}

#[derive(Clone, Copy)]
pub(super) struct Transition(Spring);

impl Transition {
    pub(super) fn settled(value: f32, now: Instant) -> Self {
        Self(Spring::rest(value, now))
    }

    fn value(self, now: Instant) -> f32 {
        self.0.position(now)
    }

    fn retarget(self, target: f32, now: Instant, duration: Duration, reduce_motion: bool) -> Self {
        if reduce_motion {
            Self::settled(target, now)
        } else {
            Self(self.0.aim(target, now, duration))
        }
    }

    pub(super) fn advance(self, target: f32, now: Instant, reduce_motion: bool) -> Self {
        // A lower value belongs to a reset or a new task. Never tween backwards.
        self.retarget(
            target,
            now,
            MOTION_NORMAL,
            reduce_motion || target < self.0.target(),
        )
    }

    pub(super) fn sample(self, now: Instant, window: &Window) -> (f32, bool) {
        let moving = self.0.moving(now);
        if moving {
            window.request_animation_frame();
        }

        (self.value(now), moving)
    }
}

pub fn cubic_bezier(t: f32, [x1, y1, x2, y2]: [f32; 4]) -> f32 {
    if t <= 0. || t >= 1. {
        return t.clamp(0., 1.);
    }
    let cubic = |u: f32, a, b| 3. * u * (1. - u) * ((1. - u) * a + u * b) + u * u * u;
    let (mut lo, mut hi) = (0., 1.);
    for _ in 0..14 {
        let mid = (lo + hi) * 0.5;
        if cubic(mid, x1, x2) < t {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    cubic((lo + hi) * 0.5, y1, y2)
}

/// Cubic interpolation with zero velocity at either end of the unit interval.
pub(crate) fn smooth(value: f32) -> f32 {
    let t = value.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

// Compose FastOutSlowIn (x2 = 0.2) and FastOutLinearIn (x2 = 1).
pub(super) fn fade_easing(t: f32, x2: f32) -> f32 {
    if t <= 0. || t >= 1. {
        return t.clamp(0., 1.);
    }
    let (mut lo, mut hi) = (0., 1.);
    for _ in 0..12 {
        let u = (lo + hi) * 0.5;
        let v = 1. - u;
        let x = u * (3. * v * (v * 0.4 + u * x2) + u * u);
        if x < t {
            lo = u;
        } else {
            hi = u;
        }
    }
    let u = (lo + hi) * 0.5;
    u * u * (3. - 2. * u)
}

// Signed translation may cross the baseline once. Alpha and progress never do.
pub fn settle_offset(t: f32) -> f32 {
    let pulse = 4. * t * (1. - t);
    1. - spring_progress(t) - 0.095 * pulse * pulse
}

pub fn motion_progress(started: Instant, now: Instant, duration: Duration) -> f32 {
    let elapsed = now.duration_since(started);
    if elapsed >= duration {
        return 1.;
    }

    spring_progress(elapsed.as_secs_f32() / duration.as_secs_f32())
}

// Keep the currently painted displacement on interruption. The new content
// gets a small directional cue even when the previous slide was almost done.
#[derive(Clone, Copy)]
pub struct Slide {
    started: Instant,
    from: Pixels,
    speed: f32,
    cue: Pixels,
}

impl Slide {
    pub fn start(previous: Option<Self>, offset: Pixels, now: Instant) -> Self {
        let (from, speed, cue) = match previous.and_then(|slide| slide.pose(now)) {
            Some((from, speed)) => (from, speed, offset * 0.35),
            None => (offset, 0., Pixels::ZERO),
        };

        Self {
            started: now,
            from,
            speed,
            cue,
        }
    }

    // Speed is the derivative with respect to normalized time.
    fn pose(self, now: Instant) -> Option<(Pixels, f32)> {
        let t = now.duration_since(self.started).as_secs_f32() / MOTION_NORMAL.as_secs_f32();
        if t >= 1. {
            return None;
        }

        let pulse = 16. * t * t * (1. - t) * (1. - t);
        let slope = 32. * t * (1. - t) * (1. - 2. * t);
        let (x, speed) = damped(t, self.from.into(), self.speed);

        Some((
            gpui_kit::px(x) + self.cue * pulse,
            speed + f32::from(self.cue) * slope,
        ))
    }

    pub fn sample(self, now: Instant) -> Option<Pixels> {
        self.pose(now).map(|(x, _)| x)
    }
}

pub fn selection_amount(id: ElementId, selected: bool, window: &mut Window, cx: &mut App) -> f32 {
    let now = Instant::now();
    let target = if selected { 1. } else { 0. };

    let state = window.with_element_namespace(id, |window| {
        window.use_keyed_state("selection-motion", cx, |_, _| {
            Cell::new(Transition::settled(target, now))
        })
    });
    let state = state.read(cx);
    let next = state
        .get()
        .retarget(target, now, MOTION_FAST, cx.reduce_motion());

    state.set(next);

    next.sample(now, window).0
}

mod disclosure;
pub use disclosure::{disclosure_body, resize_content};

// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// Adapt MochiMotion.contentAt to the notification's existing spring. The
// panel moves as one unit and its opacity follows the actual displacement.
fn popup_opacity(amount: f32) -> f32 {
    let content_at = 0.15;
    ((amount - content_at) / (1. - content_at)).clamp(0., 1.)
}

pub fn popup_entry<T: Styled>(panel: T, amount: f32) -> T {
    panel
        .relative()
        .top(ui_length(SPACE_S2 * (1. - amount)))
        .opacity(popup_opacity(amount))
}

pub fn state_feedback(started: Option<Instant>, element: Div) -> impl IntoElement {
    StateFeedback { started, element }
}

#[derive(IntoElement)]
struct StateFeedback {
    started: Option<Instant>,
    element: Div,
}

impl RenderOnce for StateFeedback {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let now = Instant::now();

        self.element.when_some(
            self.started.filter(|&started| {
                !cx.reduce_motion() && now.duration_since(started) < MOTION_FAST
            }),
            |element, started| {
                window.request_animation_frame();
                element.opacity(0.76 + 0.24 * motion_progress(started, now, MOTION_FAST))
            },
        )
    }
}

#[cfg(test)]
#[path = "../../../../test/ui/design_system/motion.rs"]
mod tests;
