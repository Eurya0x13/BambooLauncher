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
    let now = Instant::now() + MOTION_PAGE;
    let entry = PageEntry::update(None, motion, now, false);
    assert_eq!(entry.remaining(now), 1.);
    let later = now + MOTION_NORMAL / 2;
    let redraw = PageEntry::update(Some(entry), motion, later, false);
    assert_eq!(redraw.remaining(later), 0.125);
    let reduced = PageEntry::update(Some(redraw), motion, later, true);
    assert_eq!(reduced.remaining(later), 0.);
    assert_eq!(
        PageEntry::update(Some(reduced), motion, later, false).remaining(later),
        0.
    );

    let main = PageEntry::update(None, PageMotion::MainPage, now, false);
    assert_eq!(main.offset, SPACE_S3);
    assert_eq!(main.remaining(now + MOTION_PAGE), 0.);
}

#[test]
fn rapid_tab_switches_keep_position_until_settled() {
    let now = Instant::now();
    let first = PageEntry::update(None, PageMotion::between_tabs(0, 2), now, false);
    let halfway = now + MOTION_NORMAL / 2;
    let rapid = PageEntry::update(Some(first), PageMotion::between_tabs(2, 1), halfway, false);
    assert_eq!(rapid.offset, SPACE_S3);
    assert_eq!(rapid.remaining(halfway), first.remaining(halfway));
    let end = now + MOTION_NORMAL;
    assert_eq!(rapid.remaining(end), 0.);
    let back = PageEntry::update(Some(rapid), PageMotion::between_tabs(1, 0), end, false);
    assert_eq!(back.offset, -SPACE_S3);
    assert_eq!(back.remaining(end), 1.);
}
