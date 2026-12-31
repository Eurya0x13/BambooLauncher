// Copyright 2026, mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
//! MochiPageControl.kt (8cecc3d1). The hold only arms the scrub. Movement selects.
use super::{Pagination, Select, geometry::index_at};
use crate::design_system::{forward_pan, lost_mouse_press, tokens::MOTION_PAGE_SCRUB_HOLD};
use gpui_kit::{
    App, Div, FocusHandle, HitboxBehavior, InteractiveElement as _, MouseButton, MouseDownEvent,
    MouseExitEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _, PinchEvent, Pixels, Point,
    ScrollEvent, Stateful, StatefulInteractiveElement as _, Styled as _, Task, TouchDragEvent,
    TouchPhase, Window, accesskit::Action, canvas,
};
use std::{cell::Cell, rc::Rc, time::Instant};

#[cfg(test)]
mod tests;

type Location = Point<Pixels>;

#[derive(Clone, Copy)]
enum Phase {
    Waiting(Instant),
    Scrub(usize),
    Pan(Pixels),
}

#[derive(Clone, Copy)]
struct Contact {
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
    Pan(TouchPhase, Pixels),
    Release,
}

#[derive(Default)]
struct Pointer {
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

impl Pointer {
    fn take(&self) -> Option<Contact> {
        self.timer.set(None);
        self.contact.take()
    }

    fn cancel(&self, window: &mut Window, cx: &mut App) {
        if let Some(p) = self.take() {
            match p.phase {
                Phase::Pan(_) => {
                    forward_pan(p.start, TouchPhase::Cancelled, Pixels::ZERO, window, cx)
                }
                Phase::Scrub(_) => window.refresh(),
                Phase::Waiting(_) => {}
            }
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

    fn begin(
        self: &Rc<Self>,
        start: Location,
        touch: bool,
        focus: &FocusHandle,
        view: gpui_kit::EntityId,
        window: &mut Window,
        cx: &mut App,
    ) {
        if !active(window) || cx.has_active_drag() || window.default_prevented() {
            return;
        }
        if self.contact.get().is_some() {
            self.cancel(window, cx);
            return;
        }
        focus.focus(window, cx);
        let tuning = bamboo_design::design_system::gesture_tuning(window);
        let delay = if touch {
            tuning.long_press_duration
        } else {
            tuning.long_press_duration.min(MOTION_PAGE_SCRUB_HOLD)
        };
        let deadline = Instant::now() + delay;
        self.contact.set(Some(Contact {
            start,
            slop: tuning.touch_slop,
            touch,
            phase: Phase::Waiting(deadline),
        }));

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
                    && pending.arm(deadline)
                {
                    #[cfg(target_os = "android")]
                    bamboo_design::android::long_press_feedback(cx);
                    cx.notify(view);
                }
            });
        });
        self.timer.set(Some(timer));
        window.prevent_default();
        cx.stop_propagation();
    }

    // Input and the foreground timer can resume in either order after a stalled frame.
    fn arm_on_move(&self, contact: Contact, now: Instant) -> bool {
        matches!(contact.phase, Phase::Waiting(d) if now >= d && self.arm(d))
    }

    fn advance(
        &self,
        mut p: Contact,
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
                let slop = if p.touch { p.slop } else { p.slop * scale };
                if (at - p.start).magnitude() > f64::from(f32::from(slop)) {
                    self.take();
                    if !p.touch || end {
                        return Effect::Yield;
                    }
                    p.phase = Phase::Pan(at.y);
                    self.contact.set(Some(p));
                    return Effect::Pan(TouchPhase::Started, at.y - p.start.y);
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
            Phase::Pan(_) if end => Effect::Pan(TouchPhase::Ended, Pixels::ZERO),
            Phase::Pan(previous) => {
                p.phase = Phase::Pan(at.y);
                self.contact.set(Some(p));
                Effect::Pan(TouchPhase::Moved, at.y - previous)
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

fn choose(select: &Select, index: usize, scrub: bool, window: &mut Window, cx: &mut App) {
    #[cfg(target_os = "android")]
    bamboo_design::android::tick_feedback(cx);
    select(index, scrub, window, cx);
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
    cx: &mut App,
) -> Stateful<Div> {
    let pointer = gesture.0;
    pointer.position.set(position);
    if pointer.layout.replace((pager.pages, rtl)) != (pager.pages, rtl) || !active(window) {
        pointer.cancel(window, cx);
    }

    let keys = pointer.clone();
    let step = select.clone();
    let mut root = root.track_focus(&focus).on_key_down(move |e, window, cx| {
        if !active(window) || e.keystroke.modifiers.modified() {
            return;
        }
        let key = e.keystroke.key.as_str();
        if let Some(index) = key_page(pager, rtl, key) {
            keys.cancel(window, cx);
            if index != pager.current {
                choose(&step, index, false, window, cx);
            }
        } else if key == "escape" && keys.contact.get().is_some() {
            keys.cancel(window, cx);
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
                reader.cancel(window, cx);
                if let Some(index) = pager.neighbor(next) {
                    choose(&step, index, false, window, cx);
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
                    cx.on_blur(&handle, window, move |_, window, cx| {
                        blur.cancel(window, cx)
                    }),
                    cx.observe_window_activation(window, move |_, window, cx| {
                        if !window.is_window_active() {
                            activation.cancel(window, cx);
                        }
                    }),
                    window.observe_window_visibility(move |shown, window, cx| {
                        if !shown.is_visible() {
                            watch.cancel(window, cx);
                        }
                    }),
                ]
            });
            window.insert_hitbox(bounds, HitboxBehavior::Normal)
        },
        move |bounds, hit, window, _| {
            let scale = f32::from(window.rem_size()) / 16.;
            let center = bounds.center().x;
            let view = window.current_view();
            let down = {
                let pointer = pointer.clone();
                let focus = focus.clone();
                move |start, touch, window: &mut Window, cx: &mut App| {
                    pointer.begin(start, touch, &focus, view, window, cx);
                }
            };
            let update = {
                let pointer = pointer.clone();
                move |at: Location, touch, phase, window: &mut Window, cx: &mut App| {
                    let Some(mut p) = pointer.contact.get().filter(|p| p.touch == touch) else {
                        return;
                    };
                    if phase == TouchPhase::Cancelled
                        || !active(window)
                        || !focus.is_focused(window)
                        || cx.has_active_drag()
                    {
                        pointer.cancel(window, cx);
                        return;
                    }
                    let end = phase == TouchPhase::Ended;
                    if !end && pointer.arm_on_move(p, Instant::now()) {
                        #[cfg(target_os = "android")]
                        bamboo_design::android::long_press_feedback(cx);
                        cx.notify(view);
                        p.phase = Phase::Scrub(pointer.pager().current);
                    }
                    match pointer.advance(p, at, end, center, scale, zoom) {
                        Effect::Yield => return,
                        Effect::Consume => {}
                        Effect::Select(index, scrub) => choose(&select, index, scrub, window, cx),
                        Effect::Pan(phase, dy) => forward_pan(p.start, phase, dy, window, cx),
                        Effect::Release => cx.notify(view),
                    }
                    window.prevent_default();
                    cx.stop_propagation();
                }
            };
            let mouse = hit.clone();
            let start = down.clone();
            let other = pointer.clone();
            window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
                if phase.capture() && e.button != MouseButton::Left {
                    other.cancel(window, cx);
                } else if phase.bubble()
                    && e.button == MouseButton::Left
                    && !window.last_input_was_touch()
                    && mouse.is_hovered(window)
                {
                    start(e.position, false, window, cx);
                }
            });
            let drag = update.clone();
            window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                if phase.capture() {
                    let phase = if e.pressed_button == Some(MouseButton::Left) {
                        TouchPhase::Moved
                    } else {
                        TouchPhase::Cancelled
                    };
                    drag(e.position, false, phase, window, cx);
                }
            });
            let release = update.clone();
            window.on_mouse_event(move |e: &MouseUpEvent, phase, window, cx| {
                if phase.capture() && e.button == MouseButton::Left {
                    release(e.position, false, TouchPhase::Ended, window, cx);
                }
            });
            let exit = update.clone();
            window.on_mouse_event(move |e: &MouseExitEvent, phase, window, cx| {
                if phase.capture() && lost_mouse_press(e) {
                    exit(e.position, false, TouchPhase::Cancelled, window, cx);
                }
            });
            let wheel = pointer.clone();
            window.on_mouse_event(move |_: &ScrollEvent, phase, window, cx| {
                if phase.capture() && wheel.contact.get().is_some_and(|p| !p.touch) {
                    wheel.cancel(window, cx);
                }
            });
            window.on_mouse_event(move |e: &PinchEvent, phase, window, cx| {
                if phase.capture()
                    && e.phase == TouchPhase::Started
                    && pointer.contact.get().is_some_and(|p| p.touch)
                {
                    pointer.cancel(window, cx);
                }
            });
            window.on_mouse_event(move |e: &TouchDragEvent, phase, window, cx| {
                if e.phase == TouchPhase::Started {
                    if phase.bubble() && hit.is_hovered(window) {
                        down(e.start_position, true, window, cx);
                    }
                } else if phase.capture() {
                    update(e.position, true, e.phase, window, cx);
                }
            });
        },
    );
    root.child(layer.absolute().inset_0())
}
