// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// M3Switch.kt, MochiSpringState.kt and MochiBlurTransitions.Subtle.
use super::*;

use crate::design_system::motion::response::Spring;

#[derive(Clone, Copy)]
pub(super) struct Motion {
    pub(super) position: FollowSpring,
    pub(super) press: FollowSpring,
    pub(super) jelly: FollowSpring,
    pub(super) speed: f32,
    pub(super) icon: f32,
    pub(super) contact: Option<Contact>,
    pub(super) keyboard_pressed: bool,
    pub(super) suppress_click: bool,
    pub(super) pending: Option<(bool, u8)>,
    queued: bool,
    slide: Spring,
    pressure: Spring,
    visibility: Spring,
    previous: f32,
    last: Option<Instant>,
}

impl Motion {
    pub(super) fn new(checked: bool) -> Self {
        let value = f32::from(checked);
        Self {
            position: FollowSpring::rest(value),
            press: FollowSpring::rest(0.),
            jelly: FollowSpring::rest(0.),
            speed: 0.,
            icon: value,
            contact: None,
            keyboard_pressed: false,
            suppress_click: false,
            pending: None,
            queued: false,
            slide: Spring::rest(value),
            pressure: Spring::rest(0.),
            visibility: Spring::rest(value),
            previous: value,
            last: None,
        }
    }

    pub(super) fn snap_drag(&mut self, value: f32) {
        self.pending = None;
        self.slide = Spring::rest(value);
        self.position = self.slide.frame;
    }

    // Only a delivered frame consumes one of the eight write-back opportunities.
    // Multiple renders during the same frame must not reject a slow update.
    pub(super) fn schedule(&mut self, shared: &Rc<Cell<Self>>, window: &Window) {
        if self.queued {
            return;
        }
        if self.pending.is_none() {
            window.request_animation_frame();
            return;
        }

        self.queued = true;
        let shared = shared.clone();
        let view = window.current_view();
        window.on_next_frame(move |_, cx| {
            let mut motion = shared.get();
            motion.frame();
            shared.set(motion);
            cx.notify(view);
        });
    }

    pub(super) fn frame(&mut self) {
        self.queued = false;
        if let Some((_, remaining)) = &mut self.pending {
            *remaining = remaining.saturating_sub(1);
        }
    }

    fn target(&mut self, checked: bool) -> bool {
        if let Some((next, frames)) = self.pending
            && next != checked
            && (frames > 0 || self.held())
        {
            return next;
        }
        self.pending = None;
        checked
    }

    pub(super) fn advance(&mut self, checked: bool, reduce: bool, now: Instant) -> bool {
        let dragging = self.contact.is_some_and(|c| c.base.is_some());
        let target = f32::from(self.target(checked));
        let held = self.held();
        let pressed = f32::from(held || self.keyboard_pressed);
        if reduce {
            let p = if dragging {
                self.position.position.clamp(0., 1.)
            } else {
                target
            };
            self.slide = Spring::rest(p);
            self.position = self.slide.frame;
            self.pressure = Spring::rest(pressed);
            self.press = self.pressure.frame;
            self.icon = f32::from(checked);
            self.visibility = Spring::rest(self.icon);
            self.clear_feedback();
            return self.pending.is_some();
        }

        if !dragging {
            // The release event supplies the initial velocity after snap_drag.
            self.slide.frame = self.position;
            self.position = self.slide.advance(now, target, 0.36, 0.52, 0.0005);
        }
        self.press = self.pressure.advance(now, pressed, 0.28, 1., 0.0005);
        let response = if checked { 0.32 } else { 0.2 };
        self.icon = self
            .visibility
            .advance(now, f32::from(checked), response, 1., 0.001)
            .position
            .clamp(0., 1.);

        self.feedback(now);
        self.last.is_some()
            || self.pending.is_some()
            || self.pressure.running()
            || self.visibility.running()
    }

    fn clear_feedback(&mut self) {
        self.last = None;
        self.jelly = FollowSpring::rest(0.);
        self.speed = 0.;
    }

    fn feedback(&mut self, now: Instant) {
        let p = self.position.position;
        let active = self.slide.running() || self.held();
        let Some(last) = self.last else {
            if active {
                self.last = Some(now);
                self.previous = p;
            }
            return;
        };
        if now <= last {
            return;
        }

        // Only the thumb-speed filter and continuously moving stretch target
        // integrate capped frame deltas. The slide uses its full elapsed time.
        let dt = now
            .saturating_duration_since(last)
            .as_secs_f32()
            .clamp(1e-4, 0.05);
        self.last = Some(now);
        let speed = (p - self.previous).abs() * TRAVEL / dt;
        self.previous = p;
        let tau = if speed >= self.speed { 0.022 } else { 0.010 };
        self.speed += (speed - self.speed) * (1. - (-dt / tau).exp());

        let stretch = pull(p).abs() * 0.7 / f32::from(SWITCH_TRACK_WIDTH);
        self.jelly.step(stretch, dt, 0.32, 0.38);
        if !active && stretch == 0. && self.jelly.settled(0., 0.5) {
            self.clear_feedback();
        }
    }
}

#[cfg(test)]
mod tests;
