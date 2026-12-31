// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// M3Switch.kt's m3ThumbDrag, adapted to GPUI's mouse and claimed touch streams.

use super::*;
use crate::design_system::VelocityTracker;
use crate::design_system::motion::lost_mouse_press;

// ComposeSceneMediator.DesktopViewConfiguration uses 18 dp for mouse input.
const DESKTOP_SLOP: f32 = 18.;
const FLING: f32 = 300.;

#[derive(Clone, Copy)]
pub(super) struct Contact {
    at: Point<Pixels>,
    pub(super) base: Option<f32>,
    touch_slop: Option<Pixels>,
    tracker: VelocityTracker,
}

impl Motion {
    pub(super) fn held(&self) -> bool {
        self.contact.is_some()
    }

    #[cfg(test)]
    pub(super) fn begin(&mut self, at: Point<Pixels>, touch: bool, now: Instant) {
        self.start(
            at,
            touch.then_some(crate::design_system::gesture::TouchThresholds::TEST.slop),
            now,
        );
    }

    fn start(&mut self, at: Point<Pixels>, touch_slop: Option<Pixels>, now: Instant) {
        self.contact = Some(Contact {
            at,
            base: None,
            touch_slop,
            tracker: VelocityTracker::new(now),
        });
        self.suppress_click = false;
    }

    pub(super) fn drag(
        &mut self,
        at: Point<Pixels>,
        scale: f32,
        rtl: bool,
        reduce: bool,
        now: Instant,
    ) {
        let Some(c) = self.contact.as_mut() else {
            return;
        };
        let dx = f32::from(at.x - c.at.x) / scale * if rtl { -1. } else { 1. };
        let dy = f32::from(at.y - c.at.y) / scale;
        let slop = if let Some(slop) = c.touch_slop {
            f32::from(slop) / scale
        } else {
            DESKTOP_SLOP
        };
        // GPUI sends Cancelled before dispatching the first vertical scroll.
        // A mouse drag can also leave the control without a scroll gesture.
        if c.base.is_none() && dy.abs() > slop && dy.abs() > dx.abs() {
            self.cancel();
            return;
        }

        c.tracker.push(now, dx);
        if c.base.is_none() && dx.abs() <= slop {
            return;
        }

        // Take the live thumb position when the drag wins. Keep the original
        // slop direction even if the pointer crosses back through its origin.
        let base = *c
            .base
            .get_or_insert_with(|| self.position.position * TRAVEL - slop.copysign(dx));
        let raw = (base + dx) / TRAVEL;
        self.snap_drag(if reduce {
            raw.clamp(0., 1.)
        } else {
            drag_progress(raw)
        });
        self.suppress_click = true;
    }

    pub(super) fn cancel(&mut self) {
        self.contact = None;
        self.suppress_click = true;
    }

    pub(super) fn release(&mut self, checked: bool) -> Option<bool> {
        let c = self.contact.take()?;
        if c.base.is_none() {
            // GPUI's Switch owns desktop clicks, keyboard and accessibility.
            return c.touch_slop.is_some().then_some(!checked);
        }

        // M3 samples down and move only. The up event never adds a stationary
        // point or changes the last position that the user actually dragged to.
        let velocity = c.tracker.velocity();
        let p = self.position.position;
        let target = if velocity.abs() > FLING {
            velocity > 0.
        } else {
            p > 0.5
        };
        let scale = if (0. ..=1.).contains(&p) { 1. } else { 0.3 };
        self.position.velocity = (velocity / TRAVEL).clamp(-12., 12.) * scale;
        self.pending = Some((target, WRITE_BACK_FRAMES));
        (target != checked).then_some(target)
    }
}

// The minimum hit target may be wider than the track at compact scales.
fn track_bounds(hit: Bounds<Pixels>, rem: Pixels) -> Bounds<Pixels> {
    let width = ui_length(SWITCH_TRACK_WIDTH).to_pixels(rem);
    let height = ui_length(SWITCH_TRACK_HEIGHT).to_pixels(rem);
    Bounds::centered_at(hit.center(), size(width, height))
}

struct Gesture {
    motion: Rc<Cell<Motion>>,
    bounds: Bounds<Pixels>,
    track: Bounds<Pixels>,
    rtl: bool,
    reduce: bool,
    checked: bool,
    change: Change,
}

impl Gesture {
    fn active(&self, touch: bool) -> bool {
        self.motion
            .get()
            .contact
            .is_some_and(|c| c.touch_slop.is_some() == touch)
    }

    fn begin(&self, at: Point<Pixels>, touch_slop: Option<Pixels>) {
        let mut state = self.motion.get();
        state.start(at, touch_slop, Instant::now());
        self.motion.set(state);
    }

    fn move_to(&self, at: Point<Pixels>, window: &mut Window) {
        let mut state = self.motion.get();
        let scale = self.track.size.width / SWITCH_TRACK_WIDTH;
        state.drag(at, scale, self.rtl, self.reduce, Instant::now());
        self.motion.set(state);
        if state.contact.is_some_and(|c| c.base.is_some()) {
            window.prevent_default();
        }
    }

    fn end(&self, cancel: bool, window: &mut Window, cx: &mut App) {
        let mut state = self.motion.get();
        let change = if cancel {
            state.cancel();
            None
        } else {
            state.release(self.checked)
        };
        self.motion.set(state);
        if let Some(next) = change {
            (self.change)(&next, window, cx);
        }
    }

    fn release(&self, at: Point<Pixels>, window: &mut Window, cx: &mut App) {
        let cancel = !window.is_window_active()
            || (!self.bounds.contains(&at) && !self.motion.get().suppress_click);
        self.end(cancel, window, cx);
    }
}

pub(super) fn gesture_sensor(
    motion: Rc<Cell<Motion>>,
    checked: bool,
    rtl: bool,
    reduce: bool,
    change: Change,
) -> impl IntoElement {
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |bounds, hit, window, _| {
            let view = window.current_view();
            let gesture = Rc::new(Gesture {
                motion,
                bounds,
                track: track_bounds(bounds, window.rem_size()),
                checked,
                rtl,
                reduce,
                change,
            });
            let down = gesture.clone();
            let area = hit.clone();
            window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
                if phase.capture()
                    && e.button == MouseButton::Left
                    && !window.last_input_was_touch()
                    && !window.default_prevented()
                    && area.is_hovered(window)
                    && !down.active(true)
                {
                    down.begin(e.position, None);
                    cx.notify(view);
                }
            });
            let moving = gesture.clone();
            window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                if phase.capture() && moving.active(false) {
                    if e.pressed_button == Some(MouseButton::Left)
                        && !window.default_prevented()
                        && !cx.has_active_drag()
                    {
                        moving.move_to(e.position, window);
                    } else {
                        moving.end(true, window, cx);
                    }
                    cx.notify(view);
                }
            });
            let up = gesture.clone();
            window.on_mouse_event(move |e: &MouseUpEvent, phase, window, cx| {
                if phase.capture() && e.button == MouseButton::Left && up.active(false) {
                    if window.default_prevented() || cx.has_active_drag() {
                        up.end(true, window, cx);
                    } else {
                        up.release(e.position, window, cx);
                    }
                    cx.notify(view);
                }
            });
            let exit = gesture.clone();
            window.on_mouse_event(move |e: &MouseExitEvent, phase, window, cx| {
                if phase.capture() && lost_mouse_press(e) && exit.active(false) {
                    exit.end(true, window, cx);
                    cx.notify(view);
                }
            });
            window.on_mouse_event(move |e: &TouchDragEvent, phase, window, cx| {
                if !phase.bubble() {
                    return;
                }
                if e.phase == TouchPhase::Started {
                    if window.default_prevented() || !hit.is_hovered(window) {
                        return;
                    }
                    let slop = crate::design_system::gesture_tuning(window).touch_slop;
                    gesture.begin(e.start_position, Some(slop));
                } else if !gesture.active(true) {
                    return;
                } else if window.default_prevented() {
                    gesture.end(true, window, cx);
                    cx.notify(view);
                    return;
                }

                if e.phase == TouchPhase::Started {
                    window.claim_horizontal_touch_drag();
                } else {
                    window.prevent_default();
                }
                cx.stop_propagation();
                match e.phase {
                    TouchPhase::Started => {}
                    TouchPhase::Moved => gesture.move_to(e.position, window),
                    TouchPhase::Cancelled => gesture.end(true, window, cx),
                    TouchPhase::Ended => gesture.release(e.position, window, cx),
                }
                cx.notify(view);
            });
        },
    )
    .absolute()
    .inset_0()
}

#[cfg(test)]
mod tests;
