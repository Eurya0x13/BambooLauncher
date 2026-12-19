use super::*;

#[test]
fn repeated_taps_only_block_the_animating_tile() {
    let start = Instant::now();
    let press = Some((1, start));
    let halfway = start + MOTION_PAGE / 2;

    assert_eq!(active_tile_press(None, 1, start), None);
    assert_eq!(active_tile_press(press, 1, start), Some(Duration::ZERO));
    assert_eq!(active_tile_press(press, 1, halfway), Some(MOTION_PAGE / 2));
    assert_eq!(active_tile_press(press, 2, halfway), None);
    assert_eq!(active_tile_press(press, 1, start + MOTION_PAGE), None);
}
