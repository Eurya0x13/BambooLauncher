// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// M3Switch.kt's m3ThumbDrag, adapted to the shared pointer stream.

use super::*;
use crate::design_system::{AxisDrag, VelocityTracker, gesture_tuning};
use crate::pointer::axis_drag;
use gpui_kit::PointerKind;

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
    scale: f32,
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

    fn end(&self, cancel: bool, claimed: bool, window: &mut Window, cx: &mut App) {
        let mut state = self.motion.get();
        #[cfg(target_os = "android")]
        let touch = self.active(true);
        let change = if cancel {
            state.cancel();
            None
        } else {
            // A short mouse drag may cross the shared desktop threshold before
            // the M3 thumb moves. GPUI omits the click once movement is claimed.
            let short_mouse = claimed && !state.suppress_click && self.active(false);
            state
                .release(self.checked)
                .or(short_mouse.then_some(!self.checked))
        };
        self.motion.set(state);
        if let Some(next) = change {
            #[cfg(target_os = "android")]
            if touch {
                use crate::android::{Haptic, feedback};
                let kind = if next {
                    Haptic::ToggleOn
                } else {
                    Haptic::ToggleOff
                };
                feedback(cx, kind);
            }
            (self.change)(&next, window, cx);
        }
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
            let gesture = Gesture {
                motion,
                scale: track_bounds(bounds, window.rem_size()).size.width / SWITCH_TRACK_WIDTH,
                checked,
                change,
            };
            let mut clock = None;
            axis_drag(&hit, AxisDrag::Horizontal, window, move |e, window, cx| {
                let touch = e.kind == PointerKind::Touch;
                let mut state = gesture.motion.get();
                if e.phase == TouchPhase::Started {
                    if state.held() {
                        return false;
                    }
                    let now = Instant::now();
                    clock = Some((e.time_ns, now));
                    let slop = touch.then(|| gesture_tuning(window).touch_slop);
                    state.start(e.position, slop, now);
                    gesture.motion.set(state);
                } else if !gesture.active(touch) {
                    return false;
                } else if e.phase == TouchPhase::Moved {
                    let Some((start, at)) = clock else {
                        return false;
                    };
                    let dt = Duration::from_nanos(e.time_ns.saturating_sub(start));
                    let sample = at.checked_add(dt).unwrap_or(at);
                    state.drag(e.position, gesture.scale, rtl, reduce, sample);
                    gesture.motion.set(state);
                } else {
                    let cancel = e.phase == TouchPhase::Cancelled
                        || (!e.bounds().contains(&e.position) && !state.suppress_click);
                    if e.phase == TouchPhase::Ended && (touch || state.suppress_click || cancel) {
                        e.consume_down();
                    }
                    gesture.end(cancel, e.move_consumed(), window, cx);
                }
                cx.notify(view);
                true
            });
        },
    )
    .absolute()
    .inset_0()
}

#[cfg(test)]
mod tests;
