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
    let now = Instant::now() + MOTION_PAGE_FADE;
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
    assert_eq!(main.offset, Pixels::ZERO);
    assert_eq!(main.remaining(now + MOTION_PAGE_FADE / 4), 0.84375);
    assert_eq!(main.remaining(now + MOTION_PAGE_FADE / 2), 0.5);
    assert_eq!(main.remaining(now + MOTION_PAGE_FADE * 3 / 4), 0.15625);
    assert_eq!(main.remaining(now + MOTION_PAGE_FADE), 0.);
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

#[test]
fn landscape_reserves_the_cutout_once_on_either_edge() {
    use gpui_kit::px;
    let left = WorkspaceLayout::new(px(800.), px(360.), px(28.), px(0.), true);
    let right = WorkspaceLayout::new(px(800.), px(360.), px(0.), px(28.), true);
    assert!(left.compact && left.short);
    assert_eq!(left.sidebar, px(172.));
    assert_eq!(left.width, px(628.));
    assert_eq!(right.width, left.width);
    assert!(!left.stack_overview(1.));
    assert!(!left.stack_account(1.));
    assert!(left.stack_overview(1.1));
    assert!(left.stack_account(1.25));
}

#[test]
fn small_landscape_can_stack_independently_of_header_height() {
    use gpui_kit::px;
    let phone = WorkspaceLayout::new(px(640.), px(360.), px(0.), px(0.), true);
    assert!(phone.stack_overview(1.) && phone.stack_account(1.));
    let split = WorkspaceLayout::new(px(720.), px(440.), px(0.), px(0.), true);
    assert!(split.compact && !split.short);
    assert!(split.stack_overview(1.));
    assert!(!split.stack_account(1.));
    let tablet = WorkspaceLayout::new(px(840.), px(420.), px(0.), px(0.), true);
    assert!(!tablet.compact && !tablet.short);
    assert_eq!(tablet.sidebar, SHELL_SIDEBAR_WIDTH);
    let desktop = WorkspaceLayout::new(px(1280.), px(360.), px(0.), px(0.), false);
    assert!(!desktop.short && !desktop.compact);
    assert_eq!(desktop.sidebar, SHELL_SIDEBAR_WIDTH);
}

#[test]
fn child_navigation_is_symmetric_and_respects_reduced_motion() {
    let now = Instant::now();
    let forward = PageEntry::update(None, PageMotion::Forward, now, false);
    let back = PageEntry::update(None, PageMotion::Back, now, false);

    assert_eq!(forward.offset, gpui_kit::px(12.));
    assert_eq!(back.offset, -forward.offset);

    for entry in [forward, back] {
        assert_eq!(entry.remaining(now + MOTION_PAGE_SLIDE / 2), 0.5);
        assert_eq!(entry.remaining(now + MOTION_PAGE_SLIDE), 0.);
        assert_eq!(
            PageEntry::update(None, entry.motion, now, true).remaining(now),
            0.
        );
    }
}

#[test]
fn late_tab_switch_gets_its_own_motion_without_a_position_jump() {
    let start = Instant::now();
    let first = PageEntry::update(None, PageMotion::between_tabs(0, 1), start, false);
    let at = start + MOTION_NORMAL * 9 / 10;
    let next = PageEntry::update(Some(first), PageMotion::between_tabs(1, 0), at, false);
    let slide = next.interrupted.unwrap();

    assert_eq!(slide.sample(at), Some(first.offset * first.remaining(at)));
    assert!(next.remaining(start + MOTION_NORMAL) > 0.);
    assert_eq!(next.remaining(at + MOTION_NORMAL), 0.);
}

#[test]
fn resource_panes_use_available_width_and_ui_scale_on_android() {
    use gpui_kit::px;

    for (left, right) in [(28., 0.), (0., 28.)] {
        let layout = WorkspaceLayout::new(px(800.), px(360.), px(left), px(right), true);
        assert!(layout.single_pane_resources(1.));
    }
    let wide = WorkspaceLayout::new(px(900.), px(360.), px(0.), px(0.), true);
    assert!(!wide.single_pane_resources(1.));
    assert!(wide.single_pane_resources(1.1));
    let desktop = WorkspaceLayout::new(px(1280.), px(480.), px(0.), px(0.), false);
    assert!(!desktop.single_pane_resources(1.5));
}

#[test]
fn top_level_pages_keep_their_heading_and_brand() {
    let mut page = PageScaffold::new("accounts", "Accounts", SPACE_S4);
    assert!(page.take_topbar_back(true).is_none());
    assert!(page.has_heading());
    assert_eq!(page.title.as_deref(), Some("Accounts"));
}

#[test]
fn child_heading_and_back_action_move_together_only_on_android() {
    let mut page = PageScaffold::new("skins", "Skins", SPACE_S4);
    page.place_back(Button::back("skins-back", "Accounts"));
    assert!(page.take_topbar_back(false).is_none());
    assert!(page.back.is_some());
    assert!(page.has_heading());

    let (_, title) = page.take_topbar_back(true).unwrap();
    assert_eq!(title.as_ref(), "Skins");
    assert!(!page.has_heading());
    assert!(page.take_topbar_back(true).is_none());
}

#[test]
fn nested_page_replaces_the_parent_link_but_preserves_its_toolbar_actions() {
    let mut page = PageScaffold::new("instance", "Instance", SPACE_S4).actions(div());
    page.place_back(Button::back("detail-back", "Instances"));
    page.subpage("Backups", Button::back("backups-back", "Worlds"));

    let (_, title) = page.take_topbar_back(true).unwrap();
    assert_eq!(title.as_ref(), "Backups");
    assert!(page.has_heading());
    assert!(page.actions.is_some());
    assert!(page.back.is_none());
}
