//! Press animation and activation share one bound pointer.
//! A pending scrollable press has no painted state and no animation frame loop.
use super::*;
use crate::design_system::{AxisDrag, gesture::TouchThresholds};
use gpui_kit::{Hitbox, PointerKind, TouchEvent, TouchId, TouchPass, TouchPhase};

#[derive(Clone, Copy)]
enum Policy {
    Fixed,
    InScroll(TouchThresholds),
}

#[derive(Clone, Copy)]
pub(super) struct Contact {
    id: TouchId,
    start: Point<Pixels>,
    latest: Point<Pixels>,
    disarmed: bool,
    policy: Policy,
    deadline: Option<Instant>,
}

impl Contact {
    fn new(event: &TouchEvent, policy: Policy, now: Instant) -> Self {
        let delay = match policy {
            Policy::Fixed => Duration::ZERO,
            Policy::InScroll(touch) => touch.tap_timeout,
        };
        Self {
            id: event.id,
            start: event.position,
            latest: event.position,
            disarmed: false,
            policy,
            deadline: Some(now + delay),
        }
    }

    fn escaped(self, bounds: Bounds<Pixels>, position: Point<Pixels>) -> bool {
        match self.policy {
            Policy::Fixed => false,
            Policy::InScroll(touch) => {
                let delta = position - self.start;
                (bounds.contains(&self.start) && !bounds.contains(&position))
                    || AxisDrag::dominant(delta, touch.slop).is_some()
            }
        }
    }
}

#[derive(Clone, Copy)]
struct Feedback {
    bounds: Bounds<Pixels>,
    follow: bool,
    slop: Pixels,
    duration: Duration,
}

impl Feedback {
    fn light(self, state: &mut State, now: Instant) {
        let Some(mut contact) = state.contact else {
            return;
        };
        if contact.deadline.take().is_none() {
            return;
        }
        state.begin(now, true, self.duration);
        state.contact = Some(contact);
        if state.grouped
            && let Some(press) = &mut state.press
        {
            // The timer already applied the platform delay.
            press.row_delay = Duration::ZERO;
        }
        if self.follow {
            state.track(self.bounds, contact.latest, now);
        }
    }

    fn wake(self, state: &mut State, id: TouchId, deadline: Instant) -> bool {
        if !state
            .contact
            .is_some_and(|c| c.id == id && c.deadline == Some(deadline))
        {
            return false;
        }
        self.light(state, deadline);
        true
    }

    fn release(self, state: &mut State, event: &TouchEvent, accepted: bool, now: Instant) -> bool {
        let Some(contact) = state.contact else {
            return false;
        };
        // A coalesced DOWN/UP can omit MOVE. Main precedes GPUI's native
        // pan check, so reject terminal displacement before running the action.
        if !accepted
            || contact.disarmed
            || contact.id != event.id
            || AxisDrag::dominant(event.position - contact.start, self.slop).is_some()
            || contact.escaped(self.bounds, event.position)
        {
            return false;
        }
        self.finish(state, event, false, now)
    }

    // Inside a scroll view an already-visible face can cross an edge by
    // less than slop. Keep its spring live without reserving a parent pan.
    fn follow_edge(
        self,
        state: &mut State,
        event: &TouchEvent,
        inside: bool,
        now: Instant,
    ) -> bool {
        if !self.follow || state.grouped || event.phase != TouchPhase::Moved {
            return false;
        }
        let Some(mut contact) = state.contact else {
            return false;
        };
        if contact.id != event.id
            || contact.deadline.is_some()
            || (inside && !contact.escaped(self.bounds, event.position))
            || AxisDrag::dominant(event.position - contact.start, self.slop).is_some()
        {
            return false;
        }
        contact.disarmed = true;
        state.contact = Some(contact);
        state.track(self.bounds, event.position, now);
        true
    }

    fn finish(self, state: &mut State, event: &TouchEvent, cancelled: bool, now: Instant) -> bool {
        let Some(contact) = state.contact.filter(|c| c.id == event.id) else {
            return false;
        };
        if cancelled
            || event.phase == TouchPhase::Cancelled
            || contact.escaped(self.bounds, event.position)
        {
            state.contact = None;
            return contact.deadline.is_none() && state.finish_touch(now, self.duration, true);
        }
        if event.phase == TouchPhase::Ended {
            // A confirmed quick tap gets the same release as a visible press.
            self.light(state, now);
            state.contact = None;
            return state.finish_touch(now, self.duration, false);
        }
        if event.phase != TouchPhase::Moved || !self.follow {
            return false;
        }
        if contact.deadline.is_some() {
            // Keep a sub-slop adjustment during the scroll arbitration delay.
            // The original DOWN still defines the cancellation radius.
            state.contact = Some(Contact {
                latest: event.position,
                ..contact
            });
            return false;
        }
        state.track(self.bounds, event.position, now)
    }
}

pub(super) fn observe(
    state: Rc<Cell<State>>,
    hit: Hitbox,
    duration: Duration,
    follow: bool,
    action: Option<PressAction>,
    window: &mut Window,
) {
    let view = window.current_view();
    let thresholds = TouchThresholds::new(window);
    let feedback = Feedback {
        bounds: hit.bounds,
        slop: thresholds.slop,
        follow,
        duration,
    };
    let fixed = action.as_ref().is_some_and(PressAction::fixed);
    let scale = f32::from(window.rem_size()) / 16.;
    let in_scroll = !fixed && (state.get().grouped || window.in_scroll_container());
    let elastic = follow && !in_scroll && !state.get().grouped;
    crate::pointer::tap_and_press(&hit, window, move |event, pass, window, cx| {
        let e = &event.event;
        let mouse = event.kind == PointerKind::Mouse;
        let mut current = state.get();
        let feedback = Feedback {
            bounds: event.bounds(),
            ..feedback
        };
        match pass {
            TouchPass::Initial if e.phase == TouchPhase::Started => {
                if event.down_consumed()
                    || current.contact.is_some()
                    || current.key.is_some()
                    || current.mouse_held()
                    || !window.is_window_active()
                {
                    return;
                }
                if mouse {
                    let now = Instant::now();
                    current.begin(now, false, duration);
                    if follow {
                        current.track(event.bounds(), e.position, now);
                    }
                    state.set(current);
                    cx.notify(view);
                    return;
                }
                let policy = if in_scroll {
                    Policy::InScroll(thresholds)
                } else {
                    Policy::Fixed
                };
                let now = Instant::now();
                let contact = Contact::new(e, policy, now);
                current.contact = Some(contact);
                if let Some(deadline) = contact.deadline.filter(|&t| t > now) {
                    state.set(current);
                    let weak = Rc::downgrade(&state);
                    window
                        .spawn(cx, async move |cx| {
                            let delay = deadline.saturating_duration_since(Instant::now());
                            cx.background_executor().timer(delay).await;
                            let Some(state) = weak.upgrade() else { return };
                            let _ = cx.update(|window, cx| {
                                let mut current = state.get();
                                if window.is_window_active()
                                    && window.is_visible()
                                    && feedback.wake(&mut current, contact.id, deadline)
                                {
                                    state.set(current);
                                    cx.notify(view);
                                }
                            });
                        })
                        .detach();
                } else {
                    feedback.light(&mut current, now);
                    state.set(current);
                    cx.notify(view);
                }
            }
            TouchPass::Main if e.phase == TouchPhase::Moved && !mouse && elastic => {
                // A stationary toolbar has no pan to hand off to. Keep the
                // original contact across its edge and disarm activation.
                if !event.down_consumed()
                    && current.contact.is_some_and(|c| c.id == e.id)
                    && (!event.inside_bounds()
                        || AxisDrag::dominant(e.position - event.start_position, thresholds.slop)
                            .is_some())
                {
                    event.consume_move();
                }
            }
            TouchPass::Main if e.phase == TouchPhase::Ended => {
                if event.down_consumed() || event.move_consumed() || !window.is_window_active() {
                    return;
                }
                let Some(action) = &action else { return };
                let margin = action.accepts(event.bounds(), e.position, scale);
                if mouse {
                    if !event.bounds().contains(&e.position)
                        && margin
                        && current.mouse_held()
                        && !cx.has_active_drag()
                        && window.captured_hitbox().is_none()
                    {
                        let now = Instant::now();
                        current.end(now, duration);
                        current.enter(false, now, duration);
                        state.set(current);
                        cx.notify(view);
                        event.consume_down();
                        action.tap(event, window, cx);
                    }
                    return;
                }
                // A bound action owns the release even after its feedback
                // was cancelled. A sub-slop exit and return would otherwise
                // re-enter the same handler through GPUI's compatibility tap.
                event.consume_down();
                let accepted = margin || (!fixed && event.inside_bounds());
                if feedback.release(&mut current, e, accepted, Instant::now()) {
                    state.set(current);
                    cx.notify(view);
                    action.tap(event, window, cx);
                }
            }
            TouchPass::Final if mouse => {
                let now = Instant::now();
                let outside = !event.bounds().contains(&e.position);
                let within_margin = e.phase == TouchPhase::Moved
                    && action
                        .as_ref()
                        .is_some_and(|a| a.accepts(event.bounds(), e.position, scale));
                let changed = if event.move_consumed()
                    || e.phase == TouchPhase::Cancelled
                    || (outside && !within_margin && !(elastic && e.phase == TouchPhase::Moved))
                {
                    current.pointer(false, false, now, duration)
                } else {
                    e.phase == TouchPhase::Ended && current.end(now, duration)
                };
                if changed {
                    state.set(current);
                    cx.notify(view);
                }
            }
            TouchPass::Final => {
                // tap_and_press sends Cancelled when another recognizer wins.
                // Our own move consumption only suppresses the eventual click.
                let cancelled = !window.is_window_active()
                    || (e.phase == TouchPhase::Ended && event.down_consumed())
                    || (!fixed && !elastic && !event.inside_bounds());
                let now = Instant::now();
                let changed = (in_scroll
                    && action.is_some()
                    && window.is_window_active()
                    && feedback.follow_edge(&mut current, e, event.inside_bounds(), now))
                    || feedback.finish(&mut current, e, cancelled, now);
                state.set(current);
                if changed {
                    cx.notify(view);
                }
            }
            _ => {}
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::size;

    fn finger(id: u64, phase: TouchPhase, x: f32) -> TouchEvent {
        TouchEvent {
            id: TouchId(id),
            position: point(px(x), px(20.)),
            phase,
            ..Default::default()
        }
    }

    fn feedback() -> Feedback {
        Feedback {
            bounds: Bounds::new(Default::default(), size(px(160.), px(48.))),
            duration: MOTION_FAST,
            slop: TouchThresholds::TEST.slop,
            follow: false,
        }
    }

    #[test]
    fn delayed_press_uses_the_latest_position_without_moving_the_scroll_origin() {
        let now = Instant::now();
        let down = finger(1, TouchPhase::Started, 80.);
        let contact = Contact::new(&down, Policy::InScroll(TouchThresholds::TEST), now);
        let deadline = contact.deadline.unwrap();
        let mut state = State {
            contact: Some(contact),
            ..State::default()
        };
        let face = Feedback {
            follow: true,
            ..feedback()
        };
        let moved = finger(1, TouchPhase::Moved, 86.);
        assert!(!face.finish(&mut state, &moved, false, now));
        assert!(face.wake(&mut state, down.id, deadline));
        assert_eq!(state.follow.unwrap().target[0], (6_f32 / 80.).tanh());
        let pan = finger(1, TouchPhase::Moved, 89.);
        assert!(face.finish(&mut state, &pan, false, deadline));
        assert!(state.contact.is_none());
    }

    #[test]
    fn a_lit_scroll_button_keeps_the_face_across_a_small_exit_but_never_the_click() {
        let now = Instant::now();
        let down = finger(1, TouchPhase::Started, 2.);
        let contact = Contact::new(&down, Policy::InScroll(TouchThresholds::TEST), now);
        let deadline = contact.deadline.unwrap();
        let mut state = State {
            contact: Some(contact),
            ..State::default()
        };
        let face = Feedback {
            follow: true,
            ..feedback()
        };
        let outside = finger(1, TouchPhase::Moved, -1.);
        assert!(!face.follow_edge(&mut state, &outside, false, now));
        assert!(face.wake(&mut state, down.id, deadline));
        assert!(face.follow_edge(&mut state, &outside, false, deadline));
        assert!(state.press.unwrap().release.is_none());
        let up = finger(1, TouchPhase::Ended, 2.);
        assert!(!face.release(&mut state, &up, true, deadline));
        let pan = finger(1, TouchPhase::Moved, -10.);
        assert!(!face.follow_edge(&mut state, &pan, false, deadline));
        assert!(face.finish(&mut state, &pan, true, deadline));
        assert!(state.contact.is_none());
    }

    #[test]
    fn an_up_without_moves_cannot_activate_after_crossing_slop_inside_a_wide_face() {
        let now = Instant::now();
        let down = finger(1, TouchPhase::Started, 40.);
        let up = finger(1, TouchPhase::Ended, 80.);
        let mut state = State {
            contact: Some(Contact::new(&down, Policy::Fixed, now)),
            ..State::default()
        };
        feedback().light(&mut state, now);
        assert!(!feedback().release(&mut state, &up, true, now));
        assert!(feedback().finish(&mut state, &up, true, now));
        assert!(state.press.unwrap().cancelled);
    }

    #[test]
    fn silent_scroll_cancel_rejects_late_release_and_a_stale_timer() {
        let start = Instant::now();
        let down = finger(1, TouchPhase::Started, 40.);
        let policy = Policy::InScroll(TouchThresholds::TEST);
        let contact = Contact::new(&down, policy, start);
        let deadline = contact.deadline.unwrap();
        for grouped in [true, false] {
            for (x, consumed) in [(49., false), (40., true)] {
                let mut state = State {
                    grouped,
                    contact: Some(contact),
                    ..State::default()
                };
                let event = finger(1, TouchPhase::Moved, x);
                let end = start + Duration::from_millis(10);
                assert!(!feedback().finish(&mut state, &event, consumed, end));
                let up = finger(1, TouchPhase::Ended, 40.);
                assert!(!feedback().finish(&mut state, &up, false, end));
                assert!(state.contact.is_none());
                assert!(state.press.is_none());
                state.contact = Some(Contact::new(&down, policy, end));
                assert!(!feedback().wake(&mut state, down.id, deadline));
                let (motion, moving) = state.sample(deadline, MOTION_FAST, false);
                assert_eq!(motion.depth, 0.);
                assert!(!moving);
            }
        }
    }

    #[test]
    fn a_sub_slop_exit_and_return_cannot_reactivate_the_original_press() {
        let start = Instant::now();
        let down = finger(1, TouchPhase::Started, 2.);
        let outside = finger(1, TouchPhase::Moved, -1.);
        let up = finger(1, TouchPhase::Ended, 2.);
        for policy in [Policy::Fixed, Policy::InScroll(TouchThresholds::TEST)] {
            let mut state = State {
                contact: Some(Contact::new(&down, policy, start)),
                ..State::default()
            };
            if matches!(policy, Policy::Fixed) {
                feedback().light(&mut state, start);
            }
            let mut normal = state;
            feedback().finish(&mut state, &outside, true, start);
            assert!(!feedback().release(&mut state, &up, true, start));
            assert!(feedback().release(&mut normal, &up, true, start));
            assert!(!feedback().release(&mut normal, &up, true, start));
        }
    }

    #[test]
    fn elastic_face_tracks_outside_and_back_until_the_drag_is_cancelled() {
        let start = Instant::now();
        let down = finger(1, TouchPhase::Started, 80.);
        let mut state = State {
            contact: Some(Contact::new(&down, Policy::Fixed, start)),
            ..State::default()
        };
        let face = Feedback {
            follow: true,
            ..feedback()
        };
        face.light(&mut state, start);
        for (i, x) in [220., -80., 80.].into_iter().enumerate() {
            let now = start + Duration::from_millis(80 * (i + 1) as u64);
            let event = finger(1, TouchPhase::Moved, x);
            assert!(face.finish(&mut state, &event, false, now));
            let target = state.follow.unwrap().target[0];
            assert_eq!(target, ((x - 80.) / 80.).tanh());
            assert!(state.contact.is_some());
            assert!(state.press.unwrap().release.is_none());
        }
        let end = start + Duration::from_millis(300);
        let cancel = finger(1, TouchPhase::Cancelled, 80.);
        assert!(face.finish(&mut state, &cancel, false, end));
        assert!(state.contact.is_none());
        assert!(state.press.unwrap().cancelled);
        let up = finger(1, TouchPhase::Ended, 80.);
        assert!(!face.release(&mut state, &up, true, end));
    }

    #[test]
    fn quick_tap_flashes_once_and_only_for_its_own_pointer() {
        let start = Instant::now();
        let down = finger(1, TouchPhase::Started, 40.);
        let contact = Contact::new(&down, Policy::InScroll(TouchThresholds::TEST), start);
        let mut state = State {
            grouped: true,
            contact: Some(contact),
            ..State::default()
        };
        let end = start + Duration::from_millis(10);
        let other = finger(2, TouchPhase::Ended, 40.);
        assert!(!feedback().finish(&mut state, &other, false, end));
        let up = finger(1, TouchPhase::Ended, 40.);
        assert!(feedback().finish(&mut state, &up, false, end));
        assert_eq!(state.sample(end, MOTION_FAST, false).0.depth, 1.);
        assert!(!feedback().finish(&mut state, &up, false, end));
        assert!(!feedback().wake(&mut state, down.id, contact.deadline.unwrap()));
        let (settled, moving) = state.sample(end + ROW_RELEASE, MOTION_FAST, false);
        assert_eq!(settled.depth, 0.);
        assert!(!moving);
    }
}
