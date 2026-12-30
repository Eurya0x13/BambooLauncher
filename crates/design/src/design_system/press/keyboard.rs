// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
//! ButtonCore's centered keyboard press. GPUI owns activation, repeat and focus.
use super::*;
use gpui_kit::{InteractiveElement, KeyboardButton};

#[derive(Clone)]
pub(in crate::design_system) struct Keyboard {
    pub(super) state: Rc<Cell<State>>,
    pub(super) bounds: Rc<Cell<Bounds<Pixels>>>,
    pub(super) follow: bool,
    pub(super) duration: Duration,
}

fn key(name: &str) -> Option<KeyboardButton> {
    match name {
        "enter" => Some(KeyboardButton::Enter),
        "space" => Some(KeyboardButton::Space),
        _ => None,
    }
}

impl Keyboard {
    pub(in crate::design_system) fn bind<T: InteractiveElement>(
        self,
        button: T,
        window: &Window,
    ) -> T {
        let view = window.current_view();
        let up = self.clone();
        button
            .capture_key_down(move |event, _, cx| {
                if event.is_held || event.keystroke.modifiers.modified() {
                    return;
                }
                let Some(key) = key(&event.keystroke.key) else {
                    return;
                };
                let mut state = self.state.get();
                if state.key_down(
                    key,
                    self.follow.then(|| self.bounds.get()),
                    Instant::now(),
                    self.duration,
                ) {
                    self.state.set(state);
                    cx.notify(view);
                }
            })
            .capture_key_up(move |event, _, cx| {
                let Some(key) = key(&event.keystroke.key) else {
                    return;
                };
                let mut state = up.state.get();
                if state.key_up(key, Instant::now(), up.duration) {
                    up.state.set(state);
                    cx.notify(view);
                }
            })
    }
}

impl State {
    fn key_down(
        &mut self,
        key: KeyboardButton,
        bounds: Option<Bounds<Pixels>>,
        now: Instant,
        duration: Duration,
    ) -> bool {
        if self.press.is_some_and(|p| p.release.is_none()) {
            return false;
        }
        let hover = self.hover;
        self.begin(now, false, duration);
        self.hover = hover;
        self.key = Some(key);
        if let Some(bounds) = bounds {
            self.track(bounds, bounds.center(), now);
        }
        true
    }

    fn key_up(&mut self, key: KeyboardButton, now: Instant, duration: Duration) -> bool {
        if self.key != Some(key) {
            return false;
        }
        self.key = None;
        self.end(now, duration)
    }

    pub(super) fn blur(&mut self, now: Instant, duration: Duration) {
        if self.key.take().is_some() {
            self.pointer(false, false, now, duration);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{KeyboardButton::*, size};

    #[test]
    fn press_is_centered_and_owned_until_key_up_or_blur() {
        let mut state = State::default();
        let t = Instant::now();
        let bounds = Bounds::new(point(px(25.), px(2.)), size(px(85.), px(38.)));
        assert!(state.key_down(Space, Some(bounds), t, MOTION_FAST));
        assert!(!state.key_down(Enter, None, t, MOTION_FAST));
        assert!(!state.key_up(Enter, t, MOTION_FAST));
        assert!(!state.move_mouse(false, false, t, MOTION_FAST));
        let mid = t + Duration::from_millis(45);
        let (motion, _) = state.sample(mid, MOTION_FAST, false);
        assert!(motion.held && motion.lift > 0.);
        assert_eq!(motion.follow, [0.; 2]);
        let mut released = state;
        assert!(released.key_up(Space, mid, MOTION_FAST));
        assert!(!released.key_up(Space, mid, MOTION_FAST));
        state.blur(mid, MOTION_FAST);
        assert!(state.press.unwrap().cancelled);
        assert!(!state.key_up(Space, mid, MOTION_FAST));
        let (motion, moving) = state.sample(mid + Duration::from_secs(1), MOTION_FAST, false);
        assert!(!motion.held && !moving);
        assert_eq!(motion.lift, 0.);
    }
}
