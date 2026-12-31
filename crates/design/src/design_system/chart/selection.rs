// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
//! ChartSelection.kt adapted to GPUI's mouse capture and touch drag dispatch.
use std::{cell::Cell, rc::Rc, time::Instant};

use super::ChartBehavior;
use crate::design_system::{
    motion::{forward_pan, lost_mouse_press},
    tokens::MOTION_CHART_HOLD,
};
use gpui_kit::{
    App, Bounds, Div, HitboxBehavior, MouseButton, MouseDownEvent, MouseExitEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement as _, Pixels, Point, Stateful, Styled as _, Task, TouchDragEvent,
    TouchPhase, Window, canvas,
};

type Location = Point<Pixels>;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Pending,
    Selecting,
    Scrolling,
}

#[derive(Clone, Copy)]
struct Contact {
    start: Location,
    last: Location,
    time: Instant,
    phase: Phase,
    touch: bool,
}

impl Contact {
    fn new(start: Location, touch: bool) -> Self {
        Self {
            start,
            last: start,
            time: Instant::now(),
            phase: Phase::Pending,
            touch,
        }
    }

    fn advance(&mut self, at: Location, slop: Pixels) {
        self.last = at;
        if self.phase != Phase::Pending {
            return;
        }
        let dx = (at.x - self.start.x).abs();
        let dy = (at.y - self.start.y).abs();
        if dy > slop && (dy > dx || (self.touch && dy == dx)) {
            self.phase = Phase::Scrolling;
        } else if dx > slop {
            self.phase = Phase::Selecting;
        }
    }

    // None leaves the selection alone. Some(None) explicitly clears it.
    fn finish(
        self,
        keep: bool,
        cancelled: bool,
        current: Option<usize>,
        hit: Option<usize>,
    ) -> Option<Option<usize>> {
        match self.phase {
            Phase::Scrolling => None,
            Phase::Pending if keep && !cancelled => Some(hit.filter(|&i| Some(i) != current)),
            Phase::Selecting if !keep => Some(None),
            Phase::Selecting if !cancelled => Some(hit),
            _ => None,
        }
    }
}

type Select = Rc<dyn Fn(Option<usize>, &mut Window, &mut App)>;

enum Interruption {
    Pan(Location),
    Deselect(Select),
}

#[derive(Default)]
struct Pointer {
    contact: Cell<Option<Contact>>,
    hold: Cell<Option<Task<()>>>,
    clear: Cell<Option<Select>>,
}

impl Pointer {
    fn take(&self) -> Option<Contact> {
        self.hold.set(None);
        self.clear.set(None);
        self.contact.take()
    }

    fn interrupt(&self) -> Option<Interruption> {
        let clear = self.clear.take();
        let press = self.take()?;
        match press.phase {
            Phase::Scrolling if press.touch => Some(Interruption::Pan(press.start)),
            Phase::Selecting => clear.map(Interruption::Deselect),
            _ => None,
        }
    }

    fn cancel(&self, window: &mut Window, cx: &mut App) {
        match self.interrupt() {
            Some(Interruption::Pan(start)) => {
                forward_pan(start, TouchPhase::Cancelled, Pixels::ZERO, window, cx);
            }
            Some(Interruption::Deselect(select)) => select(None, window, cx),
            None => {}
        }
    }
}

fn active(window: &Window) -> bool {
    window.is_window_active() && window.is_visible()
}

pub(super) fn interact(
    root: Stateful<Div>,
    behavior: ChartBehavior,
    selected: Option<usize>,
    hit: impl Fn(Location, Bounds<Pixels>) -> Option<usize> + 'static,
    select: impl Fn(Option<usize>, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    if !behavior.selectable {
        return root;
    }
    let layer = canvas(
        |bounds, window, cx| {
            let pointer = window.use_keyed_state("chart-gesture", cx, |window, cx| {
                // A loss and return of focus can happen between two paints. Retire
                // the original stroke before any delayed move or up is dispatched.
                let pointer = Rc::new(Pointer::default());
                let blur = pointer.clone();
                let activation = cx.observe_window_activation(window, move |_, window, cx| {
                    if !active(window) {
                        blur.cancel(window, cx);
                    }
                });
                let hide = pointer.clone();
                let visibility = window.observe_window_visibility(move |shown, window, cx| {
                    if !shown.is_visible() {
                        hide.cancel(window, cx);
                    }
                });
                (pointer, activation, visibility)
            });
            let area = window.insert_hitbox(bounds, HitboxBehavior::Normal);
            (pointer.read(cx).0.clone(), area)
        },
        move |bounds, (pointer, area), window, _| {
            let tuning = crate::design_system::gesture_tuning(window);
            let touch_slop = tuning.touch_slop;
            let mouse_slop = touch_slop * (f32::from(window.rem_size()) / 16.);
            let hit = Rc::new(move |at| hit(at, bounds));
            let select: Select = Rc::new(select);
            let down = {
                let pointer = pointer.clone();
                let select = select.clone();
                let hit = hit.clone();
                move |at, touch, window: &mut Window, cx: &mut App| {
                    let press = Contact::new(at, touch);
                    pointer.contact.set(Some(press));
                    pointer
                        .clear
                        .set((!behavior.keep_selection).then(|| select.clone()));
                    let pending = Rc::downgrade(&pointer);
                    let select = select.clone();
                    let hit = hit.clone();
                    let delay = if touch {
                        tuning.long_press_duration
                    } else {
                        MOTION_CHART_HOLD
                    };
                    let hold = window.spawn(cx, async move |cx| {
                        cx.background_executor().timer(delay).await;
                        let Some(pending) = pending.upgrade() else {
                            return;
                        };
                        let Some(mut p) = pending.contact.get() else {
                            return;
                        };
                        if p.time != press.time || p.phase != Phase::Pending {
                            return;
                        }
                        let _ = cx.update(|window, cx| {
                            if !active(window) {
                                pending.contact.set(None);
                                pending.clear.set(None);
                                return;
                            }
                            p.phase = Phase::Selecting;
                            pending.contact.set(Some(p));
                            select(hit(p.last), window, cx);
                        });
                    });
                    pointer.hold.set(Some(hold));
                }
            };
            let drag = {
                let pointer = pointer.clone();
                let select = select.clone();
                let hit = hit.clone();
                move |at: Location, window: &mut Window, cx: &mut App| {
                    let Some(mut p) = pointer.contact.get() else {
                        return;
                    };
                    let was = p;
                    p.advance(at, if p.touch { touch_slop } else { mouse_slop });
                    pointer.contact.set(Some(p));
                    if was.phase == Phase::Pending && p.phase != Phase::Pending {
                        pointer.hold.set(None);
                    }
                    match p.phase {
                        Phase::Selecting => select(hit(at), window, cx),
                        Phase::Scrolling if p.touch => {
                            let (phase, from) = if was.phase == Phase::Scrolling {
                                (TouchPhase::Moved, was.last)
                            } else {
                                (TouchPhase::Started, p.start)
                            };
                            forward_pan(p.start, phase, at.y - from.y, window, cx);
                        }
                        _ => {}
                    }
                }
            };
            let finish = {
                let pointer = pointer.clone();
                move |at, cancel, window: &mut Window, cx: &mut App| {
                    let Some(p) = pointer.take() else { return };
                    if p.touch && p.phase == Phase::Scrolling {
                        let end = if cancel {
                            TouchPhase::Cancelled
                        } else {
                            TouchPhase::Ended
                        };
                        forward_pan(p.start, end, Pixels::ZERO, window, cx);
                    } else if let Some(index) =
                        p.finish(behavior.keep_selection, cancel, selected, hit(at))
                    {
                        select(index, window, cx);
                    }
                }
            };
            let mouse = area.clone();
            let press = down.clone();
            window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
                if phase.bubble()
                    && active(window)
                    && e.button == MouseButton::Left
                    && mouse.is_hovered(window)
                    && !window.last_input_was_touch()
                    && !window.default_prevented()
                {
                    press(e.position, false, window, cx);
                    cx.stop_propagation();
                }
            });
            let mouse = pointer.clone();
            let update = drag.clone();
            let cancel = finish.clone();
            window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                if phase.capture() && mouse.contact.get().is_some_and(|p| !p.touch) {
                    if e.pressed_button == Some(MouseButton::Left) {
                        update(e.position, window, cx);
                    } else {
                        cancel(e.position, true, window, cx);
                    }
                }
            });
            let mouse = pointer.clone();
            let release = finish.clone();
            window.on_mouse_event(move |e: &MouseUpEvent, phase, window, cx| {
                if phase.capture()
                    && e.button == MouseButton::Left
                    && mouse.contact.get().is_some_and(|p| !p.touch)
                {
                    release(e.position, false, window, cx);
                }
            });
            let mouse = pointer.clone();
            let cancel = finish.clone();
            window.on_mouse_event(move |e: &MouseExitEvent, phase, window, cx| {
                if phase.capture()
                    && lost_mouse_press(e)
                    && let Some(p) = mouse.contact.get().filter(|p| !p.touch)
                {
                    cancel(p.last, true, window, cx);
                }
            });
            window.on_mouse_event(move |e: &TouchDragEvent, phase, window, cx| {
                if !phase.bubble() {
                    return;
                }
                if e.phase == TouchPhase::Started {
                    if !active(window) || !area.is_hovered(window) || window.default_prevented() {
                        return;
                    }
                } else if !pointer.contact.get().is_some_and(|p| p.touch) {
                    return;
                }
                window.prevent_default();
                cx.stop_propagation();
                match e.phase {
                    TouchPhase::Started => down(e.start_position, true, window, cx),
                    TouchPhase::Moved => drag(e.position, window, cx),
                    TouchPhase::Ended => finish(e.position, false, window, cx),
                    TouchPhase::Cancelled => finish(e.position, true, window, cx),
                }
            });
        },
    )
    .absolute()
    .inset_0();
    root.child(layer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{point, px};

    #[test]
    fn vertical_scroll_and_horizontal_selection_lock_on_the_first_axis() {
        let mut pan = Contact::new(Location::default(), true);
        pan.advance(point(px(6.), px(18.)), px(8.));
        pan.advance(point(px(42.), px(10.)), px(8.));
        assert_eq!(pan.phase, Phase::Scrolling);
        assert_eq!(pan.finish(true, false, None, Some(3)), None);

        let mut drag = Contact::new(Location::default(), false);
        drag.advance(point(px(18.), px(3.)), px(8.));
        drag.advance(point(px(3.), px(44.)), px(8.));
        assert_eq!(drag.phase, Phase::Selecting);
        assert_eq!(drag.finish(false, true, Some(1), None), Some(None));
        assert_eq!(drag.finish(true, false, None, Some(1)), Some(Some(1)));
    }

    #[test]
    fn diagonal_touch_yields_to_the_page_unless_a_hold_already_won() {
        let at = point(px(12.), px(12.));
        let mut press = Contact::new(Location::default(), true);
        let mut held = press;
        held.phase = Phase::Selecting;
        press.advance(at, px(8.));
        held.advance(at, px(8.));
        assert_eq!(press.phase, Phase::Scrolling);
        assert_eq!(held.phase, Phase::Selecting);
    }

    #[test]
    fn blur_clears_transient_inspection_and_rejects_a_late_release() {
        for keep in [true, false] {
            for phase in [Phase::Pending, Phase::Selecting] {
                let pointer = Pointer::default();
                let mut press = Contact::new(Location::default(), false);
                press.phase = phase;
                pointer.contact.set(Some(press));
                if !keep {
                    pointer.clear.set(Some(Rc::new(|_, _, _| {})));
                }
                let interrupted = pointer.interrupt();
                assert_eq!(
                    matches!(interrupted, Some(Interruption::Deselect(_))),
                    !keep && phase == Phase::Selecting
                );
                assert!(pointer.contact.get().is_none());
                assert!(pointer.take().is_none());
            }
        }
    }

    #[test]
    fn losing_the_window_cancels_a_forwarded_touch_pan_once_at_its_origin() {
        let pointer = Pointer::default();
        let start = point(px(20.), px(24.));
        let mut press = Contact::new(start, true);
        press.advance(point(px(20.), px(8.)), px(8.));
        pointer.contact.set(Some(press));
        assert!(matches!(pointer.interrupt(), Some(Interruption::Pan(at)) if at == start));
        assert!(pointer.interrupt().is_none());
        assert!(pointer.take().is_none());
    }

    #[test]
    fn only_persistent_charts_toggle_on_short_taps() {
        let tap = Contact::new(Location::default(), false);
        assert_eq!(tap.finish(false, false, None, Some(0)), None);
        assert_eq!(tap.finish(true, false, Some(0), Some(0)), Some(None));
        assert_eq!(tap.finish(true, false, Some(0), Some(2)), Some(Some(2)));
        assert_eq!(tap.finish(true, true, Some(0), Some(2)), None);
    }
}
