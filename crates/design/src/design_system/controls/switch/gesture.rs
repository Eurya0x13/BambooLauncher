// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// M3Switch.kt's m3ThumbDrag, adapted to GPUI's mouse and claimed touch streams.

use super::*;
use crate::design_system::VelocityTracker;
use crate::design_system::motion::{forward_pan, lost_mouse_press};

// ComposeSceneMediator.DesktopViewConfiguration uses 18 dp for mouse input.
const DESKTOP_SLOP: f32 = 18.;
const FLING: f32 = 300.;

#[derive(Clone, Copy)]
pub(super) struct Contact {
    at: Point<Pixels>,
    pub(super) base: Option<f32>,
    pub(super) touch: bool,
    scroll_y: Option<Pixels>,
    tracker: VelocityTracker,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Pan {
    start: Point<Pixels>,
    phase: TouchPhase,
    dy: Pixels,
}

impl Pan {
    fn forward(self, window: &mut Window, cx: &mut App) {
        forward_pan(self.start, self.phase, self.dy, window, cx);
    }
}

impl Motion {
    pub(super) fn held(&self) -> bool {
        self.contact.as_ref().is_some_and(|c| c.scroll_y.is_none())
    }

    pub(super) fn begin(&mut self, at: Point<Pixels>, touch: bool, now: Instant) {
        self.contact = Some(Contact {
            at,
            base: None,
            touch,
            scroll_y: None,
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
    ) -> Option<Pan> {
        let c = self.contact.as_mut()?;
        if let Some(y) = &mut c.scroll_y {
            let dy = at.y - *y;
            *y = at.y;
            return Some(Pan {
                start: c.at,
                phase: TouchPhase::Moved,
                dy,
            });
        }

        let dx = f32::from(at.x - c.at.x) / scale * if rtl { -1. } else { 1. };
        let dy = f32::from(at.y - c.at.y) / scale;
        let slop = if c.touch {
            f32::from(gpui_kit::GestureTuning::default().touch_slop)
        } else {
            DESKTOP_SLOP
        };
        if c.base.is_none() && dy.abs() > slop && dy.abs() > dx.abs() {
            if !c.touch {
                self.cancel();
                return None;
            }

            // A claimed GPUI touch cannot revert to a native pan. Forward the
            // full initial delta, then keep sending window pixels at the down point.
            let start = c.at;
            c.scroll_y = Some(at.y);
            self.suppress_click = true;
            return Some(Pan {
                start,
                phase: TouchPhase::Started,
                dy: at.y - start.y,
            });
        }

        c.tracker.push(now, dx);
        if c.base.is_none() && dx.abs() <= slop {
            return None;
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
        None
    }

    fn end_pan(&mut self, cancel: bool) -> Option<Pan> {
        let c = self.contact.as_ref()?;
        c.scroll_y?;
        let start = c.at;
        self.contact = None;
        Some(Pan {
            start,
            phase: if cancel {
                TouchPhase::Cancelled
            } else {
                TouchPhase::Ended
            },
            dy: Pixels::ZERO,
        })
    }

    pub(super) fn cancel(&mut self) {
        self.contact = None;
        self.suppress_click = true;
    }

    pub(super) fn release(&mut self, checked: bool) -> Option<bool> {
        let c = self.contact.take()?;
        if c.scroll_y.is_some() {
            return None;
        }

        if c.base.is_none() {
            // GPUI's Switch owns desktop clicks, keyboard and accessibility.
            return c.touch.then_some(!checked);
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
        self.motion.get().contact.is_some_and(|c| c.touch == touch)
    }

    fn begin(&self, at: Point<Pixels>, touch: bool) {
        let mut state = self.motion.get();
        state.begin(at, touch, Instant::now());
        self.motion.set(state);
    }

    fn move_to(&self, at: Point<Pixels>, window: &mut Window, cx: &mut App) {
        let mut state = self.motion.get();
        let scale = self.track.size.width / SWITCH_TRACK_WIDTH;
        let pan = state.drag(at, scale, self.rtl, self.reduce, Instant::now());
        self.motion.set(state);
        if let Some(pan) = pan {
            pan.forward(window, cx);
        } else if state.contact.is_some_and(|c| c.base.is_some()) {
            window.prevent_default();
        }
    }

    fn end(&self, cancel: bool, window: &mut Window, cx: &mut App) {
        let mut state = self.motion.get();
        if let Some(pan) = state.end_pan(cancel) {
            self.motion.set(state);
            pan.forward(window, cx);
            return;
        }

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
                    down.begin(e.position, false);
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
                        moving.move_to(e.position, window, cx);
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
                    gesture.begin(e.start_position, true);
                } else if !gesture.active(true) {
                    return;
                } else if window.default_prevented() {
                    gesture.end(true, window, cx);
                    cx.notify(view);
                    return;
                }

                window.prevent_default();
                cx.stop_propagation();
                match e.phase {
                    TouchPhase::Started => {}
                    TouchPhase::Moved => gesture.move_to(e.position, window, cx),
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
