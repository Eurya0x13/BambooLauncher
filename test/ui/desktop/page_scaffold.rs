use super::*;

#[test]
fn activities_belong_to_the_rendered_page_and_keep_independent_progress() {
    let mut page = PageScaffold::new("mods", "Mods", SPACE_S4);
    page.add_activity(PageActivity::new(("lookup", 7usize), "Looking up source"));
    page.add_activity(
        PageActivity::new(("check", 2usize), "Checking 64/94").with_progress("Updates", 64, 94),
    );

    let activities = page.take_activities();
    assert_eq!(activities.len(), 2);
    assert_eq!(activities[0].meter, None);
    assert_eq!(activities[1].meter, Some(("Updates", 64. / 94.)));
    assert!(page.take_activities().is_empty());
    assert!(page.body_header.is_none());
    assert!(page.body.is_empty());
}

#[test]
fn unknown_total_has_no_meter_and_zero_completed_is_real_progress() {
    let meter = |done, total| {
        PageActivity::new("check", "Checking")
            .with_progress("Updates", done, total)
            .meter
    };
    assert_eq!(meter(0, 0), None);
    assert_eq!(meter(0, 94), Some(("Updates", 0.)));
    assert_eq!(meter(94, 94), Some(("Updates", 1.)));
    assert_eq!(meter(95, 94), Some(("Updates", 1.)));
}

#[test]
fn page_entries_start_on_render_and_do_not_replay_after_reducing_motion() {
    let motion = PageMotion::slide_from(SPACE_S3);
    let now = Instant::now() + PAGE_SLIDE;
    let entry = PageEntry::update(None, motion, now, false);

    assert_eq!(entry.sample(now), Some((SPACE_S3, 1.)));
    let later = now + TAB_SLIDE / 2;
    let redraw = PageEntry::update(Some(entry), motion, later, false);
    assert_eq!(redraw.sample(later), entry.sample(later));
    assert!(redraw.sample(later).unwrap().1 < 1.);
    let reduced = PageEntry::update(Some(redraw), motion, later, true);
    assert_eq!(reduced.sample(later), None);
    assert_eq!(
        PageEntry::update(Some(reduced), motion, later, false).sample(later),
        None
    );

    let motion = PageMotion::Forward;
    let main = PageEntry::update(None, motion, now, false);
    assert!(main.sample(now).unwrap().0 > Pixels::ZERO);
    assert!(main.sample(now + PAGE_SLIDE / 2).unwrap().1 < 0.1);
    assert_eq!(main.sample(now + PAGE_SLIDE), None);
}

#[test]
fn reversing_forward_into_back_keeps_horizontal_position_and_fade() {
    let start = Instant::now();
    let main = PageMotion::Forward;
    let first = PageEntry::update(None, main, start, false);
    let at = start + PAGE_SLIDE / 4;
    let back = PageEntry::update(Some(first), PageMotion::Back, at, false);
    assert_eq!(first.sample(at), back.sample(at));
    assert!(back.sample(at + PAGE_SLIDE / 2).unwrap().0 < Pixels::ZERO);
    assert_eq!(back.sample(at + PAGE_SLIDE), None);
}

#[test]
fn rapid_tab_switches_keep_position_until_settled() {
    let now = Instant::now();
    let first = PageEntry::update(None, PageMotion::between_tabs(0, 2), now, false);
    let halfway = now + TAB_SLIDE / 2;
    let rapid = PageEntry::update(Some(first), PageMotion::between_tabs(2, 1), halfway, false);

    assert_eq!(rapid.sample(halfway), first.sample(halfway));
    let end = halfway + TAB_SLIDE;
    assert_eq!(rapid.sample(end), None);
    let back = PageEntry::update(Some(rapid), PageMotion::between_tabs(1, 0), end, false);
    assert_eq!(back.sample(end), Some((-SPACE_S3, 1.)));
}

#[test]
fn landscape_reserves_the_cutout_once_on_either_edge() {
    use gpui_kit::px;
    let left = WorkspaceLayout::new(px(800.), px(360.), px(28.), px(0.), 1.);
    let right = WorkspaceLayout::new(px(800.), px(360.), px(0.), px(28.), 1.);
    assert!(left.compact && left.short);
    assert_eq!(left.width, px(772.));
    assert_eq!(right.width, left.width);
}

#[test]
fn compact_width_and_short_height_are_independent() {
    use gpui_kit::px;
    let phone = WorkspaceLayout::new(px(540.), px(360.), px(0.), px(0.), 1.);
    assert!(phone.compact && phone.short);
    let split = WorkspaceLayout::new(px(590.), px(440.), px(0.), px(0.), 1.);
    assert!(split.compact && !split.short);
    let tablet = WorkspaceLayout::new(px(840.), px(420.), px(0.), px(0.), 1.);
    assert!(tablet.compact && !tablet.short);
    assert_eq!(tablet.width, px(840.));
    let desktop = WorkspaceLayout::new(px(1280.), px(360.), px(0.), px(0.), 1.);
    assert!(desktop.short && desktop.compact);
    assert_eq!(desktop.width, px(1280.));
}

#[test]
fn workspace_reflows_when_insets_or_scale_change_without_a_resize() {
    use gpui_kit::px;

    let layout = |inset: f32, scale: f32| {
        WorkspaceLayout::new(px(880.), px(640.), px(inset), px(inset), scale)
    };
    assert!(!layout(20., 1.).compact);
    assert!(layout(21., 1.).compact);
    assert!(layout(0., 1.25).compact);
    assert!(!layout(0., 1.).compact);
}

#[test]
fn child_navigation_is_symmetric_and_respects_reduced_motion() {
    let now = Instant::now();
    let forward = PageEntry::update(None, PageMotion::Forward, now, false);
    let back = PageEntry::update(None, PageMotion::Back, now, false);

    let start = forward.sample(now).unwrap().0;
    assert!(start > Pixels::ZERO);
    assert_eq!(back.sample(now).unwrap().0, -start);

    for i in 0..100 {
        let at = now + PAGE_SLIDE * i / 100;
        let (x, fade) = forward.sample(at).unwrap();
        assert_eq!(back.sample(at), Some((-x, fade)));
        assert!((0.0..=1.0).contains(&fade));
        assert!(x >= -start * 0.06 && x <= start);
    }
    for entry in [forward, back] {
        assert_eq!(entry.sample(now + PAGE_SLIDE), None);
        assert_eq!(
            PageEntry::update(None, entry.motion, now, true).sample(now),
            None
        );
    }
}

#[test]
fn late_tab_switch_gets_its_own_motion_without_a_position_jump() {
    let start = Instant::now();
    let first = PageEntry::update(None, PageMotion::between_tabs(0, 1), start, false);
    let at = start + TAB_SLIDE * 9 / 10;
    let next = PageEntry::update(Some(first), PageMotion::between_tabs(1, 0), at, false);
    let displacement = next.sample(at).unwrap().0 - first.sample(at).unwrap().0;
    assert!(displacement.abs() < gpui_kit::px(0.00001));
    assert!(next.sample(start + TAB_SLIDE).is_some());
    assert_eq!(next.sample(at + TAB_SLIDE), None);
}

#[test]
fn page_navigation_stays_with_the_content_and_preserves_actions() {
    let mut page = PageScaffold::new("instance", "Instance", SPACE_S4).actions(div());
    assert!(page.back.is_none());
    page.place_back(Button::back("detail-back", "Instances"));
    assert_eq!(page.title.as_ref(), "Instance");
    assert!(page.back.is_some());

    page.subpage("Backups", Button::back("backups-back", "Worlds"));
    assert_eq!(page.title.as_ref(), "Backups");
    assert!(page.back.is_some());
    assert!(page.actions.is_some());
}

#[test]
fn child_reversals_keep_position_and_opacity_without_restarting_the_fade() {
    let start = Instant::now();
    let mut entry = PageEntry::update(None, PageMotion::Forward, start, false);
    for (ms, motion) in [
        (40, PageMotion::Back),
        (95, PageMotion::Forward),
        (165, PageMotion::Back),
    ] {
        let now = start + Duration::from_millis(ms);
        let before = entry.sample(now).unwrap();
        entry = PageEntry::update(Some(entry), motion, now, false);
        let after = entry.sample(now).unwrap();
        assert_eq!(before, after);
    }
    let halfway = start + Duration::from_millis(165) + PAGE_SLIDE / 2;
    let (offset, fade) = entry.sample(halfway).unwrap();
    assert!(offset < Pixels::ZERO);
    assert_eq!(fade, 0.);
    assert_eq!(entry.sample(halfway + PAGE_SLIDE / 2), None);
}

#[test]
fn reducing_motion_mid_reversal_does_not_replay_the_slide_when_reenabled() {
    let start = Instant::now();
    let forward = PageEntry::update(None, PageMotion::Forward, start, false);
    let back = PageEntry::update(
        Some(forward),
        PageMotion::Back,
        start + PAGE_SLIDE / 4,
        false,
    );
    let now = start + PAGE_SLIDE / 2;
    assert!(back.sample(now).is_some());
    let snap = PageEntry::update(Some(back), PageMotion::Back, now, true);
    assert_eq!(snap.sample(now), None);
    let redraw = PageEntry::update(Some(snap), PageMotion::Back, now, false);
    assert_eq!(redraw.sample(now), None);
}

#[test]
fn changing_page_depth_preserves_velocity_and_lands_once() {
    let start = Instant::now();
    let first = PageTurn::start(None, 16., start, PAGE_SLIDE);
    let delta = Duration::from_micros(50);
    let at = start + PAGE_SLIDE / 5;
    let next = PageTurn::start(Some(first), -12., at, TAB_SLIDE);
    let x = first.pose(at).unwrap().0;
    let before = x - first.pose(at - delta).unwrap().0;
    let after = next.pose(at + delta).unwrap().0 - x;

    assert_eq!(first.pose(at), next.pose(at));
    assert!((before - after).abs() < 0.0001);
    assert!(next.pose(at + TAB_SLIDE / 2).unwrap().0 < 0.);
    assert_eq!(next.pose(at + TAB_SLIDE), None);
    assert_eq!(
        PageTurn::start(None, 1., start, Duration::ZERO).pose(start),
        None
    );
}

#[test]
fn staged_panels_have_a_single_small_landing_and_no_idle_drift() {
    let mut crossed = false;
    for i in 0..=100 {
        let x = PageTurn::landing(i as f32 / 100.);
        assert!((-0.05..=1.).contains(&x));
        if crossed {
            assert!(x <= 0.);
        }
        crossed |= x < 0.;
    }
    assert!(crossed);
    assert_eq!(PageTurn::landing(1.), 0.);
}

#[test]
fn consecutive_forward_pages_keep_moving_but_redrawing_is_idle() {
    let start = Instant::now();
    let first = PageEntry::arrive(None, PageMotion::Forward, start);
    let at = start + PAGE_SLIDE / 3;
    let second = PageEntry::arrive(Some(first), PageMotion::Forward, at);
    assert_eq!(first.sample(at), second.sample(at));

    let end = at + PAGE_SLIDE;
    let redraw = PageEntry::update(Some(second), PageMotion::Forward, end, false);
    assert_eq!(redraw.sample(end), None);
    let third = PageEntry::arrive(Some(second), PageMotion::Forward, end);
    assert_eq!(third.sample(end), first.sample(start));
}

#[test]
fn keyed_navigation_only_starts_on_a_change_and_never_replays_a_reduced_turn() {
    let now = Instant::now();
    let stationary = |_| panic!("the selected page did not change");
    let first = PageTransition::select((1, None), 1, false, now, stationary);
    assert!(first.is_none());
    let main = PageMotion::Forward;
    let next = PageTransition::select((1, first), 2, false, now, |_| Some(main));
    assert_eq!(next.unwrap().sample(now), Some((gpui_kit::px(22.), 1.)));

    let at = now + PAGE_SLIDE / 3;
    let redraw = PageTransition::select((2, next), 2, false, at, stationary);
    let reverse = PageTransition::select((2, redraw), 1, false, at, |_| Some(PageMotion::Back));
    assert_eq!(reverse.unwrap().sample(at), next.unwrap().sample(at));

    let snapped = PageTransition::select((1, reverse), 1, true, at, stationary);
    assert!(PageTransition::select((1, snapped), 1, false, at, stationary).is_none());
    assert!(PageTransition::select((1, next), 3, false, at, |_| None).is_none());
}

#[test]
fn page_gutters_reflow_without_imposing_a_workspace_width() {
    use gpui_kit::px;

    for (width, height, compact) in [
        (800., 360., true),
        (360., 800., true),
        (600., 300., true),
        (848., 620., false),
    ] {
        let layout = WorkspaceLayout::new(px(width), px(height), px(0.), px(0.), 1.);
        assert_eq!(layout.width, px(width));
        assert_eq!(layout.compact, compact);
        let page = PageScaffold::new("responsive", "Page", REGULAR_PAGE_PADDING).in_workspace(
            layout,
            None,
            false,
            px(8.),
        );
        let gutter = if compact {
            COMPACT_PAGE_PADDING
        } else {
            REGULAR_PAGE_PADDING
        };
        assert_eq!(page.padding, gutter);
        assert_eq!(page.frame_width, None);
        assert_eq!(page.bottom_inset, px(8.));
        assert!(!page.fixed_body);
    }
}

#[test]
fn measured_gutter_survives_compact_layout_even_at_the_regular_default() {
    use gpui_kit::px;

    let layout = WorkspaceLayout::new(px(800.), px(360.), px(0.), px(0.), 1.);
    assert!(layout.compact);
    for initial in [Pixels::ZERO, REGULAR_PAGE_PADDING] {
        let page = PageScaffold::new("measured", "Page", initial)
            .gutter(REGULAR_PAGE_PADDING)
            .in_workspace(layout, None, false, px(8.));

        assert_eq!(page.padding, REGULAR_PAGE_PADDING);
        assert_eq!(page.body_bottom, initial);
        assert_eq!(page.bottom_inset, px(8.));
    }
}
