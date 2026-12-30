use super::*;

fn near(actual: f32, expected: f32) {
    assert!((actual - expected).abs() < 0.0001, "{actual} != {expected}");
}

#[test]
fn idle_time_is_not_motion_and_a_missed_frame_does_not_slow_the_slide() {
    let start = Instant::now();
    let mut m = Motion::new(false);
    let t = start + Duration::from_secs(2);
    m.keyboard_pressed = Some("space");
    assert!(m.advance(true, false, t));
    assert_eq!(m.position, FollowSpring::rest(0.));
    assert_eq!(m.press, FollowSpring::rest(0.));
    assert_eq!(m.speed, 0.);

    // FloatSpringSpec samples elapsed milliseconds. Skip 100 ms after frame two.
    for (us, expected) in [(16_667, 0.03525), (33_333, 0.13357), (133_333, 0.95292)] {
        assert!(m.advance(true, false, t + Duration::from_micros(us)));
        near(m.position.position, expected);
    }
    near(m.press.position, 0.79853);
    near(m.icon, 0.73482);
}

#[test]
fn reversing_preserves_the_last_painted_frame_and_velocity() {
    let t = Instant::now();
    let mut m = Motion::new(false);
    m.advance(true, false, t);
    m.advance(true, false, t + Duration::from_millis(66));
    let before = m.position;
    let icon = m.icon;
    near(before.velocity, 9.34699);

    let reverse = t + Duration::from_millis(82);
    m.advance(false, false, reverse);
    assert_eq!(m.position, before);
    assert_eq!(m.icon, icon);
    m.advance(false, false, reverse + Duration::from_millis(16));
    near(m.position.position, 0.53071);
    near(m.position.velocity, 4.94967);
    m.advance(false, false, reverse + Duration::from_millis(50));
    assert!(m.position.velocity < 0.);
}

#[test]
fn stretch_follows_the_slide_and_keeps_moving_after_it_returns() {
    let t = Instant::now();
    let mut m = Motion::new(false);
    let frame = Duration::from_nanos(16_666_667);
    for i in 0..=54 {
        assert!(m.advance(true, false, t + frame * i));
        match i {
            6 => assert!((m.speed - 174.44).abs() < 0.1),
            12 => {
                near(m.position.position, 1.14495);
                near(m.jelly.position, 0.0117);
            }
            30 => assert!(m.jelly.position < 0.),
            51 => assert_ne!(m.position, FollowSpring::rest(1.)),
            52 => assert_eq!(m.position, FollowSpring::rest(1.)),
            _ => {}
        }
    }
    for i in 55..=90 {
        m.advance(true, false, t + frame * i);
    }
    assert!(!m.advance(true, false, t + frame * 91));
    assert_eq!(m.speed, 0.);
    assert_eq!(m.jelly, FollowSpring::rest(0.));
}

#[test]
fn fling_at_endpoint_keeps_velocity_and_a_drag_can_cancel_it_between_frames() {
    let t = Instant::now();
    let mut m = Motion::new(false);
    m.snap_drag(1.);
    m.position.velocity = 8.;
    m.pending = Some((true, WRITE_BACK_FRAMES));
    assert!(m.advance(true, false, t));
    assert_eq!(m.pending, None);
    m.advance(true, false, t + Duration::from_millis(50));
    near(m.position.position, 1.2312);

    m.snap_drag(0.6);
    m.cancel();
    m.advance(true, false, t + Duration::from_millis(66));
    assert_eq!(m.position, FollowSpring::rest(0.6));
    m.advance(true, false, t + Duration::from_millis(82));
    assert!(m.position.velocity > 0.);
}

#[test]
fn write_back_counts_frame_callbacks_and_reverses_only_after_eight() {
    let t = Instant::now();
    let mut m = Motion::new(false);
    m.snap_drag(0.7);
    m.pending = Some((true, WRITE_BACK_FRAMES));
    for i in 0..8 {
        let now = t + Duration::from_millis(i * 16);
        m.advance(false, false, now);
        m.advance(false, false, now);
        assert_eq!(m.pending, Some((true, 8 - i as u8)));
        assert_eq!(m.icon, 0.);
        m.frame();
    }
    let last = m.position;
    m.advance(false, false, t + Duration::from_millis(128));
    assert_eq!(m.pending, None);
    assert_eq!(m.position, last);
    m.advance(false, false, t + Duration::from_millis(228));
    assert!(m.position.position < last.position);
}

#[test]
fn cancelling_a_hold_returns_the_thumb_to_rest_and_stops_requesting_frames() {
    let t = Instant::now();
    let mut m = Motion::new(false);
    m.begin(point(px(10.), px(20.)), false, t);
    m.advance(false, false, t);
    let held = t + Duration::from_millis(80);
    m.advance(false, false, held);
    assert!(m.press.position > 0.5);
    m.cancel();
    assert!(m.advance(false, false, held));
    assert!(!m.advance(false, false, held + Duration::from_secs(1)));
    assert_eq!(m.press, FollowSpring::rest(0.));
}

#[test]
fn cancelled_tap_and_reduced_motion_leave_no_pending_animation() {
    let t = Instant::now();
    let mut tap = Motion::new(false);
    tap.begin(point(px(10.), px(10.)), false, t);
    let mut cancel = tap;
    let up = t + Duration::from_millis(20);
    cancel.cancel();
    assert!(!cancel.advance(false, false, up));
    tap.release(false);
    tap.advance(true, false, up);
    tap.advance(true, false, up + Duration::from_millis(80));
    assert!(!tap.advance(true, true, up + Duration::from_millis(90)));
    assert_eq!(tap.position, FollowSpring::rest(1.));
    assert_eq!(tap.jelly, FollowSpring::rest(0.));
    assert_eq!(tap.icon, 1.);
    assert!(!tap.advance(true, false, up + Duration::from_millis(100)));
}

#[test]
fn stationary_drag_sleeps_and_wakes_on_motion_even_past_the_endpoint() {
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    for x in [28., 65.] {
        let mut m = Motion::new(false);
        m.begin(point(px(0.), px(0.)), false, start);
        m.advance(false, false, start);
        m.drag(point(px(x), px(0.)), 1., false, false, at(16));
        for i in 1..=100 {
            m.advance(false, false, at(i * 16));
        }
        assert!(!m.advance(false, false, at(1616)));
        assert!(m.held());
        assert_eq!(m.speed, 0.);
        assert_eq!(m.jelly.position > 0., x > 38.);
        m.drag(point(px(-20.), px(0.)), 1., false, false, at(2016));
        assert!(m.advance(false, false, at(2016)));
        assert!(m.speed > STRETCH_START);
    }
}

#[test]
fn expired_write_back_does_not_spin_when_pressed_again_under_reduced_motion() {
    let now = Instant::now();
    let mut m = Motion::new(false);
    m.pending = Some((true, 0));
    m.begin(point(px(3.), px(2.)), false, now);
    assert!(!m.advance(false, true, now));
    assert_eq!(m.position, FollowSpring::rest(1.));
    m.cancel();
    assert!(!m.advance(false, true, now));
    assert_eq!(m.position, FollowSpring::rest(0.));
}

#[test]
fn losing_focus_discards_the_gesture_and_blocks_a_late_click_until_the_next_down() {
    let now = Instant::now();
    let mut m = Motion::new(false);
    let origin = point(px(10.), px(10.));
    m.begin(origin, false, now);
    m.keyboard_pressed = Some("enter");
    m.deactivate(false);
    m.deactivate(false);
    assert_eq!(m.release(false), None);
    assert!(m.suppress_click);
    assert!(!m.advance(false, false, now));
    assert_eq!(m.press, FollowSpring::rest(0.));
    m.begin(origin, false, now);
    assert!(!m.suppress_click);
}

#[test]
fn small_consecutive_drag_steps_accumulate_speed_before_stretching() {
    let start = Instant::now();
    let mut m = Motion::new(false);
    m.begin(point(px(0.), px(0.)), false, start);
    m.advance(false, false, start);
    for i in 1..=2 {
        let at = start + Duration::from_millis(16 * i);
        let x = 18. + 0.6 * i as f32;
        m.drag(point(px(x), px(0.)), 1., false, false, at);
        assert!(m.advance(false, false, at));
        assert_eq!(m.speed > STRETCH_START, i == 2);
    }
}
