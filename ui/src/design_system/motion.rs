use std::{
    cell::Cell,
    time::{Duration, Instant},
};

use gpui_kit::base::ElementExt as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, App, Div, ElementId, IntoElement, ParentElement as _,
    Pixels, RenderOnce, Styled, Window, div,
};

use super::tokens::{MOTION_FAST, MOTION_NORMAL, SPACE_S1};

#[derive(Clone, Copy)]
pub(super) struct Transition {
    from: f32,
    to: f32,
    started: Instant,
    duration: Duration,
}

impl Transition {
    pub(super) fn settled(value: f32, now: Instant) -> Self {
        Self {
            from: value,
            to: value,
            started: now,
            duration: Duration::ZERO,
        }
    }

    fn value(self, now: Instant) -> f32 {
        if now.duration_since(self.started) >= self.duration {
            return self.to;
        }

        self.from + (self.to - self.from) * motion_progress(self.started, now, self.duration)
    }

    fn retarget(self, target: f32, now: Instant, duration: Duration, reduce_motion: bool) -> Self {
        if reduce_motion || duration.is_zero() {
            Self::settled(target, now)
        } else if self.to == target {
            self
        } else {
            Self {
                from: self.value(now),
                to: target,
                started: now,
                duration,
            }
        }
    }

    pub(super) fn advance(self, target: f32, now: Instant, reduce_motion: bool) -> Self {
        // A lower value belongs to a reset or a new task. Never tween backwards.
        self.retarget(
            target,
            now,
            MOTION_NORMAL,
            reduce_motion || target < self.to,
        )
    }

    pub(super) fn sample(self, now: Instant, window: &Window) -> (f32, bool) {
        if self.from == self.to || now.duration_since(self.started) >= self.duration {
            return (self.to, false);
        }

        window.request_animation_frame();
        (self.value(now), true)
    }
}

pub(super) fn ease_out(t: f32) -> f32 {
    1. - (1. - t).powi(3)
}

// Signed translation: cross the resting position once, then settle without
// moving the hit target again. Opacity always uses a monotonic curve.
pub(crate) fn settle_offset(t: f32) -> f32 {
    let remaining = 1. - t;
    remaining * remaining * (2.5 * remaining - 1.5)
}

pub(crate) fn motion_progress(started: Instant, now: Instant, duration: Duration) -> f32 {
    let elapsed = now.duration_since(started);
    if elapsed >= duration {
        return 1.;
    }

    ease_out(elapsed.as_secs_f32() / duration.as_secs_f32())
}

// Keep the currently painted displacement on interruption. The new content
// gets a small directional cue even when the previous slide was almost done.
#[derive(Clone, Copy)]
pub(crate) struct Slide {
    started: Instant,
    from: Pixels,
    cue: Pixels,
}

impl Slide {
    pub(crate) fn start(previous: Option<Self>, offset: Pixels, now: Instant) -> Self {
        match previous.and_then(|s| s.sample(now)) {
            Some(from) => Self {
                started: now,
                from,
                cue: offset * 0.35,
            },
            None => Self {
                started: now,
                from: offset,
                cue: Pixels::ZERO,
            },
        }
    }

    pub(crate) fn sample(self, now: Instant) -> Option<Pixels> {
        let t = now.duration_since(self.started).as_secs_f32() / MOTION_NORMAL.as_secs_f32();
        if t >= 1. {
            return None;
        }

        let pulse = 16. * t * t * (1. - t) * (1. - t);
        Some(self.from * (1. - ease_out(t)) + self.cue * pulse)
    }
}

pub(crate) fn selection_amount(
    id: ElementId,
    selected: bool,
    window: &mut Window,
    cx: &mut App,
) -> f32 {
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

pub(crate) fn disclosure_body(
    id: impl Into<ElementId>,
    content: Option<impl IntoElement>,
) -> impl IntoElement {
    DisclosureBody {
        id: id.into(),
        content: content.map(IntoElement::into_any_element),
    }
}

#[derive(IntoElement)]
struct DisclosureBody {
    id: ElementId,
    content: Option<AnyElement>,
}

struct DisclosureState {
    transition: Cell<Transition>,
    height: Cell<Pixels>,
}

impl RenderOnce for DisclosureBody {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let now = Instant::now();
        let open = self.content.is_some();
        let target = if open { 1. } else { 0. };

        let state = window.use_keyed_state(self.id, cx, |_, _| DisclosureState {
            transition: Cell::new(Transition::settled(target, now)),
            height: Cell::new(Pixels::ZERO),
        });
        let value = state.read(cx);
        let duration = if open { MOTION_NORMAL } else { MOTION_FAST };

        let next = value
            .transition
            .get()
            .retarget(target, now, duration, cx.reduce_motion());

        value.transition.set(next);
        let (amount, running) = next.sample(now, window);
        let height = value.height.get() * amount;

        div()
            .w_full()
            .flex()
            .flex_col()
            .when(running || !open, |clip| clip.h(height).overflow_hidden())
            .children(self.content.map(|content| {
                div()
                    .w_full()
                    .flex_shrink_0()
                    .relative()
                    .child(content)
                    .on_prepaint(move |bounds, _, cx| state.read(cx).height.set(bounds.size.height))
            }))
    }
}

pub(crate) fn menu_open_up(
    id: impl Into<ElementId>,
    menu: impl IntoElement + Styled + 'static,
) -> impl IntoElement {
    menu.with_animation(
        id,
        Animation::new(MOTION_FAST).with_easing(ease_out),
        popup_entry,
    )
}

pub(crate) fn popup_entry<T: Styled>(panel: T, amount: f32) -> T {
    panel
        .relative()
        .top(SPACE_S1 * (1. - amount))
        .opacity(0.84 + 0.16 * amount)
}

pub(crate) fn state_feedback(started: Option<Instant>, element: Div) -> impl IntoElement {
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
#[path = "../../../test/ui/design_system/motion.rs"]
mod tests;
