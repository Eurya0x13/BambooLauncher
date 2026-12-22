//! A fixed hit area drives the painted face. Reversals start at the displayed
//! value, including a release while the pointer is still entering the button.
use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

use gpui_kit::{
    App, ElementId, HitboxBehavior, IntoElement, MouseButton, MouseDownEvent, MouseExitEvent,
    MouseMoveEvent, MouseUpEvent, Styled, Window, canvas,
};
#[cfg(target_os = "android")]
use gpui_kit::{ScrollEvent, TouchDragEvent, TouchPhase};

use super::{
    Spring,
    motion::settle_offset,
    spring_progress,
    tokens::{MOTION_FAST, MOTION_NORMAL},
};

#[derive(Clone, Copy, Default)]
pub struct ButtonMotion {
    pub hover: f32,
    pub tint: f32,
    pub depth: f32,
    pub held: bool,
    /// Milliseconds since entry, only while hovered (or touched).
    pub entered: Option<f32>,
}

#[derive(Clone, Copy)]
struct Press {
    started: Instant,
    release: Option<Instant>,
    from: f32,
    touch: bool,
    shape: Option<Spring>,
    duration: Duration,
}

impl Press {
    fn begin(now: Instant, previous: Option<Self>, touch: bool) -> Self {
        Self {
            started: now,
            release: None,
            from: previous.map_or(0., |p| p.value(now)),
            touch,
            shape: None,
            duration: Duration::ZERO,
        }
    }

    fn depth(self, now: Instant) -> f32 {
        if let Some(shape) = self.shape {
            return shape.position(now);
        }

        let fraction =
            now.duration_since(self.started).as_secs_f32() / (MOTION_FAST.as_secs_f32() * 0.6);

        self.from + (1. - self.from) * spring_progress(fraction)
    }

    fn end(&mut self, now: Instant) {
        // Preserve a visible press even when down and up arrive in one frame.
        let minimum = if self.shape.is_some() {
            Duration::from_millis(70)
        } else {
            MOTION_FAST / 3
        };
        let release = now.max(self.started + minimum);
        self.release = Some(self.release.map_or(release, |r| r.min(release)));
    }

    fn value(self, now: Instant) -> f32 {
        if let Some(release) = self.release
            && now >= release
        {
            let elapsed = now.duration_since(release).as_secs_f32();
            if let Some(shape) = self.shape {
                return shape.aim(0., release, self.duration).position(now);
            }

            let progress = elapsed / MOTION_NORMAL.as_secs_f32();
            self.depth(release) * settle_offset(progress.min(1.))
        } else {
            self.depth(now)
        }
    }
}

#[derive(Clone, Copy)]
struct Hover {
    entered: bool,
    start: Instant,
    position: Spring,
    tint: Spring,
}

const TINT: Duration = Duration::from_millis(260);

#[derive(Clone, Copy, Default)]
struct State {
    press: Option<Press>,
    hover: Option<Hover>,
}

impl State {
    fn enter(&mut self, entered: bool, now: Instant, duration: Duration) -> bool {
        if duration.is_zero() || self.hover.is_some_and(|h| h.entered) == entered {
            return false;
        }

        let rest = Spring::rest(0., now);
        let position = self.hover.map_or(rest, |h| h.position);
        let tint = self.hover.map_or(rest, |h| h.tint);

        self.hover = Some(Hover {
            entered,
            start: now,
            position: position.aim(f32::from(entered), now, duration),
            tint: tint.aim(f32::from(entered), now, TINT),
        });
        true
    }

    fn begin(&mut self, now: Instant, touch: bool, duration: Duration) {
        let mut press = Press::begin(now, self.press, touch);
        if !duration.is_zero() {
            let mut track = Spring::rest(press.from, now);
            if let Some(last) = self.press
                && let Some(shape) = last.shape
            {
                track = match last.release {
                    Some(end) if end <= now => shape.aim(0., end, last.duration),
                    _ => shape,
                };
            }
            press.shape = Some(track.aim(1., now, Duration::from_millis(70)));
            press.duration = duration;
        }
        self.press = Some(press);
        self.enter(true, now, duration);
    }

    fn end(&mut self, now: Instant, duration: Duration) -> bool {
        let Some(press) = &mut self.press else {
            return false;
        };
        if press.release.is_some() {
            return false;
        }

        press.end(now);
        if press.touch {
            self.enter(false, now, duration);
        }
        true
    }

    fn sample(&mut self, now: Instant, duration: Duration, reduce: bool) -> (ButtonMotion, bool) {
        let mut motion = ButtonMotion::default();
        let mut moving = false;

        if let Some(press) = self.press {
            let rest = if duration.is_zero() {
                MOTION_NORMAL
            } else {
                duration
            };
            if press.release.is_some_and(|r| now >= r + rest) {
                self.press = None;
            } else {
                motion.held = press.release.is_none();
                motion.depth = if reduce {
                    f32::from(motion.held)
                } else {
                    press.value(now)
                };
                moving = press.release.is_some() || motion.depth < 1.;
            }
        }

        if let Some(hover) = self.hover {
            motion.tint = hover.tint.position(now);
            let elapsed = now.duration_since(hover.start);
            if !hover.entered && elapsed >= duration.max(TINT) {
                self.hover = None;
            } else if reduce {
                motion.hover = f32::from(hover.entered);
                motion.tint = motion.hover;
            } else {
                motion.hover = hover.position.position(now);
                motion.entered = hover.entered.then_some(elapsed.as_secs_f32() * 1000.);
                moving |= elapsed < duration.max(TINT);
            }
        }

        (motion, moving && !reduce)
    }
}

/// For controls sharing one shadow or background, observe their common bounds
/// without adding another button, taking focus, or consuming input events.
pub fn motion_zone(
    id: &'static str,
    millis: u64,
    window: &mut Window,
    cx: &mut App,
) -> (ButtonMotion, impl IntoElement + use<>) {
    feedback(
        id.into(),
        Duration::from_millis(millis),
        cx.reduce_motion(),
        window,
        cx,
    )
}

pub(super) fn feedback(
    id: ElementId,
    duration: Duration,
    reduce: bool,
    window: &mut Window,
    cx: &mut App,
) -> (ButtonMotion, impl IntoElement + use<>) {
    let state = window.with_element_namespace(id, |window| {
        window.use_keyed_state("press-motion", cx, |_, _| {
            Rc::new(Cell::new(State::default()))
        })
    });
    let state = state.read(cx).clone();
    let mut current = state.get();
    if !window.is_window_active() {
        current = State::default();
    }

    let (motion, moving) = current.sample(Instant::now(), duration, reduce);
    state.set(current);
    if moving {
        window.request_animation_frame();
    }

    let observer = canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |_, hitbox, window, _| {
            let view = window.current_view();
            if !duration.is_zero() {
                let over = state.clone();
                let hit = hitbox.clone();
                window.on_mouse_event(move |_: &MouseMoveEvent, phase, window, cx| {
                    if phase.capture() && !window.last_input_was_touch() {
                        let mut current = over.get();
                        if current.enter(hit.is_hovered(window), Instant::now(), duration) {
                            over.set(current);
                            cx.notify(view);
                        }
                    }
                });
                let exit = state.clone();
                window.on_mouse_event(move |_: &MouseExitEvent, phase, _, cx| {
                    let mut current = exit.get();
                    if phase.capture() && current.enter(false, Instant::now(), duration) {
                        exit.set(current);
                        cx.notify(view);
                    }
                });
            }

            let down = state.clone();
            let hit = hitbox.clone();
            window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
                if phase.capture()
                    && e.button == MouseButton::Left
                    && hit.is_hovered(window)
                    && !window.last_input_was_touch()
                {
                    let mut current = down.get();
                    current.begin(Instant::now(), false, duration);
                    down.set(current);
                    cx.notify(view);
                }
            });

            let up = state.clone();
            window.on_mouse_event(move |e: &MouseUpEvent, phase, _, cx| {
                if phase.capture() && e.button == MouseButton::Left {
                    let mut current = up.get();
                    if current.end(Instant::now(), duration) {
                        up.set(current);
                        cx.notify(view);
                    }
                }
            });

            #[cfg(target_os = "android")]
            {
                let start = state.clone();
                window.on_mouse_event(move |e: &TouchDragEvent, phase, window, cx| {
                    if !phase.capture()
                        || e.phase != TouchPhase::Started
                        || !hitbox.is_hovered(window)
                    {
                        return;
                    }

                    // Observe without claiming the scroll, tap or long press.
                    let Some(release) = crate::touch::until_up() else {
                        return;
                    };
                    let at = Instant::now();
                    let mut current = start.get();
                    current.begin(at, true, duration);
                    start.set(current);
                    cx.notify(view);

                    let active = start.clone();
                    cx.spawn(async move |cx| {
                        if let Ok(end) = release.recv().await {
                            let mut current = active.get();
                            if current.press.is_some_and(|p| p.started == at)
                                && current.end(end, duration)
                            {
                                active.set(current);
                                cx.update(|cx| cx.notify(view));
                            }
                        }
                    })
                    .detach();
                });
                window.on_mouse_event(move |_: &ScrollEvent, phase, _, cx| {
                    let mut current = state.get();
                    if phase.capture() && current.end(Instant::now(), duration) {
                        state.set(current);
                        cx.notify(view);
                    }
                });
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full();

    (motion, observer)
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_brief_hover_does_not_jump_to_the_end_on_exit_or_reentry() {
        let mut state = State::default();
        let duration = Duration::from_millis(540);
        let start = Instant::now();
        let exit = start + Duration::from_millis(26);
        let back = exit + Duration::from_millis(35);
        assert!(state.enter(true, start, duration));
        assert!(!state.enter(true, exit, duration));

        let value = state.sample(exit, duration, false).0.hover;
        assert!(value > 0. && value < 0.5);
        state.enter(false, exit, duration);
        assert_eq!(value, state.sample(exit, duration, false).0.hover);
        let returning = state.sample(back, duration, false).0.hover;
        // Coasts briefly before reversing, without a velocity discontinuity.
        assert!(returning > value && returning < 0.25);
        state.enter(true, back, duration);
        assert_eq!(returning, state.sample(back, duration, false).0.hover);

        let (still, moving) = state.sample(back + duration, duration, false);
        assert!(!moving);
        assert_eq!(still.hover, 1.);
    }

    #[test]
    fn long_hold_only_relaxes_when_the_contact_ends() {
        let mut state = State::default();
        let duration = Duration::from_millis(400);
        let now = Instant::now();
        let end = now + Duration::from_secs(5);
        state.begin(now, true, duration);

        let (held, moving) = state.sample(end, duration, false);
        assert!(held.held);
        assert_eq!(held.depth, 1.);
        assert_eq!(held.hover, 1.);
        assert!(!moving);
        assert!(state.end(end, duration));
        assert!(!state.end(end, duration));

        let (idle, moving) = state.sample(end + duration, duration, false);
        assert_eq!(idle.depth, 0.);
        assert_eq!(idle.hover, 0.);
        assert!(!moving);
    }

    #[test]
    fn quick_tap_and_cancelled_touch_settle_without_another_event() {
        let now = Instant::now();
        let mut tap = Press::begin(now, None, false);
        tap.end(now);
        assert!(tap.value(now + MOTION_FAST / 3) > 0.8);
        let mut touch = Press::begin(now, None, true);
        assert_eq!(touch.value(now + MOTION_FAST), 1.);
        touch.end(now + MOTION_FAST);

        for p in [tap, touch] {
            assert_eq!(p.value(now + MOTION_FAST + MOTION_NORMAL), 0.);
        }
    }

    #[test]
    fn holding_and_repressing_keep_the_current_depth() {
        let start = Instant::now();
        let mut p = Press::begin(start, None, false);
        let up = start + MOTION_NORMAL * 3;

        assert_eq!(p.value(up), 1.);
        p.end(up);
        let rebound = up + MOTION_NORMAL * 3 / 4;
        assert!(p.value(rebound) < 0.);
        assert_eq!(
            Press::begin(rebound, Some(p), false).value(rebound),
            p.value(rebound)
        );
        let next = up + MOTION_NORMAL / 6;
        assert_eq!(
            Press::begin(next, Some(p), false).value(next),
            p.value(next)
        );
    }
}
