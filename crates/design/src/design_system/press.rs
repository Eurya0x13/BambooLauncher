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
    /// Geometry is separate from the surface tint. A released icon can overshoot
    /// without overshooting the background or resizing its hit target.
    pub icon_depth: f32,
    pub icon_hover: f32,
    /// Milliseconds since entry, only while hovered (or touched).
    pub entered: Option<f32>,
}

impl ButtonMotion {
    pub fn icon_scale(self) -> f32 {
        let compression = if cfg!(target_os = "android") {
            0.14
        } else {
            0.22
        };
        1. - compression * self.icon_depth
    }
}

const PRESS_IN: Duration = Duration::from_millis(70);
const REBOUND: Duration = Duration::from_millis(280);

#[derive(Clone, Copy)]
struct Press {
    started: Instant,
    release: Option<Instant>,
    from: f32,
    icon_from: f32,
    cancelled: bool,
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
            icon_from: previous.map_or(0., |p| p.icon_value(now)),
            cancelled: false,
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
            PRESS_IN
        } else {
            MOTION_FAST / 3
        };
        let release = now.max(self.started + minimum);
        self.release = Some(self.release.map_or(release, |r| r.min(release)));
    }

    fn icon_value(self, now: Instant) -> f32 {
        if self.cancelled {
            return self.value(now);
        }

        if let Some(release) = self.release
            && now >= release
        {
            let duration = self.duration.min(REBOUND);
            if duration.is_zero() {
                return self.value(now);
            }

            let t = (now.duration_since(release).as_secs_f32() / duration.as_secs_f32()).min(1.);
            let pulse = 4. * t * (1. - t);
            return settle_offset(t) - 0.25 * pulse * pulse;
        }

        let t = now.duration_since(self.started).as_secs_f32() / PRESS_IN.as_secs_f32();
        self.icon_from + (1. - self.icon_from) * spring_progress(t)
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

    // A drag off the face, a new occluding menu or a lost mouse-up cancels the
    // press immediately. Returning the pointer must not replay a successful release.
    fn pointer(&mut self, inside: bool, down: bool, now: Instant, duration: Duration) -> bool {
        let mut changed = self.enter(inside, now, duration);
        if !cfg!(target_os = "android")
            && (!inside || !down)
            && let Some(press) = &mut self.press
            && !press.touch
            && press.release.is_none()
        {
            press.shape = Some(Spring::rest(press.icon_value(now), now));
            press.release = Some(now);
            press.duration = MOTION_FAST;
            press.cancelled = true;
            changed = true;
        }
        changed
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
            press.shape = Some(track.aim(1., now, PRESS_IN));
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
            let rest = if press.duration.is_zero() {
                MOTION_NORMAL
            } else {
                press.duration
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
                if !reduce && !cfg!(target_os = "android") {
                    motion.icon_depth = press.icon_value(now);
                }
                moving = press.release.is_some()
                    || motion.depth < 1.
                    || (!cfg!(target_os = "android") && motion.icon_depth < 1.);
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

        if cfg!(target_os = "android") {
            motion.icon_depth = motion.depth;
            motion.icon_hover = motion.hover;
        } else if !reduce {
            motion.icon_hover = motion.hover;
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
                // GPUI recomputes the hit test before paint even when the mouse
                // hasn't moved. Retire stale hover after a route or overlay change.
                if !cfg!(target_os = "android")
                    && state.get().hover.is_some_and(|hover| hover.entered)
                    && !hitbox.is_hovered(window)
                {
                    let mut current = state.get();
                    current.pointer(false, false, Instant::now(), duration);
                    state.set(current);
                    window.request_animation_frame();
                }

                let over = state.clone();
                let hit = hitbox.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                    if phase.capture() && !window.last_input_was_touch() {
                        let mut current = over.get();
                        let inside = hit.is_hovered(window);
                        if current.press.is_none()
                            && current.hover.is_some_and(|h| h.entered) == inside
                        {
                            return;
                        }

                        let down = event.pressed_button == Some(MouseButton::Left);
                        if current.pointer(inside, down, Instant::now(), duration) {
                            over.set(current);
                            cx.notify(view);
                        }
                    }
                });
                let exit = state.clone();
                window.on_mouse_event(move |_: &MouseExitEvent, phase, _, cx| {
                    let mut current = exit.get();
                    if phase.capture() && current.pointer(false, false, Instant::now(), duration) {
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
            let hit = hitbox.clone();
            window.on_mouse_event(move |e: &MouseUpEvent, phase, window, cx| {
                if phase.capture() && e.button == MouseButton::Left {
                    let mut current = up.get();
                    if current.press.is_none_or(|press| press.release.is_some()) {
                        return;
                    }

                    let now = Instant::now();
                    let changed = if !cfg!(target_os = "android") && !hit.is_hovered(window) {
                        current.pointer(false, false, now, duration)
                    } else {
                        current.end(now, duration)
                    };
                    if changed {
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

    #[cfg(not(target_os = "android"))]
    #[test]
    fn desktop_icon_holds_and_rebounds_once_even_for_a_quick_click() {
        let start = Instant::now();
        let duration = Duration::from_millis(550);
        for hold in [Duration::ZERO, Duration::from_secs(2)] {
            let mut state = State::default();
            state.begin(start, false, duration);
            let up = start + hold;
            if !hold.is_zero() {
                let (motion, moving) = state.sample(up, duration, false);
                assert!(!moving);
                assert!(motion.held);
                assert!(motion.icon_scale() < 0.8);
            }
            assert!(state.end(up, duration));

            let release = start + hold.max(PRESS_IN);
            let down = state.sample(release, duration, false).0;
            assert!(down.icon_scale() < 0.8);
            let peak = release + REBOUND / 2;
            let spring = state.sample(peak, duration, false).0;
            assert!((1.04..1.09).contains(&spring.icon_scale()));
            assert!(spring.depth >= 0.);

            let mut repeated = state;
            repeated.begin(peak, false, duration);
            let next = repeated.sample(peak, duration, false).0;
            assert!((next.icon_scale() - spring.icon_scale()).abs() < 1e-5);
            let (idle, moving) = state.sample(release + duration, duration, false);
            assert!(!moving);
            assert_eq!(idle.icon_scale(), 1.);
            assert_eq!(idle.icon_hover, 1.);
        }
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn leaving_or_losing_the_button_cancels_without_rebound() {
        let start = Instant::now();
        let duration = Duration::from_millis(550);
        for (inside, down) in [(false, true), (false, false), (true, false)] {
            let mut state = State::default();
            state.begin(start, false, duration);
            let cancel = start + PRESS_IN / 2;
            let before = state.sample(cancel, duration, false).0;
            assert!(state.pointer(inside, down, cancel, duration));
            let after = state.sample(cancel, duration, false).0;
            assert_eq!(before.icon_scale(), after.icon_scale());
            assert!(!after.held);
            assert!(!state.end(cancel, duration));
            let halfway = state.sample(cancel + MOTION_FAST / 2, duration, false).0;
            assert!((after.icon_scale()..=1.).contains(&halfway.icon_scale()));

            let (idle, moving) = state.sample(cancel + duration, duration, false);
            assert!(!moving);
            assert_eq!(idle.icon_scale(), 1.);
            assert_eq!(idle.icon_hover, f32::from(inside));
        }
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn reduced_motion_preserves_color_but_never_moves_the_icon() {
        let start = Instant::now();
        let duration = Duration::from_millis(550);
        let mut state = State::default();
        state.begin(start, false, duration);
        for held in [true, false] {
            let (motion, moving) = state.sample(start + duration, duration, true);
            assert!(!moving);
            assert_eq!(motion.held, held);
            assert_eq!(motion.tint, 1.);
            assert_eq!(motion.depth, f32::from(held));
            assert_eq!(motion.icon_scale(), 1.);
            assert_eq!(motion.icon_hover, 0.);
            if held {
                state.end(start + duration, duration);
            }
        }
    }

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
