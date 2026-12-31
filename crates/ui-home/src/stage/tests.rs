use super::*;

#[test]
fn market_cuts_directly_from_home_and_back() {
    let home = Placement::default();
    let market = Placement {
        market: true,
        full: true,
        ..home
    };
    let lounge = Placement {
        gathering: true,
        full: true,
        ..home
    };
    assert_eq!(Entry::for_surface(home, market, true, false), Entry::Direct);
    assert_eq!(Entry::for_surface(market, home, true, false), Entry::Direct);
    assert_eq!(
        Entry::for_surface(home, market, false, false),
        Entry::Direct
    );
    assert_eq!(
        Entry::for_surface(market, home, false, false),
        Entry::Poster
    );
    assert_eq!(
        Entry::for_surface(market, lounge, true, false),
        Entry::Dissolve
    );
    assert_eq!(
        Entry::for_surface(market, home, true, true),
        Entry::Dissolve
    );
}

#[test]
fn pointer_look_ignores_collapsed_windows_and_stops_at_the_edges() {
    use gpui_kit::{point, size};

    let p = point(px(40.), px(15.));
    assert_eq!(pointer_look(p, size(px(0.), px(30.))), None);
    assert_eq!(pointer_look(p, size(px(80.), px(0.))), None);
    assert_eq!(pointer_look(p, size(px(80.), px(30.))), Some([0., 0.]));
    assert_eq!(pointer_look(p, size(px(1.), px(1.))), Some([0.5, 0.5]));
}

#[test]
fn only_interactive_overviews_accept_passive_camera_motion() {
    let rig = Rig::default();
    let home = Placement {
        phone_home: true,
        ..Placement::default()
    };
    let library = Placement {
        overview_only: true,
        ..home
    };

    for preview in [home, library, Placement::default()] {
        assert!(preview.accepts_look(&rig));
        assert!(
            !Placement {
                paused: true,
                ..preview
            }
            .accepts_look(&rig)
        );

        let flight = Flight {
            slot: preview.home,
            phase: 0.5,
            phone_fit: 1.,
        };
        assert!(
            !Placement {
                flight: Some(flight),
                ..preview
            }
            .accepts_look(&rig)
        );
    }

    let market = Placement {
        market: true,
        full: true,
        ..home
    };
    assert!(!market.accepts_input());

    // Viewer, page backdrops (including launch panorama), multiplayer porch.
    for page in [
        Placement { full: true, ..home },
        Placement {
            full: true,
            backdrop: true,
            ..home
        },
        Placement {
            full: true,
            gathering: true,
            ..home
        },
    ] {
        assert!(!page.accepts_look(&rig));
    }
}

#[test]
fn manual_camera_and_locked_shots_reject_look_until_reset_lands() {
    let preview = Placement::default();
    let mut rig = Rig::default();
    rig.spin = true;
    assert!(!preview.accepts_look(&rig));
    rig.spin = false;
    rig.frozen = true;
    assert!(!preview.accepts_look(&rig));
    rig.frozen = false;

    for shot in [Shot::Fox, Shot::Pond, Shot::Cabin] {
        rig.view(shot);
        rig.advance(2., 0., false, false, false);
        assert!(!preview.accepts_look(&rig));
    }

    for drag in [false, true] {
        rig.view(Shot::Panorama);
        assert!(!preview.accepts_look(&rig));
        rig.advance(2., 0., false, false, false);
        assert!(preview.accepts_look(&rig));
        if drag {
            rig.drag(20., 4., false, preview.home, 0.03);
        } else {
            rig.magnify(1.2, [0.; 2], [0.; 2], true);
        }
        assert!(!preview.accepts_look(&rig));
    }
}

#[test]
fn home_intro_tracks_the_camera_and_settles_immediately_with_reduced_motion() {
    let seconds = crate::motion::SCENE_DURATION.as_secs_f32();
    for fps in [24, 60, 120] {
        let frames = (seconds * fps as f32).ceil() as usize;
        let mut intro = 0.;
        for _ in 0..frames {
            intro = advance_intro(intro, 1. / fps as f32, false);
        }
        assert!(intro > 0.9999);
    }
    assert_eq!(advance_intro(0., seconds * 0.5, false), 0.5);
    assert_eq!(advance_intro(0., 2., false), 1.);
    assert_eq!(advance_intro(0., 0.38, true), 0.5);
}

#[test]
fn desktop_panorama_uses_the_projection_fit_and_keeps_the_cursor_anchor() {
    for (width, height) in [(1440., 900.), (1280., 480.), (1920., 1080.)] {
        let slot = crate::layout::Layout::new(width, height, 1.).stage;
        assert_eq!(panorama_fit(slot, false), 1.);
        let anchor = [0.24, -0.16];
        assert_eq!(panorama_anchor(anchor, slot, false), anchor);
    }
}

#[test]
fn desktop_wheel_zoom_is_bounded_and_reversible() {
    assert!(wheel_scale(126.) < 1.1);
    assert!(wheel_scale(12.) < wheel_scale(36.));
    assert!((wheel_scale(-126.) * wheel_scale(126.) - 1.).abs() < 1e-6);

    let mut rig = Rig::default();
    rig.magnify(1.6, [0.3, 0.25], [0.; 2], false);
    rig.magnify(1., [-0.2, -0.3], [0.; 2], false);
    let camera = rig.advance(1., 0., true, true, false);
    assert_eq!(camera.pan, [0.; 2]);
}

#[test]
fn returning_from_full_view_keeps_the_shelf_off_the_island() {
    let mut transition = Reveal::settled(true);
    let home = Slot {
        width: 707.,
        height: 459.,
        ..Slot::default()
    };
    let wide = Slot {
        width: 1440.,
        height: 753.,
        ..Slot::default()
    };
    transition.change(false);
    transition.advance(
        crate::motion::SCENE_DURATION.as_secs_f32() * 0.75,
        home,
        wide,
    );
    assert_eq!(transition.home_visibility(), 0.);
    transition.advance(0.5, home, wide);
    assert_eq!(transition.home_visibility(), 1.);
}

#[test]
fn preview_grows_and_shrinks_on_the_same_clock() {
    let layout = crate::layout::Layout::new(1440., 900., 1.);
    let mut reveal = Reveal::default();
    let half = crate::motion::SCENE_DURATION.as_secs_f32() * 0.5;
    let step = |reveal: &mut Reveal| reveal.advance(half, layout.stage, layout.wide);

    reveal.change(true);
    let opening = step(&mut reveal);
    let open = step(&mut reveal);
    assert!(opening.1 < open.1 && open.1 < 1.);
    reveal.change(false);
    assert_eq!(step(&mut reveal), opening);
    assert_eq!(step(&mut reveal), (layout.stage, 1., [0.; 2]));
}

#[test]
fn panorama_fits_short_home_without_shrinking_tall_home() {
    assert!(
        panorama_fit(
            Slot {
                width: 616.,
                height: 350.,
                ..Default::default()
            },
            true
        ) < 0.5
    );
    assert_eq!(
        panorama_fit(
            Slot {
                width: 616.,
                height: 540.,
                ..Default::default()
            },
            true
        ),
        1.
    );
    let short = Slot {
        width: 616.,
        height: 350.,
        ..Default::default()
    };
    let fit = panorama_fit(short, true);
    let anchor = panorama_anchor([0.24, 0.], short, true);
    assert!((anchor[0] - 0.24 / fit).abs() < 1e-6);
    assert!((anchor[1] - (1. - fit) * 0.12 / fit).abs() < 1e-6);
}

#[test]
fn stationary_touch_release_keeps_the_last_camera_motion_and_its_age() {
    let start = gpui_kit::point(px(10.), px(20.));
    let now = Instant::now();
    let mut drag = Drag {
        start,
        last: start,
        stamp: now,
        pan: false,
        moved: false,
        shot: None,
    };
    let at = |ms| now + Duration::from_millis(ms);
    let moved = gpui_kit::point(px(40.), px(20.));
    assert_eq!(
        drag.sample(moved, at(20), px(5.)),
        Some((moved - start, 0.02))
    );
    assert_eq!(drag.sample(moved, at(24), px(5.)), None);
    assert_eq!(drag.sample(moved, at(150), px(5.)), None);
    assert_eq!(drag.stamp, at(20));
    assert_eq!(
        drag.sample(start, at(170), px(5.)),
        Some((start - moved, 0.15))
    );
}
