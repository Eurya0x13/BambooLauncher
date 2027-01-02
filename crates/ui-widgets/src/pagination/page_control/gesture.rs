// Copyright 2026, mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
//! MochiPageControl.kt (8cecc3d1). The hold only arms the scrub. Movement selects.
use super::{Pagination, Select, geometry::index_at};
use crate::design_system::{AxisDrag, tokens::MOTION_PAGE_SCRUB_HOLD};
use bamboo_design::pointer::{HoldClaim, axis_drag_with_hold};
use gpui_kit::{
    App, Div, FocusHandle, HitboxBehavior, InteractiveElement as _, ParentElement as _, Pixels,
    Point, PointerEvent, PointerKind, ScrollEvent, Stateful, StatefulInteractiveElement as _,
    Styled as _, Task, TouchId, TouchPhase, Window, accesskit::Action, canvas,
};
use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

#[cfg(test)]
mod tests;

type Location = Point<Pixels>;

#[derive(Clone, Copy)]
enum Phase {
    Waiting(Instant),
    Scrub(usize),
}

#[derive(Clone, Copy)]
struct Contact {
    id: TouchId,
    start: Location,
    slop: Pixels,
    touch: bool,
    phase: Phase,
}

#[derive(Debug, PartialEq)]
enum Effect {
    Yield,
    Consume,
    Select(usize, bool),
    Release,
}

#[derive(Default)]
struct Pointer {
    #[cfg(target_os = "android")]
    ticks: bamboo_design::android::Ticks,
    contact: Cell<Option<Contact>>,
    timer: Cell<Option<Task<()>>>,
    position: Cell<f32>,
    layout: Cell<(usize, bool)>,
}

#[derive(Default, Clone)]
pub(super) struct Gesture(Rc<Pointer>);

impl Gesture {
    pub(super) fn scrubbing(&self) -> bool {
        self.0
            .contact
            .get()
            .is_some_and(|p| matches!(p.phase, Phase::Scrub(_)))
    }
}

// MochiPageControl caps the hold at 300 ms even when system long-press is slower.
fn scrub_delay(system: Duration, touch: bool, launcher: bool) -> Duration {
    if !touch {
        MOTION_PAGE_SCRUB_HOLD
    } else if launcher {
        system.min(MOTION_PAGE_SCRUB_HOLD)
    } else {
        system
    }
}

impl Pointer {
    fn take(&self) -> Option<Contact> {
        self.timer.set(None);
        self.contact.take()
    }

    fn cancel(&self, window: &mut Window) {
        if self
            .take()
            .is_some_and(|p| matches!(p.phase, Phase::Scrub(_)))
        {
            window.refresh();
        }
    }

    fn pager(&self) -> Pagination {
        Pagination::new(self.position.get().round() as usize, self.layout.get().0)
    }

    fn arm(&self, deadline: Instant) -> bool {
        let Some(mut p) = self.contact.get() else {
            return false;
        };
        if !matches!(p.phase, Phase::Waiting(d) if d == deadline) {
            return false;
        }
        p.phase = Phase::Scrub(self.pager().current);
        self.contact.set(Some(p));
        true
    }

    fn start(&self, contact: Contact) -> bool {
        // After repaint a second finger can hit a fresh listener. Leave the
        // first finger's pending timer or live scrub alone.
        if self.contact.get().is_some() {
            return false;
        }
        self.contact.set(Some(contact));
        true
    }

    fn begin(
        self: &Rc<Self>,
        event: &PointerEvent,
        claim: HoldClaim,
        focus: &FocusHandle,
        view: gpui_kit::EntityId,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        if !active(window) || cx.has_active_drag() {
            return false;
        }
        let touch = event.kind == PointerKind::Touch;
        let tuning = bamboo_design::design_system::gesture_tuning(window);
        #[cfg(target_os = "android")]
        let launcher = bamboo_design::android::launcher(cx);
        #[cfg(not(target_os = "android"))]
        let launcher = true;
        let delay = scrub_delay(tuning.long_press_duration, touch, launcher);
        let deadline = Instant::now() + delay;
        if !self.start(Contact {
            id: event.event.id,
            start: event.event.position,
            slop: claim.slop(),
            touch,
            phase: Phase::Waiting(deadline),
        }) {
            return false;
        }
        focus.focus(window, cx);

        let pending = Rc::downgrade(self);
        let handle = focus.clone();
        let timer = window.spawn(cx, async move |cx| {
            cx.background_executor()
                .timer(deadline.saturating_duration_since(Instant::now()))
                .await;
            let Some(pending) = pending.upgrade() else {
                return;
            };
            let _ = cx.update(|window, cx| {
                if active(window)
                    && handle.is_focused(window)
                    && !cx.has_active_drag()
                    && pending
                        .contact
                        .get()
                        .is_some_and(|p| matches!(p.phase, Phase::Waiting(d) if d == deadline))
                    && claim.try_claim(window)
                    && pending.arm(deadline)
                {
                    #[cfg(target_os = "android")]
                    if touch {
                        bamboo_design::android::long_press_feedback(cx);
                    }
                    cx.notify(view);
                }
            });
        });
        self.timer.set(Some(timer));
        true
    }

    // Input and the foreground timer can resume in either order after a stalled frame.
    fn arm_on_move(&self, contact: Contact, now: Instant) -> bool {
        matches!(contact.phase, Phase::Waiting(d) if now >= d && self.arm(d))
    }

    fn advance(
        &self,
        p: Contact,
        at: Location,
        end: bool,
        center: Pixels,
        scale: f32,
        zoom: f32,
    ) -> Effect {
        if end {
            self.take();
        }
        match p.phase {
            Phase::Waiting(deadline) => {
                if (at - p.start).magnitude() > f64::from(p.slop) {
                    self.take();
                    // Leave the physical stream to the parent, including the first delta.
                    return Effect::Yield;
                }
                if !end {
                    return Effect::Yield;
                }
                let forward = (p.start.x >= center) != self.layout.get().1;
                if Instant::now() < deadline
                    && let Some(i) = self.pager().neighbor(forward)
                {
                    return Effect::Select(i, false);
                }
                Effect::Consume
            }
            Phase::Scrub(_) if end => Effect::Release,
            Phase::Scrub(_) => {
                let dx = f32::from(at.x - center) / (scale * zoom);
                self.scrub(dx)
                    .map_or(Effect::Consume, |i| Effect::Select(i, true))
            }
        }
    }

    fn scrub(&self, dx: f32) -> Option<usize> {
        let mut p = self.contact.get()?;
        let Phase::Scrub(last) = p.phase else {
            return None;
        };
        let (pages, rtl) = self.layout.get();
        let index = index_at(if rtl { -dx } else { dx }, self.position.get(), pages);
        if index == last {
            return None;
        }
        p.phase = Phase::Scrub(index);
        self.contact.set(Some(p));
        Some(index)
    }
}

fn active(window: &Window) -> bool {
    window.is_visible() && window.is_window_active()
}

#[cfg(any(test, target_os = "android"))]
impl Effect {
    fn should_tick(&self, contact: Contact, armed_on_move: bool) -> bool {
        // A delayed hold can arm and cross a page in the same move. The hold wins.
        contact.touch && !armed_on_move && matches!(self, Self::Select(..))
    }
}

fn key_page(pager: Pagination, rtl: bool, key: &str) -> Option<usize> {
    let next = match key {
        "left" => rtl,
        "right" => !rtl,
        "up" | "pageup" => false,
        "down" | "pagedown" => true,
        "home" => return Some(0),
        "end" => return Some(pager.pages.saturating_sub(1)),
        _ => return None,
    };
    Some(pager.neighbor(next).unwrap_or(pager.current))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn bind(
    root: Stateful<Div>,
    focus: FocusHandle,
    pager: Pagination,
    rtl: bool,
    position: f32,
    zoom: f32,
    gesture: Gesture,
    select: Select,
    window: &mut Window,
    _cx: &mut App,
) -> Stateful<Div> {
    let pointer = gesture.0;
    pointer.position.set(position);
    if pointer.layout.replace((pager.pages, rtl)) != (pager.pages, rtl) || !active(window) {
        pointer.cancel(window);
    }

    let keys = pointer.clone();
    let step = select.clone();
    let mut root = root.track_focus(&focus).on_key_down(move |e, window, cx| {
        if !active(window) || e.keystroke.modifiers.modified() {
            return;
        }
        let key = e.keystroke.key.as_str();
        if let Some(index) = key_page(pager, rtl, key) {
            keys.cancel(window);
            if index != pager.current {
                step(index, false, window, cx);
            }
        } else if key == "escape" && keys.contact.get().is_some() {
            keys.cancel(window);
        } else {
            return;
        }
        window.prevent_default();
        cx.stop_propagation();
    });
    for (action, next) in [(Action::Increment, true), (Action::Decrement, false)] {
        let reader = pointer.clone();
        let step = select.clone();
        root = root.on_a11y_action(action, move |_, window, cx| {
            if active(window) {
                reader.cancel(window);
                if let Some(index) = pager.neighbor(next) {
                    step(index, false, window, cx);
                }
            }
        });
    }

    let watch = pointer.clone();
    let handle = focus.clone();
    let layer = canvas(
        move |bounds, window, cx| {
            // Use the root's element namespace. A blur and reactivation may both
            // occur between frames, including while the one-shot timer sleeps.
            window.use_keyed_state("page-control-watch", cx, |window, cx| {
                let blur = watch.clone();
                let activation = watch.clone();
                [
                    cx.on_blur(&handle, window, move |_, window, _| blur.cancel(window)),
                    cx.observe_window_activation(window, move |_, window, _| {
                        if !window.is_window_active() {
                            activation.cancel(window);
                        }
                    }),
                    window.observe_window_visibility(move |shown, window, _| {
                        if !shown.is_visible() {
                            watch.cancel(window);
                        }
                    }),
                ]
            });
            window.insert_hitbox(bounds, HitboxBehavior::Normal)
        },
        move |_, hit, window, _| {
            let view = window.current_view();
            let wheel = pointer.clone();
            window.on_mouse_event(move |_: &ScrollEvent, phase, window, _| {
                if phase.capture() && wheel.contact.get().is_some_and(|p| !p.touch) {
                    wheel.cancel(window);
                }
            });
            axis_drag_with_hold(
                &hit,
                AxisDrag::Horizontal,
                window,
                move |event, claim, window, cx| {
                    let e = &event.event;
                    if e.phase == TouchPhase::Started {
                        return pointer.begin(event, claim, &focus, view, window, cx);
                    }
                    let Some(mut p) = pointer.contact.get().filter(|p| p.id == e.id) else {
                        return false;
                    };
                    if e.phase == TouchPhase::Cancelled
                        || !active(window)
                        || !focus.is_focused(window)
                        || cx.has_active_drag()
                    {
                        pointer.cancel(window);
                        return false;
                    }
                    let end = e.phase == TouchPhase::Ended;
                    let armed = !end && pointer.arm_on_move(p, Instant::now());
                    if armed {
                        event.consume_move();
                        #[cfg(target_os = "android")]
                        if p.touch {
                            bamboo_design::android::long_press_feedback(cx);
                        }
                        cx.notify(view);
                        p.phase = Phase::Scrub(pointer.pager().current);
                    }
                    let center = event.bounds().center().x;
                    let scale = f32::from(window.rem_size()) / 16.;
                    let effect = pointer.advance(p, e.position, end, center, scale, zoom);
                    #[cfg(target_os = "android")]
                    if effect.should_tick(p, armed) {
                        pointer.ticks.tick(cx);
                    }
                    match effect {
                        Effect::Yield => return pointer.contact.get().is_some(),
                        Effect::Consume => {}
                        Effect::Select(index, scrub) => select(index, scrub, window, cx),
                        Effect::Release => cx.notify(view),
                    }
                    if end {
                        event.consume_down();
                    }
                    true
                },
            );
        },
    );
    root.child(layer.absolute().inset_0())
}
