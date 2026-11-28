use super::*;

#[test]
fn repeated_state_keeps_timing_and_reversal_starts_at_visible_value() {
    let start = Instant::now();
    for duration in [MOTION_FAST, MOTION_NORMAL] {
        let transition = Transition::settled(0., start).retarget(1., start, duration, false);
        let halfway = start + duration / 2;
        let unchanged = transition.retarget(1., halfway, duration, false);
        assert_eq!(unchanged.started, start);
        assert_eq!(unchanged.value(start + duration, duration), 1.);

        let reversed = unchanged.retarget(0., halfway, duration, false);
        assert_eq!(
            reversed.value(halfway, duration),
            unchanged.value(halfway, duration)
        );
        assert_eq!(reversed.value(halfway + duration, duration), 0.);

        let reduced = unchanged.retarget(0., halfway, duration, true);
        assert_eq!(reduced.value(halfway, duration), 0.);
    }
}
