use super::layout::{CAMERA, FlightPose, Path};
use super::*;

#[test]
fn half_screen_scene_lists_keep_their_shared_split() {
    for scale in [0.875, 1., 1.2] {
        let width = BREAKPOINT_RESOURCE_WIDTH * scale;
        assert!(scene_list_fits(868. * scale, 1031. * scale, scale));
        assert!(scene_list_fits(width, 480. * scale, scale));
        assert!(!scene_list_fits(width - 1., 1031. * scale, scale));
        assert!(!scene_list_fits(868. * scale, 479. * scale, scale));
    }
}

#[test]
fn main_page_switches_skip_camera_flights_in_both_directions() {
    for route in [
        Route::Instances,
        Route::Resources,
        Route::Multiplayer,
        Route::Accounts,
        Route::Settings,
    ] {
        assert!(main_page_switch(Some(Route::Home), route));
        assert!(main_page_switch(Some(route), Route::Home));
        assert!(!main_page_switch(Some(route), route));
    }
    assert!(!main_page_switch(None, Route::Home));
    assert!(!main_page_switch(Some(Route::Home), Route::Launch(1)));
    assert!(!main_page_switch(Some(Route::Detail(1)), Route::Home));
}

#[test]
fn phone_fit_reverses_from_the_interrupted_camera() {
    let hero = Layout::new(773., 360., 1.).stage;
    let detail = Wings::new(773., 1.).slot(800., 360.);
    let path = Path {
        start: Some(hero),
        phone_fit: 1.,
    };
    let pose = path.sample(CAMERA / 2, true);
    let turn = pose.flight(detail, false);
    assert_eq!(turn.phone_fit, 0.5);
    assert!(path.sample(Duration::ZERO, true).content > 0.);
    assert_eq!(path.sample(Duration::from_millis(200), true).content, 1.);

    let back = Path {
        start: Some(turn.slot),
        phone_fit: turn.phone_fit,
    };
    let initial = back.sample(Duration::ZERO, true).flight(hero, true);
    assert_eq!(initial.slot, turn.slot);
    assert_eq!(initial.phone_fit, turn.phone_fit);
    assert_eq!(back.sample(CAMERA, true).flight(hero, true).phone_fit, 1.);
}

#[test]
fn side_panels_finish_with_the_camera_even_when_interrupted() {
    let mut slot = Slot {
        x: 450.,
        y: 140.,
        width: 450.,
        height: 370.,
    };

    for wings in [Wings::scene_list(1440., 1., false), Wings::new(1440., 1.)] {
        let end = wings.slot(1440., 900.);
        let path = Path {
            start: Some(slot),
            phone_fit: 0.,
        };
        assert_eq!(path.sample(Duration::ZERO, false).frame(end), slot);
        assert_eq!(path.sample(CAMERA - ENTRY, false).content, 0.);
        assert_eq!(path.sample(CAMERA - ENTRY / 2, false).content, 0.5);
        assert_eq!(path.sample(CAMERA, false).content, 1.);
        assert_eq!(path.sample(CAMERA, false).frame(end), end);

        slot = path.sample(CAMERA / 3, false).frame(end);
    }
}

#[test]
fn the_home_island_stays_inside_its_stage() {
    for (w, h) in [(946., 725.), (1280., 720.), (1440., 900.), (1920., 1080.)] {
        for scale in [1., 1.25, 1.5] {
            let layout = Layout::new(w * scale, h * scale, scale);
            let island = home_slot(layout);

            assert!(island.y >= layout.header - 0.01);
            assert!(island.y + island.height <= layout.header + layout.hero + 0.01);
            assert!(island.x + island.width <= layout.width - layout.inset + 0.01);
        }
    }
}

#[test]
fn island_follows_an_arc_without_resizing_even_when_reversed() {
    for (w, h) in [(1060., 1100.), (1440., 900.), (1920., 1080.)] {
        let home = home_slot(Layout::new(w, h, 1.));
        let library = Slot {
            x: 0.,
            y: home.y + 40.,
            ..home
        };
        let path = Path {
            start: Some(home),
            phone_fit: 0.,
        };
        let pose = path.sample(CAMERA / 2, false);
        let turn = pose.frame(library);
        let t = (turn.x - home.x) / (library.x - home.x);

        assert_eq!(library.span(), home.span());
        assert_eq!(turn.span(), home.span());
        for scale in [1., 1.25, 1.5, 2.] {
            assert_eq!(library.buffer(scale), home.buffer(scale));
            assert_eq!(turn.buffer(scale), home.buffer(scale));
        }
        assert!(turn.y > home.y + t * (library.y - home.y) + 20.);
        assert!(library.center()[0] * 2. >= library.span() - 0.01);
        let back = Path {
            start: Some(turn),
            phone_fit: 0.,
        };
        assert_eq!(back.sample(Duration::ZERO, false).frame(home), turn);
        assert_eq!(back.sample(CAMERA, false).frame(home), home);

        let reversed = back.sample(CAMERA / 4, false);
        let reference = FlightPose {
            movement: pose.movement * (1. - reversed.movement),
            ..pose
        }
        .frame(library);
        let point = reversed.frame(home);
        assert!((point.x - reference.x).abs() < 0.001);
        assert!((point.y - reference.y).abs() < 0.001);
    }
}

#[test]
fn market_and_lounge_leave_the_same_gap_at_every_scale() {
    for scale in [0.8, 1., 1.25, 1.5] {
        for (width, compact) in [(680., true), (900., true), (946., false), (1540., false)] {
            let w = width * scale;
            let chrome = Layout::new(w, 640. * scale, scale);
            let wings = Wings::scene_list(w, scale, compact);
            let market = wings.scene_slot(chrome);
            let lounge = AppShell::company_slot(wings, chrome);
            assert_eq!(market.width, lounge.width);
            assert_eq!(market.height, lounge.height);
            let gap = w - wings.inset - wings.right - market.x - market.width;
            assert!((gap - logical::SPACE_S7 * scale).abs() < 0.001);
            assert!(wings.right >= 315. * scale);
        }
    }
}

#[test]
fn the_whole_island_stands_beside_the_resource_list() {
    for (width, compact) in [
        (780., true),
        (946., false),
        (1180., false),
        (1440., false),
        (1920., false),
    ] {
        for scale in [1., 1.25, 1.5] {
            let (w, h) = (width * scale, 480. * scale);
            let wings = Wings::scene_list(w, scale, compact);
            let edge = w - wings.inset - wings.right;
            let slot = wings.scene_slot(Layout::new(w, h, scale));

            assert!(slot.width >= MEASURE_RESOURCE_SCENE_MIN * scale);
            assert!(slot.x >= wings.inset - 0.01);
            assert!(slot.x + slot.width <= edge + 0.01);
            assert!(wings.right >= 360. * scale);
            assert!(slot.y >= 0. && slot.y + slot.height <= h);
        }
    }
}

#[test]
fn launch_camera_tracks_the_inspector_above_the_progress_strip() {
    for (w, h) in [(540., 260.), (800., 360.), (1280., 720.)] {
        for scale in [0.8, 1., 1.25] {
            let mut wings = Wings::new(w * scale, scale);
            wings.left = 0.;
            let room = w - 2. * wings.inset / scale;
            let sheet = AppShell::launch_inspector_width(room) * scale;

            for shot in [Shot::Cabin, Shot::Panorama] {
                let mut last_x = w * scale;
                for amount in [0., 0.5, 1.] {
                    wings.right = sheet * amount;
                    let slot = wings.launch_slot(w * scale, h * scale, shot, amount);
                    assert_eq!(slot.width == slot.height, shot == Shot::Panorama);
                    let [x, y] = slot.center();

                    assert!(x > wings.inset && x < last_x);
                    assert!(x < w * scale - wings.right - wings.inset);
                    assert!(y > 0. && y < (h - 100.) * scale);
                    last_x = x;
                }
            }
        }
    }
}

#[test]
fn subject_stays_centered_between_panels() {
    type Split = fn(f32, f32) -> Wings;
    let pages: [Split; 2] = [Wings::new, |w, s| Wings::scene_list(w, s, false)];

    for (w, h) in [(1180., 640.), (1280., 720.), (1440., 900.), (2560., 1440.)] {
        for (scale, page) in [1., 1.25].into_iter().flat_map(|s| pages.map(|p| (s, p))) {
            let (w, h) = (w * scale, h * scale);
            let wings = page(w, scale);
            let slot = wings.slot(w, h);
            let start = wings.inset + wings.left;
            let end = w - wings.inset - wings.right;

            assert!(end - start >= 199. * scale);
            assert!((slot.center()[0] - (start + end) * 0.5).abs() < 0.1);
            assert!(slot.x <= 0.1 && slot.x + slot.width >= w - 0.1);
        }
    }
}
