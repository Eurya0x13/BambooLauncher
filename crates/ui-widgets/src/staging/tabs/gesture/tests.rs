use super::*;
use gpui_kit::{point, size};
use std::time::Duration;

fn pager(width: f32, scale: f32) -> Pager<4> {
    Pager {
        gesture: Rc::default(),
        scroll: Rc::default(),
        slots: Slots::new([60., 94., 212., 48.].map(|w| w * scale), width * scale),
        scale,
        selected: 1,
        position: 1.,
        shift: 0.,
        select: Rc::new(|_, _, _| unreachable!()),
    }
}

fn bounds(scale: f32) -> Bounds<Pixels> {
    Bounds::new(
        point(px(0.), px(0.)),
        size(px(414. * scale), px(44. * scale)),
    )
}

#[test]
fn measured_centers_round_trip_even_through_long_localized_labels() {
    for scale in [0.88, 1., 1.5] {
        let view = pager(480., scale);
        let slots = &view.slots;
        for step in 0..=24 {
            let page = step as f32 / 8.;
            assert!((slots.page(slots.center(page)) - page).abs() < 0.0001);
        }
        let at = point(px(slots.center(1.)), px(22. * scale));
        view.begin(at, false, Some(bounds(scale)), 0);
        let start = view.contact(true, false).unwrap();
        let dx = slots.center(2.) - slots.center(1.);
        view.update(start, dx * 0.5, 16_000_000);
        let drag = view.contact(true, false).unwrap();
        assert!((drag.position - 1.5).abs() < 0.0001);
        view.update(drag, dx, 16_000_000);
        let end = view.contact(true, false).unwrap();
        assert_eq!(end.target(scale, 20_000_000), Some(2));
        view.update(end, 0., 16_000_000);
        let back = view.contact(true, false).unwrap();
        assert_eq!(back.position, 1.);
        assert_eq!(back.target(scale, 20_000_000), None);
    }
}

#[test]
fn scrollable_labels_pan_while_the_underline_is_a_direct_handle() {
    let view = pager(220., 1.);
    let start = point(px(view.slots.center(1.)), px(22.));
    view.begin(start, false, Some(bounds(1.)), 0);
    let drag = view.contact(true, false).unwrap();
    view.update(drag, -300., 16_000_000);
    assert_eq!(view.scroll.handle().offset().x, px(-194.));
    let end = view.contact(true, false).unwrap();
    assert_eq!(end.target(1., 20_000_000), None);
    view.update(end, -148., 32_000_000);
    assert_eq!(view.scroll.handle().offset().x, px(-42.));
    view.begin(point(start.x, px(42.)), true, Some(bounds(1.)), 0);
    let drag = view.contact(true, true).unwrap();
    view.update(drag, -77., 16_000_000);
    let end = view.contact(true, true).unwrap();
    assert_eq!(end.target(1., 20_000_000), Some(0));
}

#[test]
fn vertical_drag_and_small_mouse_motion_do_not_change_selection() {
    let view = pager(400., 1.);
    for touch in [false, true] {
        view.begin(point(px(160.), px(90.)), touch, None, 0);
        let start = view.contact(false, touch).unwrap();
        for delta in [point(px(4.), px(1.)), point(px(3.), px(20.))] {
            assert_ne!(
                AxisDrag::dominant(delta, px(5.)),
                Some(AxisDrag::Horizontal)
            );
        }
        view.release_position(start, 90.);
        assert_eq!(
            view.contact(false, touch).unwrap().target(1., 20_000_000),
            None
        );
        view.gesture.clear();
    }
}

#[test]
fn a_long_touch_strip_keeps_native_inertia_except_on_the_underline() {
    let view = pager(220., 1.);
    let x = px(view.slots.center(1.));
    assert!(!view.begin(point(x, px(22.)), true, Some(bounds(1.)), 0));
    assert!(view.gesture.drag.get().is_none());
    assert!(view.begin(point(x, px(42.)), true, Some(bounds(1.)), 0));
    assert!(view.contact(true, true).is_some());
}

#[test]
fn page_swipe_follows_the_finger_then_commits_at_most_one_neighbor() {
    let view = pager(400., 1.);
    view.begin(point(px(300.), px(90.)), true, None, 0);
    let start = view.contact(false, true).unwrap();
    view.update(start, -100., 16_000_000);
    let mut drag = view.contact(false, true).unwrap();
    assert_eq!(drag.position, 1.25);
    assert_eq!(drag.target(1., drag.last), None);

    let next = drag.last + 25_000_000;
    drag.sample(-120., next);
    drag.position = view.slots.progress(&drag);
    assert_eq!(drag.target(1., next), Some(2));
    assert_eq!(drag.target(1., next + 120_000_000), None);
    drag.sample(-69., next + 18_000_000);
    drag.position = view.slots.progress(&drag);
    assert_eq!(drag.target(1., drag.last), None);

    drag.dx = 850.;
    drag.position = view.slots.progress(&drag);
    assert_eq!(drag.position, 0.);
    drag.dx = -850.;
    drag.position = view.slots.progress(&drag);
    assert_eq!(drag.position, 2.);
}

#[test]
fn cancelled_panel_pull_returns_from_the_shown_offset_and_can_be_interrupted() {
    let mut view = pager(440., 1.);
    let at = point(px(300.), px(200.));
    view.begin(at, true, None, 0);
    let start = view.contact(false, true).unwrap();
    view.update(start, -80., 16_000_000);
    let now = Instant::now();
    let (shown, _) = view.gesture.slide(1, 4, 1., now, false);
    assert!((-80.0..0.0).contains(&shown));

    view.gesture.clear();
    assert_eq!(view.gesture.slide(1, 4, 1., now, false), (shown, true));
    let turn = now + Duration::from_millis(50);
    let (shift, _) = view.gesture.slide(1, 4, 1., turn, false);
    assert!(shown < shift && shift < 0.);
    view.shift = shift;
    view.begin(at, false, None, 0);
    let interrupted = view.contact(false, false).unwrap();
    assert_eq!(interrupted.offset, shift);
    view.update(interrupted, 20., 16_000_000);
    assert!(view.gesture.slide(1, 4, 1., turn, true).0 > shift);
    view.gesture.clear();
    assert_eq!(view.gesture.slide(1, 4, 1., turn, true), (0., false));
}

#[test]
fn counted_labels_drag_across_the_same_gaps_as_the_painted_underlines() {
    let mut view = pager(411., 1.);
    view.slots = Slots::spaced([60., 108., 84., 153.], 411., 2.);
    assert_eq!(view.slots.extent, 411.);
    assert_eq!(view.slots.center(1.), 116.);
    let at = point(px(116.), px(20.));
    view.begin(at, false, Some(bounds(1.)), 0);
    let press = view.contact(true, false).unwrap();
    view.update(press, 98., 16_000_000);
    let drag = view.contact(true, false).unwrap();
    assert_eq!(drag.position, 2.);
    assert_eq!(drag.target(1., 20_000_000), Some(2));
}

#[test]
fn a_browse_drag_picks_up_the_visible_offset_and_survives_a_count_refresh() {
    let mut view = pager(220., 1.);
    view.pan(-40.);
    view.begin(point(px(107.), px(22.)), false, Some(bounds(1.)), 0);
    let press = view.contact(true, false).unwrap();
    assert!(!press.active);
    view.pan(-115.);
    view.update(press, -6., 16_000_000);
    assert_eq!(view.scroll.handle().offset().x, px(-121.));

    let drag = view.contact(true, false).unwrap();
    view.slots = Slots::new([60., 94., 128., 48.], 220.);
    assert!(drag.matches_strip(&view.slots, view.selected));
    assert!(!drag.matches_strip(&view.slots, 2));
    assert!(!drag.matches_strip(&Slots::new(view.slots.widths, 180.), view.selected));
    // The new right edge stops the strip at -110. The next 8px of reverse
    // movement must not fight a hidden 11px overshoot.
    view.scroll.handle().set_offset(point(px(-110.), px(0.)));
    view.refresh_strip();
    let drag = view.contact(true, false).unwrap();
    view.update(drag, 2., 16_000_000);
    assert_eq!(view.scroll.handle().offset().x, px(-102.));
}

#[test]
fn dragging_a_moving_underline_starts_at_the_shown_position() {
    let mut view = pager(220., 1.);
    view.begin(point(px(107.), px(42.)), false, Some(bounds(1.)), 0);
    let press = view.contact(true, false).unwrap();
    assert!(!press.active);
    view.position = 1.5;
    view.refresh_strip();
    let press = view.contact(true, false).unwrap();
    view.update(press, 7., 16_000_000);
    let drag = view.contact(true, false).unwrap();
    assert!((view.slots.center(drag.position) - view.slots.center(1.5) - 7.).abs() < 0.001);
    view.update(drag, -7., 16_000_000);
    let reversed = view.contact(true, false).unwrap();
    assert!((view.slots.center(reversed.position) - view.slots.center(1.5) + 7.).abs() < 0.001);

    view.slots.viewport = 480.;
    view.position = 1.;
    view.begin(point(px(260.), px(22.)), false, Some(bounds(1.)), 0);
    view.position = 1.5;
    view.refresh_strip();
    let label = view.contact(true, false).unwrap();
    view.update(label, 7., 16_000_000);
    assert_eq!(view.contact(true, false).unwrap().origin, 2.);
}

#[test]
fn numbered_pages_follow_a_swipe_and_clamp_both_ends() {
    let view = pager(400., 1.);
    view.begin(point(px(300.), px(90.)), false, None, 0);
    let mut drag = view.contact(false, false).unwrap();
    let slots = Slots::pages(18, 400.);
    drag.origin = 10.;
    drag.dx = -100.;
    assert_eq!(slots.progress(&drag), 10.25);
    drag.dx = -950.;
    assert_eq!(slots.progress(&drag), 11.);
    drag.origin = 17.;
    assert_eq!(slots.progress(&drag), 17.);
    drag.origin = 0.;
    drag.dx = 250.;
    assert_eq!(slots.progress(&drag), 0.);
}

#[test]
fn release_correction_updates_the_page_without_restarting_a_paused_fling() {
    let view = pager(400., 1.);
    view.begin(point(px(300.), px(90.)), true, None, 0);
    let start = view.contact(false, true).unwrap();
    view.update(start, -100., 16_000_000);
    let mut drag = view.contact(false, true).unwrap();
    let now = 150_000_000;
    drag.last = now - 120_000_000;
    drag.speed = -900.;
    view.release_position(drag, -108.);
    let end = view.contact(false, true).unwrap();
    assert_eq!(end.dx, -108.);
    assert_eq!(end.position, 1.27);
    assert_eq!(end.last, drag.last);
    assert_eq!(end.target(1., now), None);

    drag.last = now - 8_000_000;
    view.release_position(drag, -92.);
    let end = view.contact(false, true).unwrap();
    assert_eq!(end.target(1., now), Some(2));
}

#[test]
fn overshooting_either_edge_never_swallows_the_first_reverse_pixel() {
    let view = pager(220., 1.);
    view.begin(point(px(107.), px(22.)), false, Some(bounds(1.)), 0);
    for (dx, shown) in [(-300., -194.), (-299., -193.), (50., 0.), (49., -1.)] {
        let drag = view.contact(true, false).unwrap();
        view.update(drag, dx, drag.last + 16_000_000);
        assert_eq!(view.scroll.handle().offset().x, px(shown));
    }
}
