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
            state.track(self.bounds, contact.start, now);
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
        event.phase == TouchPhase::Moved
            && contact.deadline.is_none()
            && self.follow
            && state.track(self.bounds, event.position, now)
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
    let feedback = Feedback {
        bounds: hit.bounds,
        follow,
        duration,
    };
    let fixed = action.as_ref().is_some_and(PressAction::fixed);
    let scale = f32::from(window.rem_size()) / 16.;
    let in_scroll = !fixed && (state.get().grouped || window.in_scroll_container());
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
                    Policy::InScroll(TouchThresholds::new(window))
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
            TouchPass::Main if e.phase == TouchPhase::Ended => {
                if event.down_consumed() || event.move_consumed() || !window.is_window_active() {
                    return;
                }
                let Some(action) = &action else { return };
                let margin = action.accepts(event.bounds(), e.position, scale);
                if mouse {
                    if !event.bounds().contains(&e.position) && margin && current.mouse_held() {
                        action.tap(event, window, cx);
                    }
                    return;
                }
                let Some(contact) = current.contact.filter(|c| c.id == e.id) else {
                    return;
                };
                if !contact.escaped(event.bounds(), e.position)
                    && (margin || (!fixed && event.inside_bounds()))
                {
                    feedback.finish(&mut current, e, false, Instant::now());
                    state.set(current);
                    cx.notify(view);
                    event.consume_down();
                    action.tap(event, window, cx);
                }
            }
            TouchPass::Final if mouse => {
                let now = Instant::now();
                let changed = if event.move_consumed()
                    || e.phase == TouchPhase::Cancelled
                    || !event.bounds().contains(&e.position)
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
                let cancelled = event.down_consumed()
                    || event.move_consumed()
                    || !window.is_window_active()
                    || (!fixed && !event.inside_bounds());
                let changed = feedback.finish(&mut current, e, cancelled, Instant::now());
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
            follow: false,
        }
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
