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
