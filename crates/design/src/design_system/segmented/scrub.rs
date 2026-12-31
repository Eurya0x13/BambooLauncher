// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// MochiSegmentedControl.kt: lift only the selected thumb. A press elsewhere
// waits for the release position and lets a vertical pan scroll the parent.

use super::lift::Feedback;
use crate::design_system::{gesture::TouchThresholds, motion::lost_mouse_press, tokens::logical};
use gpui_kit::{
    App, Bounds, Hitbox, MouseButton, MouseDownEvent, MouseExitEvent, MouseMoveEvent, MouseUpEvent,
    Pixels, Point, TouchDragEvent, TouchPhase, Window,
};
use std::{cell::Cell, rc::Rc, time::Instant};

pub(super) type Select = Rc<dyn Fn(&usize, &mut Window, &mut App)>;

#[derive(Clone)]
pub(super) struct Scrub {
    pub count: usize,
    pub widths: Option<Rc<[f32]>>,
    pub rtl: bool,
    pub select: Select,
}

#[derive(Clone, Copy)]
pub(super) struct Contact {
    began: Instant,
    start: Point<Pixels>,
    index: usize,
    count: usize,
    touch: Option<TouchThresholds>,
    rtl: bool,
    origin: f32,
    slot_delta: Option<f32>,
    pitch: f32,
    scale: f32,
    on_thumb: bool,
    scrolling: bool,
    inside: bool,
    delta: [f32; 2],
    moved: bool,
}

#[derive(Clone, Copy)]
pub(super) struct Drag {
    pub offset: f32,
    pub shift: [f32; 2],
}

fn rubber_band(amount: f32, dimension: f32, limit: f32) -> f32 {
    let pull = (1. - 1. / (amount.abs() * 0.55 / dimension + 1.)) * dimension;
    amount.signum() * pull / (1. + pull / limit)
}

impl Contact {
    fn begin(
        start: Point<Pixels>,
        index: usize,
        count: usize,
        touch: Option<TouchThresholds>,
        pitch: f32,
    ) -> Option<Self> {
        (pitch > 0. && count > 1 && index < count).then_some(Self {
            began: Instant::now(),
            start,
            index,
            count,
            touch,
            rtl: false,
            origin: index as f32,
            slot_delta: None,
            pitch,
            scale: 1.,
            on_thumb: true,
            scrolling: false,
            inside: true,
            delta: [0.; 2],
            moved: false,
        })
    }

    // A tap already moves the thumb. Reserve the secondary text dimming for
    // a sustained press, otherwise one dark frame flashes before the slide.
    pub(super) fn waiting(self, now: Instant) -> bool {
        self.pressed().is_some()
            && now.saturating_duration_since(self.began)
                < self
                    .touch
                    .map_or(super::super::press::ROW_DELAY, |t| t.tap_timeout)
    }

    pub(super) fn pressed(self) -> Option<usize> {
        if self.on_thumb || self.scrolling || !self.inside {
            return None;
        }
        Some(self.origin.round().clamp(0., (self.count - 1) as f32) as usize)
    }

    fn drag(&mut self, at: Point<Pixels>, track: Bounds<Pixels>) {
        let dx = f32::from(at.x - self.start.x);
        let dy = f32::from(at.y - self.start.y);
        // The thumb follows before slop. Only committing it and giving a vertical
        // swipe to the parent require the platform threshold.
        let slop = if let Some(touch) = self.touch {
            f32::from(touch.slop)
        } else {
            18. * self.scale
        };
        self.delta = [dx, dy];
        if self.scrolling {
            return;
        }
        if !self.moved
            && (self.touch.is_some() || !self.on_thumb)
            && dy.abs() > slop
            && dy.abs() >= dx.abs()
        {
            self.scrolling = true;
            return;
        }
        self.moved |= dx.abs() > slop;
        if !self.on_thumb {
            let height = gpui_kit::px(logical::SPACE_S9 * self.scale);
            self.inside = (track.left()..=track.right()).contains(&at.x)
                && (at.y - track.center().y).abs() <= height;
        }
    }

    fn position(self, pitch: f32, rtl: bool) -> Option<f32> {
        if let Some(delta) = self.slot_delta {
            return Some(self.origin + delta);
        }
        let delta = self.delta[0];
        (pitch > 0.).then(|| self.origin + (if rtl { -delta } else { delta }) / pitch)
    }

    fn finish(self, pitch: f32, rtl: bool, cancelled: bool) -> Option<usize> {
        if cancelled || self.scrolling || (self.on_thumb && !self.moved) || !self.inside {
            return None;
        }
        let pos = self.position(pitch, rtl)?;
        let target = (pos + 0.5).floor().clamp(0., (self.count - 1) as f32) as usize;
        (target != self.index).then_some(target)
    }

    fn offset(self, pitch: f32, rtl: bool) -> Option<f32> {
        let pos = self.position(pitch, rtl)?;
        let edge = pos.clamp(0., (self.count - 1) as f32);
        // TabBarState.target: outside the track the finger pulls against a rubber band.
        let over = pos - edge;
        let shown = edge + rubber_band(over, 1., 0.35);
        Some(shown - self.index as f32)
    }

    pub(super) fn sample(self, rtl: bool) -> Option<Drag> {
        if !self.on_thumb || self.scrolling {
            return None;
        }
        let [dx, dy] = self.delta.map(|v| v / self.scale);
        let width = self.pitch * self.count as f32 / self.scale + 2. * logical::SPACE_MICRO;
        Some(Drag {
            offset: self.offset(self.pitch, rtl).unwrap_or_default(),
            shift: [
                rubber_band(dx, width, logical::SPACE_S1),
                rubber_band(dy, logical::SPACE_S9 * 4., logical::SPACE_MICRO),
            ],
        })
    }
}

/// TabBarState.release waits for the controlled value to catch up. Count delivered
/// frames, not repeated renders of the same frame.
#[derive(Default)]
pub(super) struct Pointer {
    pub(super) contact: Cell<Option<Contact>>,
    feedback: Cell<Feedback>,
    pending: Cell<Option<Landing>>,
    pub(super) consumed: Cell<bool>,
    queued: Cell<bool>,
}

#[derive(Clone, Copy)]
struct Landing {
    from: usize,
    target: usize,
    frames: u8,
}

impl Pointer {
    // Keyboard activation supersedes an unacknowledged drop. Keep the pointer
    // click suppressed through release, even if cancellation causes a repaint.
    pub(super) fn interrupt(&self) -> bool {
        let pending = self.pending.take().is_some();
        if self.contact.get().is_some_and(|c| !c.scrolling) {
            self.record(None, Instant::now());
            true
        } else {
            pending
        }
    }

    pub(super) fn feedback(&self, now: Instant, reduced: bool) -> (Feedback, bool) {
        let contact = self.contact.get();
        let thumb = contact.is_some_and(|p| p.on_thumb && !p.scrolling);
        let mut feedback = self.feedback.get();
        let moving = feedback.advance(thumb, now, reduced);
        self.feedback.set(feedback);
        (feedback, moving)
    }

    // Sample the press edges even if both events land between paints. Motion
    // samples only update the target. The follow springs integrate once per frame.
    fn record(&self, next: Option<Contact>, now: Instant) -> Option<Contact> {
        let old = self.contact.replace(next);
        let pressed = |p: Option<Contact>| p.is_some_and(|p| p.on_thumb && !p.scrolling);
        if pressed(old) != pressed(next) {
            self.feedback(now, false);
        }
        old
    }

    pub(super) fn sync(&self, index: usize, count: usize, rtl: bool, active: bool) -> usize {
        // Mochi keys pointer input on item count and layout direction. A write-back
        // during a new press must not release the thumb or change its finger origin.
        if !active || index >= count {
            self.contact.set(None);
            self.pending.set(None);
            return index;
        }
        if let Some(mut contact) = self.contact.get() {
            contact.index = index;
            self.contact
                .set((contact.count == count && contact.rtl == rtl).then_some(contact));
        }
        if let Some(drop) = self.pending.get()
            && drop.target < count
            && drop.from == index
            && drop.frames > 0
        {
            return drop.target;
        }
        self.pending.set(None);
        index
    }

    fn released(&self, contact: Contact, target: usize) {
        if contact.on_thumb {
            self.pending.set(Some(Landing {
                from: contact.index,
                target,
                frames: 6,
            }));
        }
    }

    fn frame(&self) {
        self.queued.set(false);
        if let Some(mut drop) = self.pending.get() {
            drop.frames = drop.frames.saturating_sub(1);
            self.pending.set(Some(drop));
        }
    }

    pub(super) fn schedule(self: &Rc<Self>, window: &Window) {
        if self.pending.get().is_none() || self.queued.replace(true) {
            return;
        }
        let pointer = self.clone();
        let view = window.current_view();
        window.on_next_frame(move |_, cx| {
            pointer.frame();
            cx.notify(view);
        });
    }
}

/// Continuous cell coordinate. Half-integers are the actual boundaries
/// between labels, including unequal widths, with overscroll at either end.
pub(super) fn index_at(widths: &[f32], mut x: f32) -> f32 {
    for (index, &width) in widths.iter().enumerate() {
        if x < width || index + 1 == widths.len() {
            return index as f32 + x / width - 0.5;
        }
        x -= width;
    }
    0.
}

impl Scrub {
    pub(super) fn observe(
        self,
        pointer: Rc<Pointer>,
        index: usize,
        head: f32,
        track: Bounds<Pixels>,
        hit: Hitbox,
        window: &mut Window,
    ) {
        if !window.is_window_active() || index >= self.count || self.count < 2 {
            return;
        }
        let scale = f32::from(window.rem_size()) / 16.;
        let pad = logical::SPACE_MICRO * scale;
        let pitch = (f32::from(track.size.width) - pad * 2.) / self.count as f32;
        if pitch <= 0. {
            pointer.contact.set(None);
            return;
        }
        let view = window.current_view();
        let rtl = self.rtl;
        let coordinate = {
            let widths = self.widths;
            move |at: Point<Pixels>| {
                let x = if rtl {
                    track.right() - at.x
                } else {
                    at.x - track.left()
                };
                let x = f32::from(x) - pad;
                match &widths {
                    Some(widths) => index_at(widths, x / scale),
                    None => x / pitch - 0.5,
                }
            }
        };
        let start = {
            let coordinate = coordinate.clone();
            let pointer = pointer.clone();
            move |at: Point<Pixels>, touch| {
                let slot = coordinate(at);
                let on_thumb = (slot - head).abs() < 0.5;
                let contact =
                    Contact::begin(at, index, self.count, touch, pitch).map(|c| Contact {
                        origin: if on_thumb { head } else { slot },
                        rtl: self.rtl,
                        on_thumb,
                        scale,
                        ..c
                    });
                pointer.consumed.set(contact.is_some());
                pointer.pending.set(None);
                pointer.record(contact, Instant::now());
                contact.is_some()
            }
        };
        let update = {
            let pointer = pointer.clone();
            move |at| {
                if let Some(mut contact) = pointer.contact.get() {
                    // Preserve where the finger grabbed the thumb, just as
                    // Mochi uses startPos + indexAt(current) - indexAt(down).
                    contact.slot_delta = Some(coordinate(at) - coordinate(contact.start));
                    contact.drag(at, track);
                    pointer.record(Some(contact), Instant::now());
                }
            }
        };
        let finish = {
            let pointer = pointer.clone();
            move |cancelled, window: &mut Window, cx: &mut App| {
                if let Some(contact) = pointer.record(None, Instant::now()) {
                    if let Some(target) = contact.finish(pitch, self.rtl, cancelled) {
                        pointer.released(contact, target);
                        (self.select)(&target, window, cx);
                    }
                }
                cx.notify(view);
            }
        };
        let mouse = pointer.clone();
        let down = start.clone();
        let area = hit.clone();
        let press = pointer.clone();
        window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
            if e.button != MouseButton::Left || window.last_input_was_touch() {
                return;
            }
            if phase.capture() {
                if area.is_hovered(window) && down(e.position, None) {
                    cx.notify(view);
                }
            } else if area.is_hovered(window)
                && press
                    .contact
                    .get()
                    .is_some_and(|c| c.on_thumb && c.touch.is_none())
            {
                // The cells have already had their focus event. Do not start a page
                // swipe or an elastic edge pull behind a held thumb.
                window.prevent_default();
                cx.stop_propagation();
            }
        });
        let drag = update.clone();
        let lost = finish.clone();
        window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
            if phase.capture() && mouse.contact.get().is_some_and(|c| c.touch.is_none()) {
                if e.pressed_button == Some(MouseButton::Left) {
                    drag(e.position);
                    cx.notify(view);
                } else {
                    lost(true, window, cx);
                }
            }
        });
        let mouse = pointer.clone();
        let release = finish.clone();
        let last = update.clone();
        window.on_mouse_event(move |e: &MouseUpEvent, phase, window, cx| {
            if phase.capture()
                && e.button == MouseButton::Left
                && mouse.contact.get().is_some_and(|c| c.touch.is_none())
            {
                last(e.position);
                release(false, window, cx);
            }
        });
        let mouse = pointer.clone();
        let cancel = finish.clone();
        window.on_mouse_event(move |e: &MouseExitEvent, phase, window, cx| {
            if phase.capture()
                && lost_mouse_press(e)
                && mouse.contact.get().is_some_and(|c| c.touch.is_none())
            {
                cancel(true, window, cx);
            }
        });

        window.on_mouse_event(move |e: &TouchDragEvent, phase, window, cx| {
            if !phase.bubble() {
                return;
            }
            if e.phase == TouchPhase::Started {
                if window.default_prevented()
                    || !hit.is_hovered(window)
                    || !start(e.start_position, Some(TouchThresholds::new(window)))
                {
                    return;
                }
            } else if !pointer.contact.get().is_some_and(|c| c.touch.is_some()) {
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
                TouchPhase::Moved => update(e.position),
                TouchPhase::Ended => {
                    update(e.position);
                    finish(false, window, cx);
                }
                TouchPhase::Cancelled => finish(true, window, cx),
            }
            cx.notify(view);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{point, px, size};

    fn track() -> Bounds<Pixels> {
        Bounds::new(point(px(0.), px(0.)), size(px(324.), px(36.)))
    }

    fn contact() -> Contact {
        Contact::begin(
            point(px(50.), px(20.)),
            1,
            4,
            Some(TouchThresholds::TEST),
            80.,
        )
        .unwrap()
    }

    #[test]
    fn resource_drag_uses_measured_edges_and_keeps_the_grab_offset() {
        let widths = [69., 88., 115., 77., 90., 69.];
        let mut left = 0.;
        for (i, width) in widths.into_iter().enumerate() {
            assert_eq!(index_at(&widths, left), i as f32 - 0.5);
            assert_eq!(index_at(&widths, left + width / 2.), i as f32);
            left += width;
        }
        let mut press = Contact::begin(point(px(105.), px(20.)), 1, 6, None, 84.).unwrap();
        press.moved = true;
        for (x, target) in [
            (302., Some(3)),
            (487., Some(5)),
            (26., Some(0)),
            (105., None),
        ] {
            press.slot_delta = Some(index_at(&widths, x) - index_at(&widths, 105.));
            assert_eq!(press.finish(84., false, false), target);
        }
        assert!(index_at(&widths, -10.) < -0.5);
        assert!(index_at(&widths, 530.) > 5.5);
    }

    #[test]
    fn a_press_and_release_between_two_paints_still_lifts_only_the_selected_item() {
        use std::time::Duration;

        let start = Instant::now();
        let end = start + Duration::from_millis(60);
        for on_thumb in [false, true] {
            let pointer = Pointer::default();
            let down = Contact {
                on_thumb,
                ..contact()
            };
            pointer.record(Some(down), start);
            pointer.record(None, end);
            let (feedback, animating) = pointer.feedback(end, false);
            assert_eq!(animating, on_thumb);
            assert_eq!(feedback.lift() > 0., on_thumb);
            assert!(pointer.contact.get().is_none());
        }
    }

    #[test]
    fn memory_mode_uses_the_release_slot_after_a_short_drag_or_reversal() {
        let track = Bounds::new(point(px(0.), px(0.)), size(px(164.), px(36.)));
        for touch in [true, false] {
            for rtl in [true, false] {
                let at = |dx: f32| point(px(if rtl { 122. - dx } else { 42. + dx }), px(18.));
                let mut held =
                    Contact::begin(at(0.), 0, 2, touch.then_some(TouchThresholds::TEST), 80.)
                        .unwrap();
                for (dx, target) in [(25., None), (50., Some(1)), (90., Some(1)), (5., None)] {
                    held.drag(at(dx), track);
                    assert_eq!(held.finish(80., rtl, false), target);
                    assert_eq!(held.finish(80., rtl, true), None);
                }
            }
        }
    }

    #[test]
    fn pressing_another_label_survives_mouse_jitter_but_yields_to_finger_scroll() {
        let mut press = Contact {
            on_thumb: false,
            touch: None,
            origin: 2.,
            ..contact()
        };
        let at = point(px(52.), px(32.));
        press.drag(at, track());
        assert_eq!(press.pressed(), Some(2));
        press.touch = Some(TouchThresholds::TEST);
        press.drag(at, track());
        assert_eq!(press.pressed(), None);
        assert_eq!(press.finish(80., false, false), None);
    }

    #[test]
    fn a_delayed_write_back_neither_steals_a_drag_nor_snaps_back_on_release() {
        let pointer = Pointer::default();
        let mut held = contact();
        held.drag(point(px(110.), px(20.)), track());
        let position = held.position(80., false);
        pointer.contact.set(Some(held));
        pointer.sync(0, 4, false, true);
        let held = pointer.contact.take().unwrap();
        assert_eq!(held.position(80., false), position);
        assert_eq!(held.finish(80., false, false), Some(2));

        pointer.released(held, 2);
        for _ in 0..6 {
            assert_eq!(pointer.sync(0, 4, false, true), 2);
            assert_eq!(pointer.sync(0, 4, false, true), 2);
            pointer.frame();
        }
        assert_eq!(pointer.sync(0, 4, false, true), 0);
        pointer.released(held, 2);
        assert_eq!(pointer.sync(2, 4, false, true), 2);
        assert_eq!(pointer.sync(0, 4, false, true), 0);

        for (count, rtl, active) in [(3, false, true), (4, true, true), (4, false, false)] {
            pointer.contact.set(Some(held));
            pointer.sync(0, count, rtl, active);
            assert!(pointer.contact.get().is_none());
        }
    }

    #[test]
    fn a_new_choice_or_keyboard_activation_supersedes_the_release() {
        let pointer = Pointer::default();
        pointer.released(contact(), 2);
        assert_eq!(pointer.sync(1, 4, false, true), 2);
        assert_eq!(pointer.sync(3, 4, false, true), 3);
        assert_eq!(pointer.sync(1, 4, false, true), 1);
        pointer.released(contact(), 2);
        assert!(pointer.interrupt());
        assert_eq!(pointer.sync(1, 4, false, true), 1);
        pointer.record(Some(contact()), Instant::now());
        pointer.consumed.set(true);
        assert!(pointer.interrupt());
        assert!(pointer.consumed.get());
        assert!(pointer.contact.get().is_none());
        assert!(!pointer.interrupt());
    }

    #[test]
    fn release_uses_the_nearest_slot_in_the_displayed_direction() {
        let mut drag = contact();
        drag.drag(point(px(89.), px(20.)), track());
        assert_eq!(drag.finish(80., false, false), None);
        drag.drag(point(px(91.), px(20.)), track());
        assert_eq!(drag.finish(80., false, false), Some(2));
        assert_eq!(drag.finish(80., true, false), Some(0));
        drag.drag(point(px(500.), px(20.)), track());
        assert_eq!(drag.finish(80., false, false), Some(3));
        let offset = drag.offset(80., false).unwrap();
        assert!(offset > 2. && offset < 2.35);
    }

    #[test]
    fn pressing_another_segment_waits_for_the_release_slot() {
        let press = Contact {
            on_thumb: false,
            origin: 1.,
            index: 0,
            start: point(px(122.), px(18.)),
            ..contact()
        };
        assert!(press.sample(false).is_none());
        assert_eq!(press.finish(80., false, false), Some(1));
        let mut swipe = press;
        swipe.drag(point(px(208.), px(20.)), track());
        assert!(swipe.sample(false).is_none());
        assert_eq!(swipe.finish(80., false, false), Some(2));
        assert_eq!(swipe.finish(80., false, true), None);
        swipe.drag(point(px(40.), px(20.)), track());
        assert_eq!(swipe.finish(80., true, false), Some(2));
        assert_eq!(swipe.finish(80., false, false), None);
        for at in [point(px(326.), px(20.)), point(px(201.), px(55.))] {
            swipe.drag(at, track());
            assert_eq!(swipe.finish(80., false, false), None);
        }
    }

    #[test]
    fn short_taps_do_not_dim_the_label_and_leaving_cancels_feedback() {
        let mut press = contact();
        press.on_thumb = false;
        assert!(press.waiting(press.began));
        let mouse_delay = super::super::super::press::ROW_DELAY;
        assert!(press.waiting(press.began + mouse_delay));
        assert!(!press.waiting(press.began + TouchThresholds::TEST.tap_timeout));
        press.touch = None;
        assert!(!press.waiting(press.began + mouse_delay));
        assert!(press.pressed().is_some());
        press.inside = false;
        assert!(!press.waiting(press.began));
        assert_eq!(press.pressed(), None);
    }

    #[test]
    fn selected_thumb_yields_before_horizontal_lock_at_any_ui_scale() {
        for scale in [0.85, 1., 1.25] {
            let mut drag = Contact { scale, ..contact() };
            drag.drag(point(px(54.), px(24.)), track());
            drag.drag(point(px(54.), px(29.)), track());
            assert!(drag.sample(false).is_none());
            drag.drag(point(px(155.), px(20.)), track());
            assert_eq!(drag.finish(80., false, false), None);
        }
    }

    #[test]
    fn vertical_scroll_outside_the_thumb_cannot_turn_back_into_a_selection() {
        let mut drag = Contact {
            on_thumb: false,
            origin: 0.,
            ..contact()
        };
        drag.drag(point(px(55.), px(35.)), track());
        drag.drag(point(px(200.), px(20.)), track());
        assert_eq!(drag.finish(80., false, false), None);
    }

    #[test]
    fn dragging_the_thumb_retains_the_contact_but_does_not_commit_on_cancel() {
        let mut drag = contact();
        drag.drag(point(px(54.), px(20.)), track());
        assert!(drag.offset(80., false).unwrap() > 0.);
        assert_eq!(drag.finish(80., false, false), None);
        drag.drag(point(px(64.), px(20.)), track());
        drag.drag(point(px(55.), px(61.)), track());
        assert!(drag.sample(false).is_some());
        drag.drag(point(px(146.), px(20.)), track());
        assert_eq!(drag.finish(80., false, true), None);
        drag.drag(point(px(50.), px(20.)), track());
        assert_eq!(drag.finish(80., false, false), None);
    }

    #[test]
    fn invalid_targets_cannot_take_the_pointer() {
        let at = point(px(22.), px(18.));
        for (index, count, pitch) in [(1, 3, 0.), (0, 1, 1.), (0, 0, 1.), (2, 2, 1.)] {
            assert!(Contact::begin(at, index, count, None, pitch).is_none());
        }
        let mut drag = contact();
        drag.drag(point(px(150.), px(20.)), track());
        assert_eq!(drag.finish(0., false, false), None);
    }
}
