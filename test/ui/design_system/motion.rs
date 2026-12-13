use super::*;

#[test]
fn repeated_state_keeps_timing_and_reversal_starts_at_visible_value() {
    let start = Instant::now();
    let opening = Transition::settled(0., start).retarget(1., start, MOTION_NORMAL, false);
    let halfway = start + MOTION_NORMAL / 2;
    let unchanged = opening.retarget(1., halfway, MOTION_NORMAL, false);
    assert_eq!(unchanged.started, start);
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
