//! Animate the painted face only. Layout and input bounds never contract.
use std::{cell::Cell, rc::Rc, time::Instant};

use gpui_kit::{
    App, ElementId, HitboxBehavior, IntoElement, MouseButton, MouseDownEvent, MouseUpEvent,
    ScrollEvent, Styled, TouchDragEvent, TouchPhase, Window, canvas,
};

use super::{
    motion::{ease_out, settle_offset},
    tokens::{MOTION_FAST, MOTION_NORMAL},
};

#[derive(Clone, Copy)]
struct Press {
    started: Instant,
    release: Option<Instant>,
    from: f32,
}

impl Press {
    fn begin(now: Instant, previous: Option<Self>, touch: bool) -> Self {
        Self {
            started: now,
            // GPUI only sends drag end to the gesture owner. A passive touch
            // preview must also settle if the OS cancels without a tap.
            release: touch.then_some(now + MOTION_FAST),
            from: previous.map_or(0., |p| p.value(now)),
        }
    }

    fn depth(self, now: Instant) -> f32 {
        let fraction =
            now.duration_since(self.started).as_secs_f32() / (MOTION_FAST.as_secs_f32() * 0.6);
        self.from + (1. - self.from) * ease_out(fraction.min(1.))
    }

    fn end(&mut self, now: Instant) {
        // Preserve a visible press even when down and up arrive in one frame.
        let release = now.max(self.started + MOTION_FAST / 3);
        self.release = Some(self.release.map_or(release, |r| r.min(release)));
    }

    fn value(self, now: Instant) -> f32 {
        if let Some(release) = self.release
            && now >= release
        {
            let progress = now.duration_since(release).as_secs_f32() / MOTION_NORMAL.as_secs_f32();
            self.depth(release) * settle_offset(progress.min(1.))
        } else {
            self.depth(now)
        }
    }
}

pub(super) fn feedback(
    id: ElementId,
    window: &mut Window,
    cx: &mut App,
) -> (f32, impl IntoElement + use<>) {
    let state = window.with_element_namespace(id, |window| {
        window.use_keyed_state("press-motion", cx, |_, _| Rc::new(Cell::new(None::<Press>)))
    });
    let state = state.read(cx).clone();
    let now = Instant::now();
    let mut amount = 0.;

    if let Some(press) = state.get() {
        if !window.is_window_active() || press.release.is_some_and(|r| now >= r + MOTION_NORMAL) {
            state.set(None);
        } else {
            amount = press.value(now);

            if press.release.is_some() || amount < 1. {
                window.request_animation_frame();
            }
        }
    }

    let observer = canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |_, hitbox, window, _| {
            let view = window.current_view();
            let down = state.clone();
            let hit = hitbox.clone();

            window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
                if phase.bubble()
                    && e.button == MouseButton::Left
                    && hit.is_hovered(window)
                    && !window.last_input_was_touch()
                {
                    down.set(Some(Press::begin(Instant::now(), down.get(), false)));
                    cx.notify(view);
                }
            });
            let up = state.clone();
            window.on_mouse_event(move |e: &MouseUpEvent, phase, _, cx| {
                if phase.capture()
                    && e.button == MouseButton::Left
                    && let Some(mut press) = up.get()
                {
                    press.end(Instant::now());
                    up.set(Some(press));
                    cx.notify(view);
                }
            });

            if cfg!(target_os = "android") {
                let start = state.clone();
                window.on_mouse_event(move |e: &TouchDragEvent, phase, window, cx| {
                    if phase.bubble() && e.phase == TouchPhase::Started && hitbox.is_hovered(window)
                    {
                        // Observe the offer without claiming scroll, long press or tap.
                        start.set(Some(Press::begin(Instant::now(), start.get(), true)));
                        cx.notify(view);
                    }
                });
                window.on_mouse_event(move |_: &ScrollEvent, phase, _, cx| {
                    if phase.capture() && state.take().is_some() {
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

    (amount, observer)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quick_tap_and_cancelled_touch_settle_without_another_event() {
        let now = Instant::now();
        let mut tap = Press::begin(now, None, false);
        tap.end(now);
        assert!(tap.value(now + MOTION_FAST / 3) > 0.8);
        let touch = Press::begin(now, None, true);
        assert_eq!(touch.value(now + MOTION_FAST), 1.);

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
