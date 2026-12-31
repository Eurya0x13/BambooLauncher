// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
//! Mochi PressSlideGesture.kt. The original hit owns the whole stream even
//! while a menu opens above it. Wait only for explicit hold triggers.
use crate::design_system::gesture_tuning;
use gpui_kit::{
    App, Hitbox, MouseButton, Pixels, Point, PointerEvent, PointerKind, TouchId, TouchPass,
    TouchPhase, Window,
};
use std::{cell::Cell, rc::Rc, time::Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trigger {
    /// Open when pressed. An initial swipe away from the menu scrolls the parent.
    Press { up: bool },
    /// A primary click belongs to the underlying action until long press wins.
    Hold,
    /// A fresh contact inside a long list belongs to its scroll recognizer.
    List { scrollable: bool },
}

impl Trigger {
    fn waits(self) -> bool {
        self == Self::Hold
    }

    fn native_scroll(self, touch: bool) -> bool {
        touch && matches!(self, Self::List { scrollable: true })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PressSlide {
    Open,
    /// A row can follow the finger before it is allowed to change the selection.
    Follow,
    Track,
    Tap,
    Release,
    Cancel,
}

#[derive(Clone, Copy)]
pub struct MenuEvent {
    pub id: TouchId,
    pub phase: PressSlide,
    pub position: Point<Pixels>,
}

type Handler = Rc<dyn Fn(MenuEvent, &mut Window, &mut App) -> bool>;

#[derive(Clone, Copy)]
struct Stroke {
    began: Instant,
    id: TouchId,
    start: Point<Pixels>,
    slop: Pixels,
    yield_up: Option<bool>,
    waiting: bool,
    claimed: bool,
    sliding: bool,
}

impl Stroke {
    fn event(self, phase: PressSlide, position: Point<Pixels>) -> MenuEvent {
        MenuEvent {
            id: self.id,
            phase,
            position,
        }
    }

    fn advance(&mut self, position: Point<Pixels>, ended: bool) -> Option<PressSlide> {
        let delta = position - self.start;
        if !self.sliding {
            if delta.magnitude() <= f64::from(self.slop) {
                return ended.then_some(PressSlide::Tap);
            }
            if self.waiting
                || (delta.y.abs() >= delta.x.abs() && self.yield_up == Some(delta.y > Pixels::ZERO))
            {
                return Some(PressSlide::Cancel);
            }
            self.sliding = true;
        }
        Some(if ended {
            PressSlide::Release
        } else {
            PressSlide::Track
        })
    }
}

fn arm(
    active: &Rc<Cell<Option<Stroke>>>,
    handler: Handler,
    window: &Window,
    cx: &App,
    kind: PointerKind,
) {
    let Some(initial) = active.get() else { return };
    let weak = Rc::downgrade(active);
    let delay = gesture_tuning(window).long_press_duration;
    window
        .spawn(cx, async move |cx| {
            cx.background_executor().timer(delay).await;
            let Some(active) = weak.upgrade() else { return };
            let _ = cx.update(|window, cx| {
                let Some(mut stroke) = active
                    .get()
                    .filter(|s| s.waiting && s.id == initial.id && s.began == initial.began)
                else {
                    return;
                };
                if !window.is_window_active()
                    || !window.is_visible()
                    || !window.claim_pointer_move(stroke.id)
                {
                    active.set(None);
                    return;
                }
                stroke.waiting = false;
                stroke.claimed = true;
                active.set(Some(stroke));
                if !handler(stroke.event(PressSlide::Open, stroke.start), window, cx) {
                    active.set(None);
                    return;
                }
                if kind == PointerKind::Touch {
                    #[cfg(target_os = "android")]
                    crate::android::long_press_feedback(cx);
                }
            });
        })
        .detach();
}

/// Return false from Open if the hit is no longer eligible, for example a
/// disabled or replaced menu. Other phases are routed to the same handler.
pub fn hold_and_menu(
    hit: &Hitbox,
    trigger: Trigger,
    window: &mut Window,
    handle: impl Fn(MenuEvent, &mut Window, &mut App) -> bool + 'static,
) {
    let scroll = window.in_scroll_container();
    let active = Rc::new(Cell::new(None::<Stroke>));
    let handle: Handler = Rc::new(handle);
    window.on_pointer(hit, move |e: &PointerEvent, pass: TouchPass, window, cx| {
        let event = &e.event;
        let touch = e.kind == PointerKind::Touch;
        if pass == TouchPass::Main && event.phase == TouchPhase::Started {
            if active.get().is_some()
                || e.down_consumed()
                || !window.is_window_active()
                || (!touch && e.button != Some(MouseButton::Left))
                // A neighboring action owns the expanded edge. It must not
                // also arm the card's long press or select a row behind it.
                || e.has_expanded_target()
                || trigger.native_scroll(touch)
                || window.has_active_prompt()
            {
                return;
            }
            let waiting = trigger.waits();
            let yield_up = match trigger {
                Trigger::Press { up } if touch && scroll => Some(up),
                _ => None,
            };
            let slop = if touch || waiting {
                gesture_tuning(window).touch_slop
            } else {
                gpui_kit::px(18. * f32::from(window.rem_size()) / 16.)
            };
            let stroke = Stroke {
                began: Instant::now(),
                id: event.id,
                start: event.position,
                slop,
                yield_up,
                waiting,
                claimed: false,
                sliding: false,
            };
            if waiting {
                active.set(Some(stroke));
                arm(&active, handle.clone(), window, cx, e.kind);
            } else if handle(stroke.event(PressSlide::Open, stroke.start), window, cx) {
                active.set(Some(stroke));
                e.consume_down();
            }
            return;
        }
        let Some(mut stroke) = active.get().filter(|s| s.id == event.id) else {
            return;
        };
        if pass == TouchPass::Initial {
            return;
        }
        if event.phase == TouchPhase::Cancelled
            || !window.is_window_active()
            || (!stroke.claimed && e.move_consumed())
            || (stroke.waiting && (e.down_consumed() || (!touch && !e.inside_bounds())))
        {
            active.set(None);
            if !stroke.waiting {
                handle(stroke.event(PressSlide::Cancel, event.position), window, cx);
            }
            return;
        }
        if pass != TouchPass::Main || event.phase == TouchPhase::Started {
            return;
        }
        let ended = event.phase == TouchPhase::Ended;
        let Some(action) = stroke.advance(event.position, ended) else {
            // Preserve the original row, tap eligibility and scroll arbitration.
            if matches!(trigger, Trigger::List { .. }) && !cx.reduce_motion() {
                handle(stroke.event(PressSlide::Follow, event.position), window, cx);
            }
            return;
        };
        if stroke.waiting {
            active.set(None);
            // A context menu leaves a short tap to the original action.
            return;
        }
        if stroke.sliding {
            stroke.claimed = true;
            e.consume_move();
        }
        if ended {
            e.consume_down();
        }
        active.set((action == PressSlide::Track).then_some(stroke));
        handle(stroke.event(action, event.position), window, cx);
    });
}

/// A backdrop is below the occluding panel. It participates only when its
/// original hit is eligible; a redraw cannot turn an inside press into a
/// dismissal. Preserve native mouse-down timing and wait for a touch tap.
pub fn backdrop(
    hit: &Hitbox,
    window: &mut Window,
    eligible: impl Fn(&PointerEvent, &mut Window, &mut App) -> bool + 'static,
    dismiss: impl Fn(&mut Window, &mut App) + 'static,
) {
    let mut pending = None;
    window.on_pointer(hit, move |e, pass, window, cx| {
        if pass != TouchPass::Main {
            return;
        }
        if e.phase == TouchPhase::Started {
            if e.button.is_some_and(|b| b != MouseButton::Left)
                || e.down_consumed()
                || !window.is_window_active()
                || window.has_active_prompt()
                || !eligible(e, window, cx)
            {
                return;
            }
            // Keep a second outside press off the page underneath, without
            // replacing the original dismissal or firing it twice.
            e.consume_down();
            if pending.is_some() {
                return;
            }
            if e.kind == PointerKind::Mouse {
                dismiss(window, cx);
            } else {
                pending = Some(e.id);
            }
            return;
        }
        if pending != Some(e.id) {
            return;
        }
        let aborted = e.phase == TouchPhase::Cancelled
            || e.move_consumed()
            || !window.is_window_active()
            || (e.position - e.start_position).magnitude()
                > f64::from(gesture_tuning(window).touch_slop);
        if aborted || e.phase == TouchPhase::Ended {
            pending = None;
            if !aborted && eligible(e, window, cx) {
                dismiss(window, cx);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{point, px};

    fn stroke(up: bool) -> Stroke {
        Stroke {
            began: Instant::now(),
            id: TouchId(1),
            start: Point::default(),
            slop: px(12.),
            yield_up: Some(up),
            waiting: false,
            claimed: false,
            sliding: false,
        }
    }

    #[test]
    fn only_explicit_context_menus_wait() {
        assert!(Trigger::Hold.waits());
        for up in [false, true] {
            assert!(!Trigger::Press { up }.waits());
        }
        for touch in [false, true] {
            assert!(!Trigger::List { scrollable: false }.native_scroll(touch));
            assert_eq!(
                Trigger::List { scrollable: true }.native_scroll(touch),
                touch
            );
        }
    }

    #[test]
    fn sliding_towards_the_panel_claims_without_a_timeout_and_keeps_reversals() {
        for up in [true, false] {
            let dy = if up { -13. } else { 13. };
            let mut s = stroke(up);
            assert_eq!(
                s.advance(point(px(0.), px(dy)), false),
                Some(PressSlide::Track)
            );
            assert_eq!(
                s.advance(point(px(0.), px(-dy)), false),
                Some(PressSlide::Track)
            );
            assert_eq!(s.advance(Point::default(), true), Some(PressSlide::Release));
        }
    }

    #[test]
    fn reverse_vertical_pan_belongs_to_a_scroll_parent_only() {
        for up in [true, false] {
            let at = point(px(5.), px(if up { 14. } else { -14. }));
            let mut s = stroke(up);
            assert_eq!(s.advance(at, false), Some(PressSlide::Cancel));
            assert!(!s.sliding);
            s.yield_up = None;
            assert_eq!(s.advance(at, false), Some(PressSlide::Track));
        }
    }

    #[test]
    fn short_tap_and_release_only_slide_are_distinct() {
        let mut s = stroke(false);
        let jitter = point(px(0.), px(12.));
        assert_eq!(s.advance(jitter, false), None);
        assert_eq!(s.advance(jitter, true), Some(PressSlide::Tap));
        assert_eq!(
            s.advance(point(px(0.), px(13.)), true),
            Some(PressSlide::Release)
        );
    }

    #[test]
    fn a_pending_long_press_loses_on_a_diagonal_before_the_deadline() {
        let mut s = stroke(false);
        s.waiting = true;
        let at = point(px(9.), px(9.));
        assert_eq!(s.advance(at, false), Some(PressSlide::Cancel));
        assert!(!s.sliding);
    }
}
