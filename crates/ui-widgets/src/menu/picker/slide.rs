// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
//! Resolve the bound press against the menu's final geometry. The current
//! panel can change over a stroke, but can never acquire another finger's up.
use super::*;
use bamboo_design::pointer::hold_and_menu::{MenuEvent, PressSlide, Trigger, hold_and_menu};
use gpui_kit::{Hitbox, TouchId};

#[derive(Clone, Copy)]
pub(super) struct Contact {
    id: TouchId,
    phase: PressSlide,
}

impl Contact {
    pub(super) fn new(id: TouchId) -> Self {
        Self {
            id,
            phase: PressSlide::Open,
        }
    }
}

impl Session {
    pub(super) fn finish_empty_slide(&mut self, reduced: bool) -> bool {
        // Empty search results have no row sensor to resolve a released
        // slide. A short tap must still leave the search field open.
        if !self.contact.is_some_and(|c| c.phase == PressSlide::Release) {
            return false;
        }
        self.close(false, reduced);
        true
    }

    fn start_slide(&mut self, event: MenuEvent, open: bool, reduced: bool) -> bool {
        if self.custom || self.contact.is_some() || !self.menu_hit(event.position) {
            return false;
        }
        if !open {
            self.morph.begin_overlay();
        }
        self.press_anchor(event.position, open, reduced);
        self.contact = Some(Contact::new(event.id));
        true
    }

    fn tick(&self, _cx: &App) {
        #[cfg(target_os = "android")]
        if bamboo_design::android::launcher(_cx) {
            self.ticks.tick(_cx);
        }
    }

    pub(super) fn track_row(&mut self, at: Point<Pixels>, row: Option<usize>, cx: &App) {
        if self.drag.track(at, row, Instant::now(), cx.reduce_motion()) {
            self.tick(cx);
        }
    }

    fn handle_slide(&mut self, event: MenuEvent, window: &Window, cx: &App) -> bool {
        let reduced = cx.reduce_motion();
        if !self.update_slide(event, reduced) {
            return false;
        }
        if matches!(event.phase, PressSlide::Track | PressSlide::Release)
            && let Some(list) = &self.current_list
        {
            let row = list.row_at(self.drag_bounds, event.position, window);
            self.track_row(event.position, row, cx);
        }
        true
    }

    fn update_slide(&mut self, event: MenuEvent, reduced: bool) -> bool {
        let Some(contact) = self
            .contact
            .as_mut()
            .filter(|c| c.id == event.id && c.phase != PressSlide::Release)
        else {
            return false;
        };
        match event.phase {
            PressSlide::Open | PressSlide::Follow => return false,
            PressSlide::Cancel => self.close(false, reduced),
            PressSlide::Tap => {
                self.contact = None;
                self.pointer = None;
                self.drag.cancel();
                self.morph.set_pressed(Instant::now(), false, reduced);
                if self.close_on_tap {
                    self.close(false, reduced);
                }
            }
            PressSlide::Track | PressSlide::Release => {
                self.pointer = Some(event.position);
                contact.phase = event.phase;
            }
        }
        true
    }
}

impl PointerSession {
    pub(in crate::menu) fn slide(&self, event: MenuEvent, window: &mut Window, cx: &mut App) {
        if self.0.borrow_mut().handle_slide(event, window, cx) {
            window.refresh();
        }
    }
}

pub(super) fn observe(state: Shared, open: bool, up: bool, hit: &Hitbox, window: &mut Window) {
    let trigger = Trigger::Press { up };
    hold_and_menu(hit, trigger, window, move |event, window, cx| {
        let mut session = state.borrow_mut();
        let accepted = if event.phase == PressSlide::Open {
            session.start_slide(event, open, cx.reduce_motion())
        } else {
            session.handle_slide(event, window, cx)
        };
        if accepted {
            #[cfg(target_os = "android")]
            if !open && event.phase == PressSlide::Open {
                use bamboo_design::android::{Haptic, launcher_feedback};
                launcher_feedback(cx, Haptic::TapOpen);
            }
            window.refresh();
        }
        accepted
    });
}

impl PanelData {
    pub(super) fn observe_list(
        self,
        list: List,
        hit: Hitbox,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
        scrollable: bool,
    ) {
        // A layout is required even for DOWN/MOVE/UP delivered in one batch.
        // Resolve both normal and fast releases here, using the latest rows.
        {
            let mut s = self.state.borrow_mut();
            s.drag_bounds = bounds;
            s.current_list = Some(list.clone());
            if s.from_button
                && let Some(contact) = s.contact
                && contact.phase != PressSlide::Open
                && let Some(at) = s.pointer
            {
                let row = list.row_at(bounds, at, window);
                if !s.drag.dragging() || s.drag.pressed_row() != row {
                    s.track_row(at, row, cx);
                    window.request_animation_frame();
                }
                if contact.phase == PressSlide::Release {
                    let panel = self.clone();
                    window.defer(cx, move |window, cx| {
                        let mut s = panel.state.borrow_mut();
                        if !s
                            .contact
                            .is_some_and(|c| c.id == contact.id && c.phase == PressSlide::Release)
                        {
                            return;
                        }
                        if !window.is_window_active()
                            || !window.is_visible()
                            || !panel
                                .popup
                                .upgrade()
                                .is_some_and(|popup| popup.read(cx).is_open())
                        {
                            s.close(false, cx.reduce_motion());
                            window.refresh();
                            return;
                        }
                        drop(s);
                        panel.end(window, cx);
                    });
                } else {
                    list.advance(&mut s, bounds, window, cx);
                }
            } else {
                list.advance(&mut s, bounds, window, cx);
            }
        }
        // A scrollable touch list leaves the entire gesture to native scrolling.
        // Observe only the initial hit, without claiming a click or arming a slide.
        #[cfg(target_os = "android")]
        if scrollable {
            use gpui_kit::{PointerKind, PointerPass, TouchPhase};
            let state = self.state.clone();
            window.on_pointer(&hit, move |event, pass, window, cx| {
                if pass != PointerPass::Main
                    || event.kind != PointerKind::Touch
                    || event.phase != TouchPhase::Started
                    || event.down_consumed()
                    || event.has_expanded_target()
                    || !window.is_window_active()
                    || window.has_active_prompt()
                    || window.active_touch_count() > 1
                {
                    return;
                }
                let s = state.borrow();
                if s.can_commit()
                    && let Some(list) = &s.current_list
                    && list.row_at(s.drag_bounds, event.position, window).is_some()
                {
                    s.tick(cx);
                }
            });
        }
        hold_and_menu(
            &hit,
            Trigger::List { scrollable },
            window,
            move |event, window, cx| {
                let mut s = self.state.borrow_mut();
                if s.closing.is_some() || s.from_button && s.contact.is_some() {
                    return false;
                }
                let at = event.position;
                let bounds = s.drag_bounds;
                let Some(list) = s.current_list.clone() else {
                    return false;
                };
                if event.phase == PressSlide::Open {
                    if s.contact.is_some() || !bounds.contains(&at) {
                        return false;
                    }
                    s.begin(at, false);
                    s.contact = Some(Contact::new(event.id));
                    if s.drag.press_row(list.row_at(bounds, at, window)) {
                        s.tick(cx);
                    }
                } else if !s.contact.is_some_and(|c| c.id == event.id) {
                    return false;
                } else {
                    match event.phase {
                        PressSlide::Cancel => s.close(false, cx.reduce_motion()),
                        PressSlide::Follow => {
                            if s.pointer == Some(at) {
                                return true;
                            }
                            s.pointer = Some(at);
                            s.drag.follow(Instant::now(), Some(at), cx.reduce_motion());
                        }
                        PressSlide::Track => {
                            let row = list.row_at(bounds, at, window);
                            s.pointer = Some(at);
                            s.track_row(at, row, cx);
                        }
                        PressSlide::Tap | PressSlide::Release => {
                            let row = list.row_at(bounds, at, window);
                            let tap = event.phase == PressSlide::Tap && s.drag.pressed_row() == row;
                            if event.phase == PressSlide::Release {
                                s.track_row(at, row, cx);
                            }
                            drop(s);
                            self.end(window, cx);
                            if tap && let Some(index) = row {
                                self.commit(index, window, cx);
                            }
                            return true;
                        }
                        PressSlide::Open => unreachable!(),
                    }
                }
                window.refresh();
                true
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{point, size};

    fn picker() -> Session {
        Session {
            anchor: Bounds::new(point(px(0.), px(0.)), size(px(160.), px(40.))),
            ..Default::default()
        }
    }

    fn event(id: u64, phase: PressSlide, y: f32) -> MenuEvent {
        MenuEvent {
            id: TouchId(id),
            phase,
            position: point(px(50.), px(y)),
        }
    }

    #[test]
    fn a_short_tap_opens_without_committing_and_a_second_tap_closes() {
        let mut s = picker();
        assert!(s.start_slide(event(1, PressSlide::Open, 16.), false, true));
        assert!(s.update_slide(event(1, PressSlide::Tap, 18.), true));
        assert!(s.from_button && s.contact.is_none() && s.closing.is_none());
        assert!(s.drag.release().is_none());
        assert!(s.start_slide(event(2, PressSlide::Open, 16.), true, true));
        assert!(s.update_slide(event(2, PressSlide::Tap, 18.), true));
        assert!(s.closing.is_some());
    }

    #[test]
    fn bound_slide_survives_release_before_layout_and_rejects_unrelated_fingers() {
        let mut s = picker();
        assert!(s.start_slide(event(1, PressSlide::Open, 16.), false, false));
        assert!(s.update_slide(event(1, PressSlide::Track, 72.), false));
        assert!(!s.update_slide(event(2, PressSlide::Release, 44.), false));
        assert!(
            !s.can_commit(),
            "an unrelated row click must not bypass the slide"
        );
        assert_eq!(s.pointer.unwrap().y, px(72.));
        assert!(s.update_slide(event(1, PressSlide::Release, 98.), false));
        assert!(!s.update_slide(event(1, PressSlide::Release, 122.), false));
        assert_eq!(s.pointer.unwrap().y, px(98.));
        assert_eq!(s.contact.unwrap().phase, PressSlide::Release);
        assert!(!s.can_commit(), "the bound up awaits the final row layout");
        s.drag.retarget(Some(2));
        assert_eq!(s.drag.release(), Some(Some(2)));
        assert_eq!(s.drag.release(), None);
    }

    #[test]
    fn empty_results_finish_a_released_slide_without_eating_the_next_tap() {
        let mut s = picker();
        assert!(s.start_slide(event(1, PressSlide::Open, 16.), false, true));
        assert!(!s.finish_empty_slide(true));
        assert!(s.update_slide(event(1, PressSlide::Release, 72.), true));
        assert!(s.finish_empty_slide(true));
        assert!(s.contact.is_none() && s.pointer.is_none());
        assert!(!s.finish_empty_slide(true));
        assert!(s.start_slide(event(2, PressSlide::Open, 16.), false, true));
        assert!(s.update_slide(event(2, PressSlide::Tap, 16.), true));
        assert!(!s.finish_empty_slide(true));
        assert!(s.closing.is_none());
    }

    #[test]
    fn cancelling_a_slide_cannot_reopen_or_commit_on_late_up() {
        let mut s = picker();
        assert!(s.start_slide(event(1, PressSlide::Open, 16.), false, true));
        assert!(s.update_slide(event(1, PressSlide::Cancel, 5.), true));
        assert!(!s.update_slide(event(1, PressSlide::Release, 55.), true));
        assert!(!s.from_button && s.pointer.is_none() && s.contact.is_none());
        assert_eq!(s.drag.release(), None);
    }
}
