//! A fixed hit area drives the painted face. Reversals start at the displayed
//! value, including a release while the pointer is still entering the button.
mod action;
mod keyboard;
pub(super) use action::{FixedAction, FixedButton};

use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

use gpui_kit::{
    App, Bounds, Div, ElementId, HitboxBehavior, IntoElement, MouseButton, MouseDownEvent,
    MouseExitEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, ScrollEvent, Styled, Window,
    canvas, point, px,
};
#[cfg(target_os = "android")]
use gpui_kit::{TouchDragEvent, TouchPhase};

use super::{
    FollowSpring, Spring,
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
    pub touch: bool,
    /// Geometry is separate from the surface tint. A released icon can overshoot
    /// without overshooting the background or resizing its hit target.
    pub icon_depth: f32,
    pub icon_hover: f32,
    /// Signed fractions of the permitted face travel, independent of hit testing.
    pub follow: [f32; 2],
    pub(crate) lift: f32,
    pub(crate) face_size: [f32; 2],
    pub(super) contact: Option<PressContact>,
    /// Milliseconds since entry, only while hovered (or touched).
    pub entered: Option<f32>,
}

/// Timing for the tab state layer, independent of the moving button face.
#[derive(Clone, Copy)]
pub(super) struct PressContact {
    pub elapsed: Duration,
    pub release: Option<Duration>,
    pub reduced: bool,
    pub from: f32,
}

/// The painted surface may move and grow. Input and keyboard focus stay in layout space.
#[derive(Clone, Copy)]
pub struct ButtonFace {
    pub offset: Point<Pixels>,
    pub outset: Point<Pixels>,
    pub scale: f32,
}

impl ButtonFace {
    pub fn place(self, surface: Div, stroke: Pixels) -> Div {
        let x = -self.outset.x - stroke;
        let y = -self.outset.y - stroke;
        surface
            .absolute()
            .left(x + self.offset.x)
            .right(x - self.offset.x)
            .top(y + self.offset.y)
            .bottom(y - self.offset.y)
    }
}

impl ButtonMotion {
    pub(super) fn button_face(self, unit: f32) -> ButtonFace {
        self.transform(unit, 4., 6.)
    }

    /// MochiButtonDefaults.heroBehavior. A split action measures its joined outline once.
    pub fn hero_face(self, unit: f32) -> ButtonFace {
        self.transform(unit, 5., 8.)
    }

    // ButtonCore.rectIn expands along the direction of travel, after the uniform scale.
    fn transform(self, unit: f32, follow: f32, max_grow: f32) -> ButtonFace {
        let [width, height] = self.face_size;
        let growth = (0.08_f32).min(max_grow * 2. * unit / width.max(1.)) * self.lift;
        let [dx, dy] = self.follow.map(|v| px(v * follow * unit));
        let expand =
            |size, shift: Pixels| px(size * growth * 0.5) + shift.abs() * (0.3 * (1. + growth));
        ButtonFace {
            offset: point(dx, dy),
            outset: point(expand(width, dx), expand(height, dy)),
            scale: 1. + growth,
        }
    }

    pub fn icon_scale(self) -> f32 {
        let compression = if self.touch { 0.14 } else { 0.22 };
        1. - compression * self.icon_depth
    }
}

// Copyright 2026 mochi-compose contributors (Apache-2.0).
// Adapted ButtonCore.kt and MochiPressRhythm.kt to GPUI's fixed hitboxes. The
// shared spring returns the painted surface to rest without delaying activation.
const PRESS_IN: Duration = Duration::from_millis(90);
const FOLLOW: Duration = Duration::from_millis(300);
const REBOUND: Duration = Duration::from_millis(280);

#[derive(Clone, Copy)]
struct Press {
    started: Instant,
    row_delay: Duration,
    origin: Option<Point<Pixels>>,
    indicating: bool,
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
            row_delay: ROW_DELAY,
            origin: None,
            indicating: true,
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
    key: Option<gpui_kit::KeyboardButton>,
    press: Option<Press>,
    hover: Option<Hover>,
    follow: Option<Face>,
    grouped: bool,
}

// ButtonCore.kt uses two separate spring responses for scale and pointer follow.
#[derive(Clone, Copy)]
struct Face {
    axes: [FollowSpring; 2],
    lift: FollowSpring,
    target: [f32; 2],
    size: [f32; 2],
    last: Option<Instant>,
}

impl Face {
    fn advance(&mut self, now: Instant, held: bool, motion: &mut ButtonMotion) -> bool {
        // An idle held button sleeps between invalidations. A new pointer
        // destination or release starts at the event time, never the idle interval.
        let elapsed = now.saturating_duration_since(self.last.unwrap_or(now));
        if !held && elapsed >= FOLLOW {
            return false;
        }
        let dt = elapsed.as_secs_f32();
        let goal = f32::from(held);
        let lift = self.lift.step(goal, dt, 0.26, 0.6);
        let offset = std::array::from_fn(|i| self.axes[i].step(self.target[i], dt, 0.3, 0.7));
        let moving = !self.lift.settled(goal, 0.5)
            || self
                .axes
                .iter()
                .zip(self.target)
                .any(|(axis, t)| !axis.settled(t, 1.));
        self.last = moving.then_some(now);
        if moving || held {
            motion.face_size = self.size;
            motion.lift = lift;
            motion.follow = offset;
        }
        moving
    }
}

// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// MochiListRow and MochiMotionTokens. A scroll can claim a touch before
// the highlight appears. A confirmed tap always starts a full release fade.
pub(super) const ROW_DELAY: Duration = Duration::from_millis(70);
const ROW_RELEASE: Duration = Duration::from_millis(350);
const ROW_CANCEL: Duration = Duration::from_millis(120);

impl Press {
    fn row_value(self, now: Instant, reduce: bool) -> (f32, bool) {
        let lit = self.started + self.row_delay;
        let Some(release) = self.release else {
            return (f32::from(now >= lit), now < lit);
        };
        if reduce || (self.cancelled && release < lit) {
            return (0., false);
        }
        let fade = if self.cancelled {
            ROW_CANCEL
        } else {
            ROW_RELEASE
        };
        let elapsed = now.saturating_duration_since(release);
        if elapsed >= fade {
            return (0., false);
        }
        let t = elapsed.as_secs_f32() / fade.as_secs_f32();
        (1. - super::motion::fade_easing(t, 0.2), true)
    }
}

impl State {
    fn mouse_held(self) -> bool {
        self.key.is_none()
            && self
                .press
                .is_some_and(|press| !press.touch && press.release.is_none())
    }

    fn cancel_row(&mut self, now: Instant) -> bool {
        if self.grouped
            && self.key.is_none()
            && let Some(press) = &mut self.press
            && press.release.is_none()
        {
            press.cancelled = true;
            press.release = Some(now);
            return true;
        }
        false
    }

    fn track(&mut self, bounds: Bounds<Pixels>, point: Point<Pixels>, now: Instant) -> bool {
        if self.press.is_none_or(|p| p.release.is_some()) {
            return false;
        }
        let delta = point - bounds.center();
        let axis = |distance: Pixels, span: Pixels| {
            (f32::from(distance) / (f32::from(span) * 0.5).max(1.)).tanh()
        };
        let target = [
            axis(delta.x, bounds.size.width),
            axis(delta.y, bounds.size.height),
        ];
        let face = self.follow.get_or_insert_with(|| Face {
            axes: [FollowSpring::rest(0.); 2],
            lift: FollowSpring::rest(0.),
            size: [f32::from(bounds.size.width), f32::from(bounds.size.height)],
            last: Some(now),
            target: [0.; 2],
        });
        let changed = face.target != target;
        if changed {
            face.last.get_or_insert(now);
        }
        face.target = target;
        changed
    }

    fn recenter(&mut self, now: Instant) {
        if let Some(face) = &mut self.follow {
            face.last.get_or_insert(now);
            face.target = [0.; 2];
        }
    }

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

    // ButtonCore keeps following the original pointer outside the face. A drag can
    // return before release. Rows still yield their highlight as soon as they leave.
    fn move_mouse(&mut self, inside: bool, down: bool, now: Instant, duration: Duration) -> bool {
        if down && self.mouse_held() && !self.grouped {
            // Retire the local indication without dropping the held button.
            return !inside
                && self
                    .press
                    .as_mut()
                    .is_some_and(|p| std::mem::take(&mut p.indicating));
        }

        self.pointer(inside && (!down || self.mouse_held()), down, now, duration)
    }

    // A lost button, obscured control, window exit or rejected release is a
    // cancellation. Returning the pointer must not replay a successful release.
    fn pointer(&mut self, inside: bool, down: bool, now: Instant, duration: Duration) -> bool {
        if self.key.is_some() {
            return self.enter(inside && !down, now, duration);
        }
        if self.grouped {
            return (!inside || !down)
                && self.press.is_some_and(|p| !p.touch)
                && self.cancel_row(now);
        }
        let mut changed = self.enter(inside, now, duration);
        if (!inside || !down)
            && let Some(press) = &mut self.press
            && !press.touch
            && press.release.is_none()
        {
            press.shape = Some(Spring::rest(press.icon_value(now), now));
            press.release = Some(now);
            press.duration = MOTION_FAST;
            press.cancelled = true;
            self.recenter(now);
            changed = true;
        }
        changed
    }

    fn begin(&mut self, now: Instant, touch: bool, duration: Duration) {
        self.key = None;
        if self.grouped {
            self.press = Some(Press::begin(now, None, touch));
            return;
        }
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

        if self.grouped {
            press.release = Some(now);
            return true;
        }
        press.end(now);
        if press.touch {
            self.enter(false, now, duration);
        }
        self.recenter(now);
        true
    }

    #[cfg(any(test, target_os = "android"))]
    fn finish_touch(&mut self, now: Instant, duration: Duration, cancelled: bool) -> bool {
        let Some(press) = &mut self.press else {
            return false;
        };
        if !press.touch || press.release.is_some() {
            return false;
        }
        if !cancelled {
            return self.end(now, duration);
        }
        if self.grouped {
            return self.cancel_row(now);
        }
        // A system cancellation has no tap pulse or successful-release rebound.
        press.shape = Some(Spring::rest(press.value(now), now));
        press.release = Some(now);
        press.duration = MOTION_FAST;
        press.cancelled = true;
        self.enter(false, now, duration);
        self.recenter(now);
        true
    }

    fn sample(&mut self, now: Instant, duration: Duration, reduce: bool) -> (ButtonMotion, bool) {
        let mut motion = ButtonMotion::default();
        let mut moving = false;
        if self.grouped {
            if let Some(press) = self.press {
                let (amount, pending) = press.row_value(now, reduce);
                motion.depth = amount;
                motion.held = press.release.is_none();
                if !pending && !motion.held {
                    self.press = None;
                }
                moving = pending;
            }
            return (motion, moving);
        }

        if reduce {
            self.follow = None;
        } else if let Some(face) = &mut self.follow {
            let held = self
                .press
                .is_some_and(|p| p.release.is_none_or(|r| now < r));
            moving = face.advance(now, held, &mut motion);
            if !moving && !held {
                self.follow = None;
            }
        }

        if let Some(press) = self.press {
            let rest = if press.duration.is_zero() {
                MOTION_NORMAL
            } else {
                press.duration
            };
            if press.release.is_some_and(|r| now >= r + rest) {
                self.press = None;
            } else {
                motion.touch = press.touch;
                motion.held = press.release.is_none();
                if press.indicating && !press.cancelled {
                    motion.contact = Some(PressContact {
                        elapsed: now.saturating_duration_since(press.started),
                        release: press
                            .release
                            .map(|r| r.saturating_duration_since(press.started)),
                        reduced: reduce,
                        from: press.from,
                    });
                }
                motion.depth = if reduce {
                    f32::from(motion.held)
                } else {
                    press.value(now)
                };
                if !reduce && !press.touch {
                    motion.icon_depth = press.icon_value(now);
                }
                moving |= press.release.is_some()
                    || motion.depth < 1.
                    || (!press.touch && motion.icon_depth < 1.);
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

        if motion.touch && !reduce {
            motion.icon_depth = motion.depth;
            motion.icon_hover = motion.hover;
        } else if !reduce {
            motion.icon_hover = motion.hover;
        }
        (motion, moving && !reduce)
    }
}

pub(super) fn feedback(
    id: ElementId,
    duration: Duration,
    reduce: bool,
    window: &mut Window,
    cx: &mut App,
) -> (ButtonMotion, impl IntoElement + use<>) {
    button_feedback(id, duration, reduce, false, false, None, window, cx)
}

pub(super) fn button_feedback(
    id: ElementId,
    duration: Duration,
    reduce: bool,
    follow: bool,
    grouped: bool,
    fixed: Option<FixedAction>,
    window: &mut Window,
    cx: &mut App,
) -> (ButtonMotion, impl IntoElement + use<>) {
    let (motion, element, _) = input_feedback(
        id, duration, reduce, follow, grouped, fixed, false, window, cx,
    );
    (motion, element)
}

pub(super) fn input_feedback(
    id: ElementId,
    duration: Duration,
    reduce: bool,
    follow: bool,
    grouped: bool,
    fixed: Option<FixedAction>,
    focused: bool,
    window: &mut Window,
    cx: &mut App,
) -> (
    ButtonMotion,
    impl IntoElement + use<>,
    Option<keyboard::Keyboard>,
) {
    let state = window.with_element_namespace(id, |window| {
        window.use_keyed_state("press-motion", cx, |_, _| {
            Rc::new(Cell::new(State::default()))
        })
    });
    let state = state.read(cx).clone();
    let mut current = state.get();
    if !window.is_window_active() || current.grouped != grouped {
        current = State {
            grouped,
            ..State::default()
        };
    }

    let now = Instant::now();
    if !focused {
        current.blur(now, duration);
    }
    let keys = focused.then(|| keyboard::Keyboard {
        state: state.clone(),
        bounds: Rc::default(),
        follow,
        duration,
    });
    let key_bounds = keys.as_ref().map(|keys| keys.bounds.clone());
    let (motion, moving) = current.sample(now, duration, reduce);
    state.set(current);
    if moving {
        window.request_animation_frame();
    }

    let observer = canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |bounds, hitbox, window, _| {
            let view = window.current_view();
            if let Some(area) = key_bounds {
                area.set(bounds);
            }
            if let Some(action) = fixed {
                action.observe(state.clone(), hitbox.clone(), duration, window);
            }
            if !duration.is_zero() {
                // GPUI recomputes the hit test before paint even when the mouse
                // hasn't moved. Retire stale hover after a route or overlay change.
                if !window.last_input_was_touch()
                    && state.get().hover.is_some_and(|hover| hover.entered)
                    && !hitbox.is_hovered(window)
                    && (!state.get().mouse_held() || bounds.contains(&window.mouse_position()))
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

                        let down = event.pressed_button == Some(MouseButton::Left)
                            && !cx.has_active_drag()
                            && window.captured_hitbox().is_none()
                            && (inside || !bounds.contains(&event.position));
                        let now = Instant::now();
                        let changed = current.move_mouse(inside, down, now, duration);
                        let tracked = follow && down && current.track(bounds, event.position, now);
                        if changed || tracked {
                            over.set(current);
                            cx.notify(view);
                        }
                    }
                });
                let exit = state.clone();
                window.on_mouse_event(move |event: &MouseExitEvent, phase, _, cx| {
                    let mut current = exit.get();
                    if phase.capture()
                        && (!current.mouse_held() || super::motion::lost_mouse_press(event))
                        && current.pointer(false, false, Instant::now(), duration)
                    {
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
                    let now = Instant::now();
                    current.begin(now, false, duration);
                    if follow {
                        current.track(bounds, e.position, now);
                    }
                    down.set(current);
                    cx.notify(view);
                }
            });

            let up = state.clone();
            let hit = hitbox.clone();
            window.on_mouse_event(move |e: &MouseUpEvent, phase, window, cx| {
                if phase.capture() && e.button == MouseButton::Left {
                    let mut current = up.get();
                    if current.key.is_some()
                        || current.press.is_none_or(|press| press.release.is_some())
                    {
                        return;
                    }

                    let now = Instant::now();
                    let changed = if !window.last_input_was_touch() && !hit.is_hovered(window) {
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

            if grouped {
                let scroll = state.clone();
                window.on_mouse_event(move |_: &ScrollEvent, phase, _, cx| {
                    let mut current = scroll.get();
                    if phase.capture() && current.cancel_row(Instant::now()) {
                        scroll.set(current);
                        cx.notify(view);
                    }
                });
            }

            #[cfg(target_os = "android")]
            {
                let start = state.clone();
                window.on_mouse_event(move |e: &TouchDragEvent, phase, window, cx| {
                    // GPUI can cancel a claimed control before raw finger-up.
                    // Retire icons and other stationary faces as well as followers.
                    if phase.capture()
                        && (e.phase == TouchPhase::Cancelled
                            || (grouped
                                && e.phase == TouchPhase::Moved
                                && !bounds.contains(&e.position)))
                    {
                        let mut current = start.get();
                        if current.finish_touch(Instant::now(), duration, true) {
                            start.set(current);
                            cx.notify(view);
                        }
                        return;
                    }
                    if phase.capture() && follow && e.phase != TouchPhase::Started {
                        let mut current = start.get();
                        if current
                            .press
                            .is_some_and(|p| p.touch && p.release.is_none())
                        {
                            let now = Instant::now();
                            let changed = if e.phase == TouchPhase::Ended {
                                current.finish_touch(now, duration, false)
                            } else {
                                current.track(bounds, e.position, now)
                            };
                            if changed {
                                start.set(current);
                                cx.notify(view);
                            }
                        }
                        return;
                    }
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
                    if grouped && let Some(press) = &mut current.press {
                        press.row_delay = super::gesture_tuning(window).tap_timeout;
                    }
                    if follow {
                        current.track(bounds, e.start_position, at);
                    }
                    start.set(current);
                    cx.notify(view);

                    let active = start.clone();
                    cx.spawn(async move |cx| {
                        if let Ok((end, phase)) = release.recv().await {
                            let mut current = active.get();
                            if current.press.is_some_and(|p| p.started == at)
                                && current.finish_touch(
                                    end,
                                    duration,
                                    phase == TouchPhase::Cancelled,
                                )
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
                    if phase.capture() && current.finish_touch(Instant::now(), duration, true) {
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

    (motion, observer, keys)
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hero_uses_the_joined_width_and_shares_the_regular_button_transform() {
        for unit in [0.88, 1., 1.25] {
            let motion = ButtonMotion {
                face_size: [214. * unit, 54. * unit],
                lift: 1.,
                follow: [0.5, -0.25],
                ..Default::default()
            };
            let regular = motion.button_face(unit);
            let hero = motion.hero_face(unit);
            assert!((regular.scale - (1. + 12. / 214.)).abs() < 0.0001);
            assert!((hero.scale - (1. + 16. / 214.)).abs() < 0.0001);
            assert_eq!(hero.offset, point(px(2.5 * unit), px(-1.25 * unit)));
            let expected = unit * (8. + 0.3 * 2.5 * hero.scale);
            assert!((f32::from(hero.outset.x) - expected).abs() < 0.0001);

            let resting = ButtonMotion::default().hero_face(unit);
            assert_eq!(resting.outset, point(px(0.), px(0.)));
            assert_eq!(resting.offset, resting.outset);
            assert_eq!(resting.scale, 1.);
        }
    }

    #[test]
    fn indication_stops_on_drag_out_or_cancel() {
        let start = Instant::now();
        let mid = start + PRESS_IN;
        for touch in [false, true] {
            let mut state = State::default();
            state.begin(start, touch, MOTION_FAST);
            let contact = state.sample(mid, MOTION_FAST, false).0.contact.unwrap();
            assert_eq!(contact.elapsed, PRESS_IN);
            assert!(contact.release.is_none());
            if touch {
                assert!(state.finish_touch(mid, MOTION_FAST, true));
            } else {
                assert!(state.move_mouse(false, true, mid, MOTION_FAST));
                assert!(state.mouse_held());
                assert!(!state.move_mouse(true, true, mid, MOTION_FAST));
            }
            assert!(state.sample(mid, MOTION_FAST, false).0.contact.is_none());
        }
    }

    #[test]
    fn late_touch_terminal_events_do_not_retire_a_new_mouse_press() {
        let now = Instant::now();
        for grouped in [true, false] {
            let mut state = State {
                grouped,
                ..State::default()
            };
            state.begin(now, false, MOTION_FAST);
            assert!(!state.finish_touch(now, MOTION_FAST, true));
            assert!(!state.finish_touch(now, MOTION_FAST, false));
            assert!(state.end(now, MOTION_FAST));
        }
    }

    #[test]
    fn system_cancel_has_no_late_release_pulse() {
        let now = Instant::now();
        for grouped in [true, false] {
            let mut state = State {
                grouped,
                ..State::default()
            };
            state.begin(now, true, MOTION_FAST);
            assert!(state.finish_touch(now, MOTION_FAST, true));
            assert!(!state.finish_touch(now + ROW_DELAY, MOTION_FAST, false));
            assert_eq!(
                state.sample(now + ROW_DELAY, MOTION_FAST, false).0.depth,
                0.
            );
        }
    }

    #[test]
    fn grouped_row_waits_for_scroll_then_shows_a_confirmed_short_tap() {
        let start = Instant::now();
        let mut state = State {
            grouped: true,
            ..State::default()
        };
        let sample = |state: &mut State, ms| {
            state.sample(start + Duration::from_millis(ms), MOTION_FAST, false)
        };
        state.begin(start, true, MOTION_FAST);
        assert_eq!(sample(&mut state, 19).0.depth, 0.);
        assert!(state.end(start + Duration::from_millis(20), MOTION_FAST));
        assert_eq!(sample(&mut state, 20).0.depth, 1.);
        let middle = sample(&mut state, 195).0.depth;
        assert!((middle - 0.2244).abs() < 0.001);
        assert_eq!(sample(&mut state, 370).0.depth, 0.);
        assert!(state.press.is_none());
    }

    #[test]
    fn grouped_row_scroll_never_flashes_or_replays_a_tap() {
        let start = Instant::now();
        for touch in [false, true] {
            for elapsed in [ROW_DELAY / 2, ROW_DELAY, ROW_DELAY * 2] {
                let mut state = State {
                    grouped: true,
                    ..State::default()
                };
                state.begin(start, touch, MOTION_FAST);
                let stop = start + elapsed;
                let lit = f32::from(elapsed >= ROW_DELAY);
                assert_eq!(state.sample(stop, MOTION_FAST, false).0.depth, lit);
                assert!(state.cancel_row(stop));
                assert!(!state.end(stop, MOTION_FAST));
                assert_eq!(state.sample(stop, MOTION_FAST, false).0.depth, lit);
                assert_eq!(
                    state.sample(stop + ROW_CANCEL, MOTION_FAST, false).0.depth,
                    0.
                );
                assert!(state.press.is_none());
            }
        }
    }

    #[test]
    fn grouped_row_reduced_motion_retains_the_press_without_a_fade() {
        let now = Instant::now();
        let mut state = State {
            grouped: true,
            ..State::default()
        };
        state.begin(now, false, MOTION_FAST);
        let (before, waiting) = state.sample(now, MOTION_FAST, true);
        assert!(waiting);
        assert_eq!(before.depth, 0.);
        let now = now + ROW_DELAY;
        assert_eq!(state.sample(now, MOTION_FAST, true).0.depth, 1.);
        assert!(state.end(now, MOTION_FAST));
        let (after, moving) = state.sample(now, MOTION_FAST, true);
        assert!(!moving);
        assert_eq!(after.depth, 0.);
    }

    #[test]
    fn a_pressed_face_follows_the_pointer_without_jumping_or_moving_after_cancel() {
        use gpui_kit::{point, px, size};

        let start = Instant::now();
        let bounds = Bounds::new(point(px(10.), px(20.)), size(px(100.), px(40.)));
        let mut state = State::default();
        state.begin(start, false, MOTION_FAST);
        assert!(!state.track(bounds, bounds.center(), start));
        assert!(state.track(bounds, point(px(110.), px(40.)), start));
        let mid = start + FOLLOW / 4;
        let offset = state.sample(mid, MOTION_FAST, false).0.follow;
        assert!(offset[0] > 0. && offset[0] < 1.);
        assert_eq!(offset[1], 0.);
        assert!(state.track(bounds, point(px(10.), px(40.)), mid));
        assert_eq!(state.sample(mid, MOTION_FAST, false).0.follow, offset);
        let mut reduced = state;
        assert_eq!(reduced.sample(mid, MOTION_FAST, true).0.follow, [0.; 2]);

        state.pointer(false, true, mid, MOTION_FAST);
        assert!(!state.track(bounds, bounds.center(), mid));
        assert_eq!(
            state.sample(mid + FOLLOW, MOTION_FAST, false).0.follow,
            [0.; 2]
        );
        assert!(state.follow.is_none());
    }

    #[test]
    fn parked_hold_restarts_on_input_without_spending_the_idle_interval() {
        let start = Instant::now();
        let mut state = State::default();
        let bounds = Bounds::new(point(px(0.), px(0.)), gpui_kit::size(px(92.), px(38.)));
        state.begin(start, false, MOTION_FAST);
        state.track(bounds, bounds.center(), start);
        for i in 1..=100 {
            state.sample(start + Duration::from_millis(i * 16), MOTION_FAST, false);
        }
        let (held, pending) = state.sample(start + Duration::from_secs(2), MOTION_FAST, false);
        assert!(!pending);
        assert!((held.lift - 1.).abs() < 0.001);
        let resume = start + Duration::from_secs(5);
        let mut moved = state;
        moved.track(bounds, point(px(89.), px(20.)), resume);
        let (first, pending) = moved.sample(resume, MOTION_FAST, false);
        assert!(pending);
        assert_eq!(first.follow, held.follow);
        assert!(
            moved
                .sample(resume + FOLLOW / 10, MOTION_FAST, false)
                .0
                .follow[0]
                > 0.
        );

        assert!(state.end(resume, MOTION_FAST));
        let (first, pending) = state.sample(resume, MOTION_FAST, false);
        assert!(pending);
        assert_eq!(first.lift, held.lift);
        assert!(
            state
                .sample(resume + FOLLOW / 10, MOTION_FAST, false)
                .0
                .lift
                < held.lift
        );
        let (last, pending) = state.sample(resume + FOLLOW * 2, MOTION_FAST, false);
        assert_eq!(last.lift, 0.);
        assert!(!pending);
    }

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

    #[test]
    fn dragging_past_another_button_keeps_only_the_original_face_down() {
        let bounds = Bounds::new(point(px(0.), px(0.)), gpui_kit::size(px(90.), px(40.)));
        let mut owner = State::default();
        let mut neighbor = State::default();
        let start = Instant::now();
        owner.begin(start, false, MOTION_FAST);
        owner.track(bounds, bounds.center(), start);
        let outside = start + PRESS_IN;
        owner.move_mouse(false, true, outside, MOTION_FAST);
        neighbor.move_mouse(true, true, outside, MOTION_FAST);
        assert!(owner.track(bounds, point(px(200.), px(100.)), outside));
        let back = outside + PRESS_IN;
        let held = owner.sample(back, MOTION_FAST, false).0;
        assert!(held.held && held.follow[0] > 0. && held.follow[1] > 0.);
        assert!(neighbor.press.is_none() && neighbor.hover.is_none());
        owner.move_mouse(true, true, back, MOTION_FAST);
        assert!(owner.end(back, MOTION_FAST));
        assert!(!owner.end(back, MOTION_FAST));
        assert!(!owner.sample(back + FOLLOW, MOTION_FAST, false).0.held);

        let mut row = State {
            grouped: true,
            ..State::default()
        };
        row.begin(start, false, MOTION_FAST);
        assert!(row.move_mouse(false, true, outside, MOTION_FAST));
        assert!(!row.end(back, MOTION_FAST));
    }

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

    #[test]
    fn artwork_depth_survives_a_same_frame_tap_and_repress_then_cancels_cleanly() {
        use crate::design_system::tokens::MOTION_SETTLE;

        let start = Instant::now();
        let release = start + PRESS_IN;
        let turn = release + MOTION_SETTLE / 6;
        for touch in [false, true] {
            let mut state = State::default();
            state.begin(start, touch, MOTION_SETTLE);
            assert!(state.end(start, MOTION_SETTLE));
            let early = state.sample(start + PRESS_IN / 5, MOTION_SETTLE, false).0;
            assert!(!early.held && early.depth > 0.5);
            assert_eq!(state.sample(release, MOTION_SETTLE, false).0.depth, 1.);

            let returning = state.sample(turn, MOTION_SETTLE, false).0;
            assert!(returning.depth > 0. && returning.depth < 1.);
            let mut repeated = state;
            repeated.begin(turn, touch, MOTION_SETTLE);
            assert_eq!(
                repeated.sample(turn, MOTION_SETTLE, false).0.depth,
                returning.depth
            );
            let (idle, _) = state.sample(release + MOTION_SETTLE, MOTION_SETTLE, false);
            assert!(!idle.held && idle.depth == 0.);

            let cancel = turn + MOTION_SETTLE;
            assert!(repeated.sample(cancel, MOTION_SETTLE, false).0.held);
            if touch {
                assert!(repeated.finish_touch(cancel, MOTION_SETTLE, true));
            } else {
                assert!(repeated.pointer(false, true, cancel, MOTION_SETTLE));
            }
            assert!(!repeated.end(cancel, MOTION_SETTLE));
            let (idle, moving) = repeated.sample(cancel + MOTION_SETTLE, MOTION_SETTLE, false);
            assert!(!moving && !idle.held && idle.depth == 0.);
        }
    }
}
