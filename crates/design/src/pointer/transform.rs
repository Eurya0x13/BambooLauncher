//! A canvas owns its own contact set. Changing the finger count starts a
//! fresh coordinate basis and never promotes the remaining finger to a tap.
use crate::design_system::{VelocityTracker, gesture_tuning};
use gpui_kit::{
    App, ElementId, Hitbox, MouseButton, PinchEvent, Pixels, Point, PointerEvent, PointerKind,
    TouchEvent, TouchId, TouchPass, TouchPhase, Window, point,
};
use std::time::{Duration, Instant};

pub enum Transform2d {
    Drag {
        phase: TouchPhase,
        position: Point<Pixels>,
        time: Instant,
        velocity: Point<f32>,
        touch: bool,
        secondary: bool,
        double: bool,
        resumed: bool,
    },
    Pinch(PinchEvent),
}

// Same stopped-finger gap as GPUI's touch recognizer and VelocityTracker.
const STOPPED_GAP: Duration = Duration::from_millis(40);

type At = Point<Pixels>;
type Finger = (TouchId, At);
type Listener = Box<dyn FnMut(Transform2d, &mut Window, &mut App)>;

struct Stroke {
    first: Finger,
    second: Option<Finger>,
    touch: bool,
    secondary: bool,
    double: bool,
    resumed: bool,
    resume_on_move: bool,
    moving: bool,
    start: At,
    last_motion: Instant,
    trackers: [VelocityTracker; 2],
    cap: f32,
}

impl Stroke {
    fn new(event: &PointerEvent, time: Instant, cap: f32) -> Self {
        Self {
            first: (event.event.id, event.event.position),
            second: None,
            touch: event.kind == PointerKind::Touch,
            secondary: event.button == Some(MouseButton::Right),
            double: event.click_count == 2,
            resumed: false,
            resume_on_move: false,
            moving: false,
            start: event.event.position,
            last_motion: time,
            trackers: [VelocityTracker::new(time); 2],
            cap,
        }
    }

    fn drag(&self, phase: TouchPhase, time: Instant) -> Transform2d {
        let velocity = if matches!(phase, TouchPhase::Ended | TouchPhase::Cancelled)
            && time.saturating_duration_since(self.last_motion) <= STOPPED_GAP
        {
            self.trackers
                .map(|axis| axis.velocity().clamp(-self.cap, self.cap))
        } else {
            [0.; 2]
        };
        Transform2d::Drag {
            phase,
            position: self.first.1,
            time,
            velocity: point(velocity[0], velocity[1]),
            touch: self.touch,
            secondary: self.secondary,
            double: self.double,
            resumed: self.resumed,
        }
    }

    fn pair(&self) -> Option<(At, f32)> {
        let a = self.first.1;
        let b = self.second?.1;
        Some(((a + b) * 0.5, ((a - b).magnitude() as f32).max(4.)))
    }

    fn pinch(phase: TouchPhase, position: At, delta: f32) -> Transform2d {
        Transform2d::Pinch(PinchEvent {
            phase,
            position,
            delta,
            ..Default::default()
        })
    }

    fn cancel(&self, time: Instant) -> Transform2d {
        match self.pair() {
            Some((center, _)) => Self::pinch(TouchPhase::Cancelled, center, 0.),
            None => self.drag(TouchPhase::Cancelled, time),
        }
    }

    // True ends the complete stroke. Ignore a third finger rather than
    // letting its release replace either endpoint or finish the transform.
    fn advance(
        &mut self,
        event: &TouchEvent,
        time: Instant,
        mut emit: impl FnMut(Transform2d),
    ) -> bool {
        use TouchPhase::*;
        let first = self.first.0 == event.id;
        let second = self.second.is_some_and(|(id, _)| id == event.id);
        if event.phase == Started {
            if !first && self.second.is_none() && self.touch {
                if !self.resume_on_move {
                    emit(self.drag(Cancelled, time));
                }
                self.resume_on_move = false;
                self.moving = true;
                self.second = Some((event.id, event.position));
                emit(Self::pinch(Started, self.pair().unwrap().0, 0.));
            }
            return false;
        }
        if !first && !second {
            return false;
        }
        if let Some((center, old)) = self.pair() {
            if matches!(event.phase, Ended | Cancelled) {
                emit(Self::pinch(event.phase, center, 0.));
                let other = self.second.take().unwrap();
                if first {
                    self.first = other;
                }
                self.start = self.first.1;
                self.resumed = true;
                self.double = false;
                self.last_motion = time;
                self.trackers = [VelocityTracker::new(time); 2];
                // A palm rejection cancels one pointer. A focus loss sends
                // Cancel for each pointer. Only a real move distinguishes them.
                self.resume_on_move = event.phase == Cancelled;
                if !self.resume_on_move {
                    emit(self.drag(Started, time));
                }
            } else {
                if first {
                    self.first.1 = event.position;
                } else {
                    self.second = Some((event.id, event.position));
                }
                let (center, distance) = self.pair().unwrap();
                emit(Self::pinch(
                    Moved,
                    center,
                    (distance / old - 1.).clamp(-0.5, 1.),
                ));
            }
            return false;
        }

        if self.resume_on_move {
            if event.phase != Moved {
                return true;
            }
            if event.position == self.first.1 {
                return false;
            }
            self.resume_on_move = false;
            emit(self.drag(Started, self.last_motion));
        }
        if event.phase == Cancelled {
            emit(self.cancel(time));
            return true;
        }

        // A repeated UP is a timestamp, not a new movement. Fitting it can
        // reverse a fling. A coalesced UP at a new position is a real sample.
        if event.position != self.first.1 {
            self.first.1 = event.position;
            self.last_motion = time;
            let distance = event.position - self.start;
            self.trackers[0].push(time, distance.x.into());
            self.trackers[1].push(time, distance.y.into());
        }
        emit(self.drag(event.phase, time));
        event.phase == Ended
    }
}

struct Surface {
    stroke: Option<Stroke>,
    native: Option<At>,
    right_button: bool,
    // Keep one hardware-to-process clock mapping across taps.
    clock: Option<(PointerKind, u64, Instant)>,
    listener: Listener,
}

impl Surface {
    fn time(&mut self, kind: PointerKind, ns: u64) -> Instant {
        if ns == 0 {
            return Instant::now();
        }
        if self
            .clock
            .is_some_and(|(source, start, _)| source != kind || start > ns)
        {
            self.clock = None;
        }
        let (_, start, epoch) = *self.clock.get_or_insert_with(|| (kind, ns, Instant::now()));
        epoch
            .checked_add(Duration::from_nanos(ns.saturating_sub(start)))
            .unwrap_or_else(Instant::now)
    }

    fn cancel(&mut self, window: &mut Window, cx: &mut App) {
        if let Some(stroke) = self.stroke.take()
            && !stroke.resume_on_move
        {
            (self.listener)(stroke.cancel(Instant::now()), window, cx);
        }
        if let Some(at) = self.native.take() {
            (self.listener)(Stroke::pinch(TouchPhase::Cancelled, at, 0.), window, cx);
        }
    }

    fn observe(&mut self, e: &PointerEvent, window: &mut Window, cx: &mut App) {
        let event = &e.event;
        let time = self.time(e.kind, e.time_ns);
        if event.phase == TouchPhase::Started {
            // A floating tool's extended target can include the canvas in its
            // hit chain. Leave that finger with the tool, even during a drag.
            if e.has_expanded_target()
                || e.down_consumed()
                || e.move_consumed()
                || !window.is_window_active()
                || self.native.is_some()
                || (e.kind == PointerKind::Mouse
                    && e.button != Some(MouseButton::Left)
                    && !(self.right_button && e.button == Some(MouseButton::Right)))
            {
                return;
            }
            if let Some(stroke) = &self.stroke {
                if !stroke.touch || e.kind != PointerKind::Touch {
                    return;
                }
                e.consume_down();
                e.consume_move();
                window.consume_pointer_move(stroke.first.0);
            } else {
                e.consume_down();
                let stroke = Stroke::new(e, time, gesture_tuning(window).max_fling_velocity);
                (self.listener)(stroke.drag(TouchPhase::Started, time), window, cx);
                self.stroke = Some(stroke);
                return;
            }
        }
        let Some(stroke) = &mut self.stroke else {
            return;
        };
        if event.phase != TouchPhase::Started
            && event.id != stroke.first.0
            && !stroke.second.is_some_and(|(id, _)| id == event.id)
        {
            return;
        }
        if event.phase != TouchPhase::Started && e.move_consumed() && !stroke.moving {
            self.cancel(window, cx);
            return;
        }
        if event.phase == TouchPhase::Moved {
            if !stroke.moving
                && stroke.touch
                && (event.position - stroke.start).magnitude()
                    <= f64::from(gesture_tuning(window).touch_slop)
            {
                // Keep the physical anchor fresh if another finger arrives.
                stroke.first.1 = event.position;
                return;
            }
            stroke.moving = true;
            e.consume_move();
        }
        let ended = stroke.advance(event, time, |step| (self.listener)(step, window, cx));
        if ended {
            self.stroke = None;
        }
    }
}

/// Bind both mouse buttons, touch and native desktop pinch to a visible canvas.
/// Repaint replaces only the listener (including its latest geometry). The
/// original pointer chain keeps a weak handle, so unmount cancels the stroke.
pub fn transform_2d(
    id: impl Into<ElementId>,
    hit: &Hitbox,
    right_button: bool,
    window: &mut Window,
    cx: &mut App,
    listener: impl FnMut(Transform2d, &mut Window, &mut App) + 'static,
) {
    let state = window.use_keyed_state::<Surface>(id, cx, |window, cx| {
        cx.on_release_in(window, Surface::cancel).detach();
        cx.observe_window_activation(window, |surface, window, cx| {
            if !window.is_window_active() {
                surface.cancel(window, cx);
            }
        })
        .detach();
        Surface {
            stroke: None,
            native: None,
            right_button,
            clock: None,
            listener: Box::new(|_, _, _| {}),
        }
    });
    state.update(cx, |surface, _| {
        surface.right_button = right_button;
        surface.listener = Box::new(listener);
    });
    let pointer = state.downgrade();
    window.on_pointer(hit, move |event: &PointerEvent, pass, window, cx| {
        if pass == TouchPass::Main {
            let _ = pointer.update(cx, |surface, cx| surface.observe(event, window, cx));
        }
    });
    let native = state.downgrade();
    let area = hit.clone();
    window.on_mouse_event(move |event: &PinchEvent, pass, window, cx| {
        if !pass.bubble() {
            return;
        }
        let _ = native.update(cx, |surface, cx| {
            if surface.stroke.is_some() {
                return;
            }
            if event.phase == TouchPhase::Started {
                if !area.is_hovered(window) || !window.is_window_active() {
                    return;
                }
            } else if surface.native.is_none() {
                return;
            }
            surface.native = matches!(event.phase, TouchPhase::Started | TouchPhase::Moved)
                .then_some(event.position);
            (surface.listener)(Transform2d::Pinch(event.clone()), window, cx);
            cx.stop_propagation();
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use TouchPhase::*;
    use gpui_kit::px;

    fn at(x: f32) -> At {
        point(px(x), px(25.))
    }

    fn stroke(now: Instant) -> Stroke {
        Stroke {
            first: (TouchId(1), at(20.)),
            second: None,
            touch: true,
            secondary: false,
            double: false,
            resumed: false,
            resume_on_move: false,
            moving: false,
            start: at(20.),
            last_motion: now,
            trackers: [VelocityTracker::new(now); 2],
            cap: 800.,
        }
    }

    fn sample(id: u64, phase: TouchPhase, x: f32) -> TouchEvent {
        TouchEvent {
            id: TouchId(id),
            phase,
            position: at(x),
            ..Default::default()
        }
    }

    #[test]
    fn pinch_rebases_either_survivor_without_a_click_or_old_velocity() {
        for (lift, still, x) in [(1, 2, 90.), (2, 1, 30.)] {
            let now = Instant::now();
            let mut state = stroke(now);
            let mut steps = Vec::new();
            for e in [
                sample(1, Moved, 30.),
                sample(2, Started, 70.),
                sample(3, Started, 100.),
                sample(3, Ended, 100.),
                sample(2, Moved, 90.),
                sample(lift, Ended, 100.),
                sample(still, Ended, x),
            ] {
                state.advance(&e, now, |s| steps.push(s));
            }
            let [
                Transform2d::Drag { phase: Moved, .. },
                Transform2d::Drag {
                    phase: Cancelled, ..
                },
                Transform2d::Pinch(start),
                Transform2d::Pinch(zoom),
                Transform2d::Pinch(end),
                Transform2d::Drag {
                    phase: Started,
                    position,
                    resumed: true,
                    ..
                },
                Transform2d::Drag {
                    phase: Ended,
                    velocity,
                    resumed: true,
                    ..
                },
            ] = steps.as_slice()
            else {
                panic!("unexpected transform sequence")
            };
            assert_eq!((start.phase, start.position), (Started, at(50.)));
            assert_eq!(
                (zoom.phase, zoom.position, zoom.delta),
                (Moved, at(60.), 0.5)
            );
            assert_eq!(end.phase, Ended);
            assert_eq!(*position, at(x));
            assert_eq!(*velocity, Point::default());
        }
    }

    #[test]
    fn full_cancel_or_stationary_release_after_a_palm_rejection_never_restarts_drag() {
        for terminal in [Cancelled, Ended] {
            let now = Instant::now();
            let mut state = stroke(now);
            state.advance(&sample(2, Started, 70.), now, |_| {});
            let mut steps = Vec::new();
            assert!(!state.advance(&sample(1, Cancelled, 20.), now, |s| steps.push(s)));
            assert!(!state.advance(&sample(2, Moved, 70.), now, |s| steps.push(s)));
            assert!(state.advance(&sample(2, terminal, 70.), now, |s| steps.push(s)));
            assert!(matches!(steps.as_slice(), [Transform2d::Pinch(p)] if p.phase == Cancelled));
        }
    }

    #[test]
    fn palm_rejection_keeps_the_other_finger_bound_and_rebases_before_its_next_move() {
        for (palm, survivor, x) in [(1, 2, 70.), (2, 1, 20.)] {
            let now = Instant::now();
            let mut state = stroke(now);
            state.advance(&sample(2, Started, 70.), now, |_| {});
            let mut steps = Vec::new();
            assert!(!state.advance(&sample(palm, Cancelled, 0.), now, |s| steps.push(s)));
            assert!(!state.advance(&sample(survivor, Moved, x + 5.), now, |s| steps.push(s)));
            assert!(state.advance(&sample(survivor, Ended, x + 5.), now, |s| steps.push(s)));
            let [
                Transform2d::Pinch(cancel),
                Transform2d::Drag {
                    phase: Started,
                    resumed: true,
                    position: from,
                    ..
                },
                Transform2d::Drag {
                    phase: Moved,
                    position: to,
                    ..
                },
                Transform2d::Drag {
                    phase: Ended,
                    resumed: true,
                    ..
                },
            ] = steps.as_slice()
            else {
                panic!("unexpected palm cancellation sequence")
            };
            assert_eq!(cancel.phase, Cancelled);
            assert_eq!((*from, *to), (at(x), at(x + 5.)));
        }
    }

    #[test]
    fn velocity_uses_sample_intervals_and_respects_the_platform_cap() {
        let now = Instant::now();
        let mut state = stroke(now);
        let mut speed = None;
        for step in 1..=4 {
            let phase = if step == 4 { Ended } else { Moved };
            let sample = sample(1, phase, 20. + step as f32 * 16.);
            state.advance(&sample, now + Duration::from_millis(step * 16), |event| {
                if let Transform2d::Drag {
                    phase: Ended,
                    velocity,
                    ..
                } = event
                {
                    speed = Some(velocity);
                }
            });
        }
        assert_eq!(speed, Some(point(800., 0.)));
    }

    #[test]
    fn repeated_release_keeps_fling_direction_until_the_finger_stops() {
        for touch in [false, true] {
            for (delay, expected) in [(16, 1000.), (32, 1000.), (80, 0.)] {
                let now = Instant::now();
                let at = |ms| now + Duration::from_millis(ms);
                let mut state = stroke(now);
                state.touch = touch;
                state.cap = 8000.;
                for i in 1..=3 {
                    let position = 20. + i as f32 * 16.;
                    state.advance(&sample(1, Moved, position), at(i * 16), |_| {});
                }
                state.advance(&sample(1, Moved, 68.), at(52), |_| {});
                let mut release = None;
                assert!(
                    state.advance(&sample(1, Ended, 68.), at(48 + delay), |event| {
                        release = Some(event);
                    })
                );
                let Some(Transform2d::Drag {
                    phase: Ended,
                    velocity,
                    ..
                }) = release
                else {
                    panic!("missing drag release")
                };
                assert!((velocity.x - expected).abs() < 0.01);
                assert_eq!(velocity.y, 0.);
            }
        }
    }
}
