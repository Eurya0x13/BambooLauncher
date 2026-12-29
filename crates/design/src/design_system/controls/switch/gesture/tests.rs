use super::*;

fn pointer(x: f32, y: f32) -> Point<Pixels> {
    point(px(x), px(y))
}

fn at(start: Instant, ms: u64) -> Instant {
    start + Duration::from_millis(ms)
}

fn desktop_drag(samples: &[(u64, f32)], rtl: bool) -> (Motion, Instant) {
    let start = Instant::now();
    let mut motion = Motion::new(false);
    motion.begin(pointer(0., 0.), false, start);
    let mut now = start;
    for &(ms, x) in samples {
        now = at(start, ms);
        let pos = pointer(if rtl { -x } else { x }, 0.);
        assert_eq!(motion.drag(pos, 1., rtl, false, now), None);
    }
    (motion, now)
}

#[test]
fn only_claimed_touch_taps_need_manual_activation() {
    let start = Instant::now();
    for checked in [false, true] {
        for touch in [false, true] {
            let mut state = Motion::new(checked);
            state.begin(pointer(12., 13.), touch, start);
            assert!(state.held());
            state.drag(pointer(15., 11.), 1., false, false, at(start, 16));
            assert_eq!(state.release(checked), touch.then_some(!checked));
            assert!(!state.held());
            assert!(!state.suppress_click);
            assert!(state.pending.is_none());
            assert_eq!(state.release(checked), None);
        }
    }
}

#[test]
fn one_move_cannot_establish_a_fling_even_when_the_event_is_fast() {
    let (mut state, _) = desktop_drag(&[(9, 22.)], false);
    assert!((state.position.position - 0.2).abs() < 0.0001);
    assert_eq!(state.release(false), None);
    assert_eq!(state.position.velocity, 0.);
    assert!(state.suppress_click);
}

#[test]
fn reversal_at_release_beats_the_midpoint_and_the_average_direction() {
    for rtl in [false, true] {
        let (mut state, _) = desktop_drag(&[(16, 33.), (32, 29.)], rtl);
        assert!(state.position.position > 0.5);
        let tracker = state.contact.unwrap().tracker;
        assert!((tracker.velocity() + 1406.25).abs() < 0.001);
        assert_eq!(state.release(false), None);
        assert_eq!(state.position.velocity, -12.);
        assert!(state.suppress_click);
    }
}

#[test]
fn a_fling_uses_the_last_move_and_rejected_changes_return() {
    for (ms, expected) in [(9, Some(true)), (80, None)] {
        let (mut state, now) = desktop_drag(&[(ms, 11.), (2 * ms, 22.)], false);
        assert!(state.position.position < 0.5);
        let up = at(now, 120);
        assert_eq!(state.release(false), expected);
        for frame in 1..=100 {
            state.frame();
            state.advance(false, false, at(up, frame * 16));
        }
        assert_eq!(state.position.position, 0.);
        assert!(state.pending.is_none());
    }
}

#[test]
fn pressing_again_keeps_the_pending_direction_until_a_new_drag_wins() {
    let (mut state, now) = desktop_drag(&[(120, 31.)], false);
    assert_eq!(state.release(false), Some(true));
    state.begin(pointer(0., 0.), false, at(now, 1));
    for frame in 1..=10 {
        state.frame();
        state.advance(false, false, at(now, frame * 16));
    }
    assert_eq!(state.pending, Some((true, 0)));
    assert!(state.position.position > 0.9);

    state.drag(pointer(-32., 0.), 1., false, false, at(now, 165));
    assert!(state.pending.is_none());
    assert!(state.position.position < 0.5);
    assert_eq!(state.release(false), None);
}

#[test]
fn midpoint_and_fling_thresholds_are_strict_and_an_outside_release_is_damped() {
    let (mut state, _) = desktop_drag(&[(40, 12.), (80, 24.)], false);
    assert_eq!(state.contact.unwrap().tracker.velocity(), FLING);
    assert_eq!(state.release(false), None);

    let (mut state, _) = desktop_drag(&[(16, 24.), (32, 48.)], false);
    assert!(state.position.position > 1.);
    assert_eq!(state.release(false), Some(true));
    assert!((state.position.velocity - 3.6).abs() < 0.0001);
}

#[test]
fn slop_is_taken_once_even_when_dragging_back_across_the_start() {
    let start = Instant::now();
    for rtl in [false, true] {
        for scale in [1., 1.25] {
            let pos = |x| pointer(if rtl { -scale * x } else { scale * x }, 0.);
            for (dx, result) in [(22., None), (28., None), (29., Some(true))] {
                let mut state = Motion::new(false);
                state.begin(pos(0.), false, start);
                let now = at(start, 700);
                state.drag(pos(dx), scale, rtl, false, now);
                assert_eq!(state.release(false), result);
                assert!(state.suppress_click);
            }

            let mut state = Motion::new(false);
            state.begin(pos(0.), false, start);
            state.drag(pos(31.), scale, rtl, false, at(start, 90));
            assert!(state.position.position > 0.5);
            state.drag(pos(-1.), scale, rtl, false, at(start, 180));
            assert!(state.position.position < 0.);
            assert_eq!(state.release(false), None);
            assert!(state.suppress_click);
        }
    }
}

#[test]
fn crossing_slop_interrupts_the_live_animation_and_cancel_returns_to_checked() {
    let start = Instant::now();
    let mut state = Motion::new(false);
    state.advance(true, false, start);
    state.begin(pointer(0., 0.), true, start);
    state.frame();
    state.advance(true, false, at(start, 48));
    let live = state.position.position;
    assert!(live > 0. && live < 0.5);
    state.drag(pointer(10., 0.), 1., false, false, at(start, 49));
    assert!((state.position.position - live - 0.1).abs() < 0.0001);
    assert_eq!(state.position.velocity, 0.);
    state.cancel();
    assert!(!state.held());
    assert!(state.suppress_click);
    assert!(state.pending.is_none());
    assert_eq!(state.release(true), None);
    for frame in 1..=100 {
        state.frame();
        state.advance(true, false, at(start, 50 + frame * 16));
    }
    assert_eq!(state.position.position, 1.);
}

#[test]
fn vertical_pan_keeps_the_down_point_and_forwards_every_phase_in_window_pixels() {
    let now = Instant::now();
    let start = pointer(25., 100.);
    for cancel in [false, true] {
        let mut state = Motion::new(false);
        state.begin(start, true, now);
        let pan = |phase, dy| Some(Pan { start, phase, dy });
        assert_eq!(
            state.drag(pointer(26., 82.), 1.25, false, false, at(now, 16)),
            pan(TouchPhase::Started, px(-18.))
        );
        assert!(!state.held());
        assert!(state.suppress_click);
        assert_eq!(
            state.drag(pointer(65., 90.), 1.25, false, false, at(now, 32)),
            pan(TouchPhase::Moved, px(8.))
        );
        let phase = if cancel {
            TouchPhase::Cancelled
        } else {
            TouchPhase::Ended
        };
        assert_eq!(state.end_pan(cancel), pan(phase, Pixels::ZERO));
        assert!(state.contact.is_none());
        assert_eq!(state.release(false), None);
        assert_eq!(state.position.position, 0.);
    }
}

#[test]
fn compact_hit_target_preserves_track_scale_and_reduced_motion_clamps_at_the_end() {
    let hit = Bounds::new(
        pointer(35., 48.),
        size(CONTROL_TOUCH_MIN_TARGET, CONTROL_TOUCH_MIN_TARGET),
    );
    let track = track_bounds(hit, px(16. * SHORT_LANDSCAPE_DENSITY));
    assert!(track.size.width < hit.size.width);
    assert_eq!(track.center(), hit.center());
    let scale = track.size.width / SWITCH_TRACK_WIDTH;
    assert!((scale - SHORT_LANDSCAPE_DENSITY).abs() < 0.0001);
    let now = Instant::now();
    let mut state = Motion::new(false);
    state.begin(pointer(0., 0.), true, now);
    state.drag(pointer(18. * scale, 0.), scale, false, true, at(now, 10));
    assert!((state.position.position - 0.5).abs() < 0.0001);
    state.drag(pointer(52., 48.), scale, false, true, at(now, 20));
    assert_eq!(state.position.position, 1.);
    assert_eq!(state.release(false), Some(true));
    assert!(!state.advance(true, true, at(now, 22)));
    assert_eq!(state.position.position, 1.);
    assert_eq!(state.jelly.position, 0.);
}

#[test]
fn tracker_bounds_the_sample_window_and_coalesces_batched_moves() {
    let start = Instant::now();
    let mut tracker = VelocityTracker::new(start);
    for ms in 1..=40 {
        tracker.push(at(start, ms), 10.);
        tracker.push(at(start, ms), ms as f32 * 0.25);
    }
    assert!((tracker.velocity() - 250.).abs() < 0.001);
    // A 41 ms gap discards the old stroke. At 201 ms the outlier at 81 ms
    // must also have left the window, despite all later gaps being only 40 ms.
    tracker.push(at(start, 81), -420.);
    tracker.push(at(start, 121), 62.);
    assert_eq!(tracker.velocity(), 0.);
    tracker.push(at(start, 161), 82.);
    tracker.push(at(start, 201), 102.);
    assert_eq!(tracker.velocity(), 500.);
}
