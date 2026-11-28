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

use super::tokens::{MOTION_FAST, MOTION_NORMAL, SPACE_S2};

#[derive(Clone, Copy)]
struct Transition {
    from: f32,
    to: f32,
    started: Instant,
}

impl Transition {
    fn settled(value: f32, now: Instant) -> Self {
        Self {
            from: value,
            to: value,
            started: now,
        }
    }

    fn value(self, now: Instant, duration: Duration) -> f32 {
        self.from + (self.to - self.from) * progress(self.started, now, duration)
    }

    fn retarget(self, target: f32, now: Instant, duration: Duration, reduce_motion: bool) -> Self {
        if reduce_motion {
            Self::settled(target, now)
        } else if self.to == target {
            self
        } else {
            Self {
                from: self.value(now, duration),
                to: target,
                started: now,
            }
        }
    }

    fn sample(self, now: Instant, duration: Duration, window: &Window) -> (f32, bool) {
        let running = self.from != self.to && now.duration_since(self.started) < duration;
        if running {
            window.request_animation_frame();
        }
        (self.value(now, duration), running)
    }
}

fn progress(started: Instant, now: Instant, duration: Duration) -> f32 {
    let fraction = (now.duration_since(started).as_secs_f32() / duration.as_secs_f32()).min(1.);
    1. - (1. - fraction).powi(3)
}

pub(super) fn selection_amount(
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
    next.sample(now, MOTION_FAST, window).0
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
        let next = value
            .transition
            .get()
            .retarget(target, now, MOTION_NORMAL, cx.reduce_motion());
        value.transition.set(next);
        let (amount, running) = next.sample(now, MOTION_NORMAL, window);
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
        Animation::new(MOTION_NORMAL).with_easing(|t| 1. - (1. - t).powi(3)),
        |menu, amount| {
            menu.relative()
                .top(SPACE_S2 * (1. - amount))
                .opacity(0.84 + 0.16 * amount)
        },
    )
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
                element.opacity(0.55 + 0.45 * progress(started, now, MOTION_FAST))
            },
        )
    }
}

#[cfg(test)]
#[path = "../../../test/ui/design_system/motion.rs"]
mod tests;
