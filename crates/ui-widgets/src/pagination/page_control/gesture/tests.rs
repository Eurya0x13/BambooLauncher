use super::*;
use crate::design_system::tokens::{METRIC_PAGE_PITCH, PAGE_SCRUB_SCALE};
use gpui_kit::{point, px};

#[test]
fn launcher_caps_page_scrub_without_delaying_short_system_holds() {
    let short = MOTION_PAGE_SCRUB_HOLD / 2;
    let long = MOTION_PAGE_SCRUB_HOLD * 2;
    assert_eq!(scrub_delay(short, true, true), short);
    assert_eq!(scrub_delay(long, true, true), MOTION_PAGE_SCRUB_HOLD);
    assert_eq!(scrub_delay(long, true, false), long);
    assert_eq!(scrub_delay(long, false, true), MOTION_PAGE_SCRUB_HOLD);
}

fn press(x: f32, touch: bool, deadline: Instant) -> Contact {
    Contact {
        id: TouchId(1),
        start: point(px(x), px(0.)),
        slop: px(11.),
        touch,
        phase: Phase::Waiting(deadline),
    }
}

fn input(pointer: &Pointer, x: f32, y: f32, end: bool) -> Effect {
    let p = pointer.contact.get().unwrap();
    pointer.advance(p, point(px(x), px(y)), end, px(0.), 1., 1.)
}

#[test]
fn taps_use_the_down_half_and_rounded_live_position_without_wrapping() {
    let pointer = Pointer::default();
    let tap = |x, at, pos, rtl| {
        pointer.layout.set((8, rtl));
        pointer.position.set(pos);
        let deadline = Instant::now() + MOTION_PAGE_SCRUB_HOLD;
        pointer.contact.set(Some(press(x, false, deadline)));
        let effect = input(&pointer, at, 0., true);
        assert!(!pointer.arm(deadline));
        effect
    };
    assert_eq!(tap(0., -1., 2.5, false), Effect::Select(4, false));
    assert_eq!(tap(0., -1., 2.5, true), Effect::Select(2, false));
    assert_eq!(tap(-60., -60., 3., true), Effect::Select(4, false));
    assert_eq!(tap(-60., -60., 0., false), Effect::Consume);
    assert_eq!(tap(-60., -60., 7., true), Effect::Consume);
}

#[test]
fn only_touch_page_changes_tick_and_a_hold_takes_priority_on_the_same_move() {
    for touch in [false, true] {
        let pointer = Pointer::default();
        pointer.layout.set((3, false));
        let deadline = Instant::now() + MOTION_PAGE_SCRUB_HOLD;
        let tap = press(5., touch, deadline);
        assert!(pointer.start(tap));
        let next = input(&pointer, 5., 0., true);
        assert_eq!(next.should_tick(tap, false), touch);

        let edge = press(-5., touch, deadline);
        assert!(pointer.start(edge));
        assert!(!input(&pointer, -5., 0., true).should_tick(edge, false));

        assert!(pointer.start(tap));
        let armed = pointer.arm_on_move(tap, deadline);
        let first = input(&pointer, 50., 0., false);
        assert_eq!(first, Effect::Select(2, true));
        assert!(!first.should_tick(tap, armed));
        assert!(!input(&pointer, 50., 0., false).should_tick(tap, false));
        assert_eq!(
            input(&pointer, -50., 0., false).should_tick(tap, false),
            touch
        );
        assert!(!input(&pointer, -50., 0., true).should_tick(tap, false));
    }
}

#[test]
fn cancelled_strokes_cannot_arm_a_replacement_or_turn_on_late_release() {
    let pointer = Pointer::default();
    pointer.layout.set((4, false));
    let first = Instant::now();
    let next = first + MOTION_PAGE_SCRUB_HOLD;
    pointer.contact.set(Some(press(5., true, first)));
    pointer.take();
    assert!(!pointer.arm(first));
    pointer.contact.set(Some(press(5., true, next)));
    assert!(!pointer.arm(first));
    assert!(pointer.arm(next));
    assert!(!pointer.arm(next));
    assert_eq!(input(&pointer, 5., 0., true), Effect::Release);
    assert!(pointer.contact.get().is_none());
    pointer.contact.set(Some(press(5., true, first)));
    assert_eq!(input(&pointer, 5., 0., true), Effect::Consume);
}

#[test]
fn diagonal_motion_before_hold_yields_the_original_contact_without_a_synthetic_pan() {
    let pointer = Pointer::default();
    let deadline = Instant::now() + MOTION_PAGE_SCRUB_HOLD;
    for touch in [true, false] {
        let p = press(0., touch, deadline);
        let slop = f32::from(p.slop);
        pointer.contact.set(Some(p));
        assert_eq!(input(&pointer, slop, 0., false), Effect::Yield);
        assert!(pointer.contact.get().is_some());
        assert_eq!(input(&pointer, slop, slop, false), Effect::Yield);
        assert!(pointer.contact.get().is_none());
        assert!(!pointer.arm(deadline));
    }
}

#[test]
fn scrub_tracks_live_window_across_frames_and_can_reverse_outside_the_hitbox() {
    let gesture = Gesture::default();
    let pointer = &gesture.0;
    pointer.layout.set((20, true));
    pointer.position.set(5.);
    let deadline = Instant::now();
    pointer.contact.set(Some(press(0., true, deadline)));
    assert!(pointer.arm(deadline));
    assert!(gesture.scrubbing());
    let pitch = f32::from(METRIC_PAGE_PITCH);
    let moved = |x| {
        let p = pointer.contact.get().unwrap();
        let at = point(px(x * pitch * 1.2 * PAGE_SCRUB_SCALE), px(-150.));
        pointer.advance(p, at, false, px(0.), 1.2, PAGE_SCRUB_SCALE)
    };
    assert_eq!(moved(-0.49), Effect::Consume);
    assert_eq!(moved(-1.), Effect::Select(6, true));
    assert_eq!(moved(-1.), Effect::Consume);
    gesture.clone().0.position.set(6.);
    assert_eq!(moved(-1.2), Effect::Select(7, true));
    assert_eq!(moved(-80.), Effect::Select(19, true));
    assert_eq!(moved(80.), Effect::Select(0, true));
    assert_eq!(input(pointer, 200., 0., true), Effect::Release);
    assert!(!gesture.scrubbing());
}

#[test]
fn keys_mirror_horizontal_navigation_but_keep_absolute_ends() {
    let pager = Pagination::new(3, 10);
    assert_eq!(key_page(pager, false, "right"), Some(4));
    assert_eq!(key_page(pager, true, "right"), Some(2));
    assert_eq!(key_page(pager, true, "home"), Some(0));
    assert_eq!(key_page(pager, false, "end"), Some(9));
    assert_eq!(key_page(pager, false, "tab"), None);
}

#[test]
fn first_move_at_deadline_wins_once_even_if_timer_is_delayed() {
    let pointer = Pointer::default();
    pointer.layout.set((3, false));
    let now = Instant::now();
    let deadline = now + MOTION_PAGE_SCRUB_HOLD;
    let contact = press(10., true, deadline);
    pointer.contact.set(Some(contact));
    assert!(!pointer.arm_on_move(contact, now));
    assert!(pointer.arm_on_move(contact, deadline));
    assert!(!pointer.arm(deadline));
    assert_eq!(input(&pointer, 50., 0., false), Effect::Select(2, true));
    assert_eq!(input(&pointer, 50., 0., true), Effect::Release);
}

#[test]
fn touch_slop_stays_in_window_pixels_when_ui_scale_changes() {
    let pointer = Pointer::default();
    let deadline = Instant::now() + MOTION_PAGE_SCRUB_HOLD;
    for scale in [0.8, 1.5] {
        let p = press(0., true, deadline);
        pointer.contact.set(Some(p));
        let at = |y| point(px(0.), y);
        assert_eq!(
            pointer.advance(p, at(p.slop), false, px(0.), scale, 1.),
            Effect::Yield
        );
        let beyond = p.slop + px(1.);
        assert_eq!(
            pointer.advance(p, at(beyond), false, px(0.), scale, 1.),
            Effect::Yield
        );
        assert!(pointer.take().is_none());
    }
}

#[test]
fn a_second_pointer_after_repaint_cannot_interrupt_a_hold_or_scrub() {
    let pointer = Pointer::default();
    pointer.layout.set((5, false));
    let first = press(0., true, Instant::now());
    let second = Contact {
        id: TouchId(2),
        ..first
    };
    assert!(pointer.start(first));
    assert!(!pointer.start(second));
    assert!(pointer.arm_on_move(first, Instant::now()));
    assert!(!pointer.start(second));
    assert_eq!(pointer.contact.get().unwrap().id, first.id);
    assert_eq!(input(&pointer, 200., -100., false), Effect::Select(4, true));
    assert_eq!(input(&pointer, -200., 100., false), Effect::Select(0, true));
    assert_eq!(input(&pointer, -200., 100., true), Effect::Release);
    assert!(pointer.start(second));
}

#[test]
fn pre_hold_mouse_drag_yields_at_the_shared_scaled_radius() {
    for scale in [0.8, 1., 1.5] {
        let pointer = Pointer::default();
        let mut p = press(0., false, Instant::now() + MOTION_PAGE_SCRUB_HOLD);
        p.slop = AxisDrag::mouse_slop(scale);
        let at = |x| point(px(x * scale), px(0.));
        assert!(pointer.start(p));
        assert_eq!(
            pointer.advance(p, at(5.), false, px(0.), scale, 1.),
            Effect::Yield
        );
        assert!(pointer.contact.get().is_some());
        assert_eq!(
            pointer.advance(p, at(6.), false, px(0.), scale, 1.),
            Effect::Yield
        );
        assert!(pointer.contact.get().is_none());
    }
}
