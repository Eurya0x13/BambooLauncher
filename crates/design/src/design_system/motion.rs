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
use super::{Spring, spring::damped, spring_progress};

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
    duration: Duration,
    from: Pixels,
    speed: f32,
    cue: Pixels,
}

impl Slide {
    pub fn start(previous: Option<Self>, offset: Pixels, now: Instant) -> Self {
        Self::timed(previous, offset, now, MOTION_NORMAL)
    }

    pub(crate) fn timed(
        previous: Option<Self>,
        offset: Pixels,
        now: Instant,
        duration: Duration,
    ) -> Self {
        match previous.and_then(|s| s.pose(now)) {
            Some((from, speed)) => Self::redirect(from, speed, offset, now, duration),
            None => Self {
                started: now,
                duration,
                from: offset,
                speed: 0.,
                cue: Pixels::ZERO,
            },
        }
    }

    // Speed is the derivative with respect to normalized time.
    pub(crate) fn redirect(
        from: Pixels,
        speed: f32,
        offset: Pixels,
        now: Instant,
        duration: Duration,
    ) -> Self {
        Self {
            started: now,
            duration,
            from,
            speed,
            cue: offset * 0.35,
        }
    }

    fn pose(self, now: Instant) -> Option<(Pixels, f32)> {
        let t = now.duration_since(self.started).as_secs_f32() / self.duration.as_secs_f32();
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

pub fn disclosure_body(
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

pub fn menu_open_up(
    id: impl Into<ElementId>,
    menu: impl IntoElement + Styled + 'static,
) -> impl IntoElement {
    menu.with_animation(
        id,
        Animation::new(MOTION_FAST).with_easing(spring_progress),
        popup_entry,
    )
}

pub fn popup_entry<T: Styled>(panel: T, amount: f32) -> T {
    panel
        .relative()
        .top(SPACE_S1 * (1. - amount))
        .opacity(0.84 + 0.16 * amount)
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
