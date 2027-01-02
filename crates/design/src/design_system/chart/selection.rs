// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
//! ChartSelection.kt uses the same bound horizontal gesture for mouse and touch.
use std::{cell::Cell, rc::Rc, time::Instant};

use super::ChartBehavior;
use crate::design_system::{AxisDrag, tokens::MOTION_CHART_HOLD};
use crate::pointer::axis_drag_with_hold;
use gpui_kit::{
    App, Bounds, Div, HitboxBehavior, ParentElement as _, Pixels, Point, PointerKind, Stateful,
    Styled as _, Task, TouchId, TouchPhase, Window, canvas,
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
    id: TouchId,
}

impl Contact {
    fn new(start: Location, id: TouchId) -> Self {
        Self {
            start,
            last: start,
            time: Instant::now(),
            phase: Phase::Pending,
            id,
        }
    }

    fn advance(&mut self, at: Location, slop: Pixels) {
        self.last = at;
        if self.phase != Phase::Pending {
            return;
        }
        self.phase = match AxisDrag::dominant(at - self.start, slop) {
            Some(AxisDrag::Vertical) => Phase::Scrolling,
            Some(AxisDrag::Horizontal) => Phase::Selecting,
            None => Phase::Pending,
        };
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

#[derive(Default)]
struct Pointer {
    #[cfg(target_os = "android")]
    ticks: crate::android::Ticks,
    contact: Cell<Option<Contact>>,
    hold: Cell<Option<Task<()>>>,
    clear: Cell<Option<Select>>,
    #[cfg(any(test, target_os = "android"))]
    last_index: Cell<Option<usize>>,
}

impl Pointer {
    #[cfg(any(test, target_os = "android"))]
    fn tick(&self, touch: bool, index: Option<usize>, deselect: bool) -> bool {
        let previous = self.last_index.replace(index);
        touch && previous != index && (index.is_some() || deselect)
    }

    // ChartSelection.kt: a successful hold acknowledges even a retained selection.
    #[cfg(any(test, target_os = "android"))]
    fn hold_tick(&self, touch: bool, index: Option<usize>) -> bool {
        self.last_index.set(index);
        touch && index.is_some()
    }

    fn take(&self) -> Option<Contact> {
        self.hold.set(None);
        self.clear.set(None);
        self.contact.take()
    }

    fn interrupt(&self) -> Option<Select> {
        let clear = self.clear.take();
        let press = self.take()?;
        clear.filter(|_| press.phase == Phase::Selecting)
    }

    fn cancel(&self, window: &mut Window, cx: &mut App) {
        if let Some(clear) = self.interrupt() {
            clear(None, window, cx);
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
            let hit = Rc::new(hit);
            let select: Select = Rc::new(select);
            axis_drag_with_hold(
                &area,
                AxisDrag::Horizontal,
                window,
                move |pointer_event, claim, window, cx| {
                    let event = &pointer_event.event;
                    let at = event.position;
                    let touch = pointer_event.kind == PointerKind::Touch;
                    if event.phase == TouchPhase::Started {
                        if !active(window) || pointer.contact.get().is_some() {
                            return false;
                        }
                        let press = Contact::new(at, event.id);
                        pointer.contact.set(Some(press));
                        #[cfg(target_os = "android")]
                        pointer.last_index.set(selected);
                        pointer
                            .clear
                            .set((!behavior.keep_selection).then(|| select.clone()));
                        let pending = Rc::downgrade(&pointer);
                        let select = select.clone();
                        let hit = hit.clone();
                        let delay = MOTION_CHART_HOLD;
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
                                if !active(window) || !claim.try_claim(window) {
                                    pending.contact.set(None);
                                    pending.clear.set(None);
                                    return;
                                }
                                p.phase = Phase::Selecting;
                                pending.contact.set(Some(p));
                                let index = hit(p.last, bounds);
                                #[cfg(target_os = "android")]
                                if pending.hold_tick(touch, index) {
                                    pending.ticks.tick(cx);
                                }
                                select(index, window, cx);
                            });
                        });
                        pointer.hold.set(Some(hold));
                        return true;
                    }

                    let Some(mut press) = pointer.contact.get().filter(|p| p.id == event.id) else {
                        return false;
                    };
                    if event.phase == TouchPhase::Cancelled || !active(window) {
                        pointer.cancel(window, cx);
                        return false;
                    }
                    press.advance(at, claim.slop());
                    if event.phase == TouchPhase::Ended {
                        pointer.take();
                        // A lift is not a new data point. Keep the last drag sample.
                        if touch && press.phase == Phase::Selecting && behavior.keep_selection {
                            pointer_event.consume_down();
                            return true;
                        }
                        let row = hit(at, pointer_event.bounds());
                        if let Some(index) =
                            press.finish(behavior.keep_selection, false, selected, row)
                        {
                            pointer_event.consume_down();
                            #[cfg(target_os = "android")]
                            if pointer.tick(
                                touch,
                                index,
                                press.phase == Phase::Pending && row.is_some(),
                            ) {
                                pointer.ticks.tick(cx);
                            }
                            select(index, window, cx);
                        }
                        return true;
                    }
                    pointer.contact.set(Some(press));
                    if press.phase == Phase::Selecting {
                        pointer.hold.set(None);
                        let index = hit(at, pointer_event.bounds());
                        #[cfg(target_os = "android")]
                        if pointer.tick(touch, index, false) {
                            pointer.ticks.tick(cx);
                        }
                        select(index, window, cx);
                    }
                    true
                },
            );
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
    fn ticks_follow_touch_changes_between_paints_and_explicit_deselection() {
        let p = Pointer::default();
        assert!(p.tick(true, Some(1), true));
        assert!(!p.tick(true, Some(1), false));
        assert!(p.tick(true, Some(2), false));
        assert!(!p.tick(true, None, false));
        assert!(!p.tick(false, Some(2), true));
        assert!(p.tick(true, None, true));
        assert!(!p.tick(true, None, true));
    }

    #[test]
    fn a_hold_on_a_retained_point_ticks_once_but_empty_space_is_silent() {
        let p = Pointer::default();
        p.last_index.set(Some(2));
        assert!(p.hold_tick(true, Some(2)));
        assert!(!p.tick(true, Some(2), false));
        assert!(!p.tick(true, None, false));
        assert!(!p.hold_tick(true, None));
        assert!(!p.hold_tick(false, Some(1)));
    }

    #[test]
    fn vertical_scroll_and_horizontal_selection_lock_on_the_first_axis() {
        let mut pan = Contact::new(Location::default(), TouchId(1));
        pan.advance(point(px(6.), px(18.)), px(8.));
        pan.advance(point(px(42.), px(10.)), px(8.));
        assert_eq!(pan.phase, Phase::Scrolling);
        assert_eq!(pan.finish(true, false, None, Some(3)), None);

        let mut drag = Contact::new(Location::default(), TouchId(2));
        drag.advance(point(px(18.), px(3.)), px(8.));
        drag.advance(point(px(3.), px(44.)), px(8.));
        assert_eq!(drag.phase, Phase::Selecting);
        assert_eq!(drag.finish(false, true, Some(1), None), Some(None));
        assert_eq!(drag.finish(true, false, None, Some(1)), Some(Some(1)));
    }

    #[test]
    fn a_six_pixel_mouse_drag_stays_selected_after_a_vertical_turn() {
        let mut press = Contact::new(Location::default(), TouchId(1));
        let slop = AxisDrag::mouse_slop(1.);
        press.advance(point(px(6.), px(0.)), slop);
        press.advance(point(px(6.), px(30.)), slop);
        assert_eq!(press.phase, Phase::Selecting);
    }

    #[test]
    fn diagonal_touch_yields_to_the_page_unless_a_hold_already_won() {
        let at = point(px(12.), px(12.));
        let mut press = Contact::new(Location::default(), TouchId(1));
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
                let mut press = Contact::new(Location::default(), TouchId(2));
                press.phase = phase;
                pointer.contact.set(Some(press));
                if !keep {
                    pointer.clear.set(Some(Rc::new(|_, _, _| {})));
                }
                let interrupted = pointer.interrupt();
                assert_eq!(interrupted.is_some(), !keep && phase == Phase::Selecting);
                assert!(pointer.contact.get().is_none());
                assert!(pointer.take().is_none());
            }
        }
    }

    #[test]
    fn losing_the_window_during_parent_scroll_does_not_synthesize_another_pan() {
        let pointer = Pointer::default();
        let start = point(px(20.), px(24.));
        let mut press = Contact::new(start, TouchId(1));
        press.advance(point(px(20.), px(8.)), px(8.));
        pointer.contact.set(Some(press));
        assert!(pointer.interrupt().is_none());
        assert!(pointer.interrupt().is_none());
        assert!(pointer.take().is_none());
    }

    #[test]
    fn only_persistent_charts_toggle_on_short_taps() {
        let tap = Contact::new(Location::default(), TouchId(2));
        assert_eq!(tap.finish(false, false, None, Some(0)), None);
        assert_eq!(tap.finish(true, false, Some(0), Some(0)), Some(None));
        assert_eq!(tap.finish(true, false, Some(0), Some(2)), Some(Some(2)));
        assert_eq!(tap.finish(true, true, Some(0), Some(2)), None);
    }
}
