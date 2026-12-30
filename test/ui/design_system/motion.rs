use super::*;

#[test]
fn leaving_the_window_does_not_cancel_a_held_left_button() {
    use gpui_kit::{MouseButton, MouseExitEvent, point, px};

    let mut event = MouseExitEvent {
        position: point(px(-300.), px(450.)),
        pressed_button: Some(MouseButton::Left),
        ..Default::default()
    };
    assert!(!lost_mouse_press(&event));
    event.pressed_button = None;
    assert!(lost_mouse_press(&event));
    event.pressed_button = Some(MouseButton::Right);
    assert!(lost_mouse_press(&event));
}

#[test]
fn repeated_state_keeps_timing_and_reversal_starts_at_visible_value() {
    let start = Instant::now();
    let opening = Transition::settled(0., start).retarget(1., start, MOTION_NORMAL, false);
    let halfway = start + MOTION_NORMAL / 2;
    let unchanged = opening.retarget(1., halfway, MOTION_NORMAL, false);

    assert_eq!(unchanged.0.elapsed(halfway), MOTION_NORMAL / 2);
    assert_eq!(unchanged.value(start + MOTION_NORMAL), 1.);

    let reversed = unchanged.retarget(0., halfway, MOTION_FAST, false);
    assert_eq!(reversed.value(halfway), unchanged.value(halfway));
    assert_eq!(reversed.value(halfway + MOTION_FAST), 0.);

    let reduced = unchanged.retarget(0., halfway, MOTION_FAST, true);
    assert_eq!(reduced.value(halfway), 0.);
    assert_eq!(motion_progress(start, start, Duration::ZERO), 1.);
}

#[test]
fn progress_mounts_at_real_value_and_only_tweens_forward() {
    let start = Instant::now();
    let mounted = Transition::settled(0.4, start);
    assert_eq!(mounted.value(start), 0.4);
    let next = mounted.advance(0.6, start, false);
    let halfway = start + MOTION_NORMAL / 2;
    assert!((0.4..0.6).contains(&next.value(halfway)));
    let interrupted = next.advance(0.8, halfway, false);
    assert_eq!(interrupted.value(halfway), next.value(halfway));
    assert_eq!(interrupted.value(halfway + MOTION_NORMAL), 0.8);
    assert_eq!(next.advance(0.1, halfway, false).value(halfway), 0.1);
    assert_eq!(next.advance(0.9, halfway, true).value(halfway), 0.9);
}

#[test]
fn settling_motion_crosses_once_and_stays_within_a_pixel_of_overshoot() {
    assert_eq!(settle_offset(0.), 1.);
    assert_eq!(settle_offset(1.), 0.);
    let samples = (0..=100).map(|i| settle_offset(i as f32 / 100.));
    let mut crossed = false;

    for offset in samples {
        assert!((-0.081..=1.).contains(&offset));

        if crossed {
            assert!(offset <= 0.);
        }

        crossed |= offset < 0.;
    }

    assert!(crossed);
}

#[test]
fn interrupted_slide_keeps_its_position_and_has_a_fresh_finish() {
    use gpui_kit::px;
    let start = Instant::now();
    let first = Slide::start(None, px(12.), start);
    let late = start + MOTION_NORMAL * 9 / 10;
    let reverse = Slide::start(Some(first), px(-12.), late);

    assert_eq!(reverse.sample(late), first.sample(late));
    assert!(reverse.sample(late + MOTION_NORMAL / 2).unwrap() < px(-3.));
    assert!(reverse.sample(late + MOTION_NORMAL).is_none());
}
