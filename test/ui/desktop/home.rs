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

#[test]
fn camera_inertia_starts_only_after_pointer_release() {
    let slot = motion::Slot {
        x: 0.,
        y: 0.,
        width: 640.,
        height: 360.,
    };
    let mut rig = motion::Rig::default();
    rig.drag(42., 10., false, slot, 0.03);

    let held = rig.advance(0.016, 0., false, false, true);
    for _ in 0..60 {
        let still = rig.advance(0.016, 0., false, false, true);
        assert_eq!(held.yaw, still.yaw);
        assert_eq!(held.tilt, still.tilt);
    }

    let released = rig.advance(0.016, 0., false, false, false);
    assert!(released.yaw > held.yaw);
    rig.stop();
    assert_eq!(
        rig.advance(0.032, 0., false, false, false).yaw,
        released.yaw
    );
}

#[test]
fn camera_retargets_and_reduced_motion_reaches_the_same_pose() {
    let mut rig = motion::Rig::default();
    rig.view(terrain::Shot::Pond);
    let first = rig.advance(0.24, 0., true, false, false);
    rig.view(terrain::Shot::Cabin);
    let next = rig.advance(0., 0., true, false, false);
    assert!((first.zoom - next.zoom).abs() < 0.0001);
    assert!((first.yaw - next.yaw).abs() < 0.0001);
    assert_eq!(first.weights, next.weights);

    let end = rig.advance(2., 0., true, true, false);
    let goal = terrain::Shot::Cabin.camera();
    assert!((end.zoom - goal.zoom).abs() < 0.0001);
    assert_eq!(end.weights, goal.weights);
    assert!(!rig.moving(true));
}

#[test]
fn reversing_immersive_mode_retains_current_scale_and_center() {
    let layout = layout::Layout::new(1440., 900., 1., false);
    let mut reveal = motion::Reveal::default();
    reveal.change(true);
    let shown = reveal.advance(0.31, layout.stage, layout.wide);
    reveal.change(false);
    assert_eq!(reveal.advance(0., layout.stage, layout.wide), shown);
    assert_eq!(
        reveal.advance(1., layout.stage, layout.wide),
        (layout.stage, 1., [0.; 2])
    );
}

#[test]
fn scene_keys_and_posters_survive_old_and_new_instance_records() {
    let folder = std::path::Path::new("instances/legacy");
    let fallback = terrain::World::for_instance(None, Some(folder));
    assert_eq!(
        terrain::World::for_instance(Some("unknown"), Some(folder)),
        fallback
    );

    for world in terrain::World::ALL {
        assert_eq!(
            terrain::World::for_instance(Some(&world.key()), None),
            world
        );
        assert_eq!(world.step(-1).step(1), world);
        assert!(world.mesh().starts_with(&[0x1f, 0x8b]));
        for dark in [true, false] {
            for small in [true, false] {
                let image = image::load_from_memory(world.still(dark, small)).unwrap();
                assert!(image.width() > 64 && image.height() > 64);
                assert!(image.color().has_alpha());
            }
        }
    }
}

#[test]
fn scene_assets_match_the_renderer_layout() {
    use flate2::read::GzDecoder;
    use std::io::Read as _;

    let flora = include_bytes!("../../../crates/ui-home/assets/flora.rgba");
    assert_eq!(flora.len(), 16 * 16 * 13 * 4);

    for world in terrain::World::ALL {
        let mut bytes = Vec::new();
        GzDecoder::new(world.mesh())
            .read_to_end(&mut bytes)
            .unwrap();
        let faces = &bytes[36 * 36 + 288 * 288..];
        assert!(bytes.len() <= 2 << 20);
        assert!(!faces.is_empty());
        assert!(faces.len().is_multiple_of(21 * size_of::<f32>()));
        assert!(faces.chunks_exact(4).all(|bytes| {
            let coordinate = f32::from_le_bytes(bytes.try_into().unwrap());
            coordinate.is_finite()
        }));
    }
}

#[cfg(not(target_os = "android"))]
#[test]
fn scene_output_matches_explicit_image_size_at_fractional_scale() {
    let slot = motion::Slot {
        x: 8.39,
        y: 11.65,
        width: 659.3,
        height: 459.1,
    };

    for scale in [1., 1.25, 1.5, 1.75, 2.] {
        let translated = motion::Slot {
            x: -105.6,
            y: 273.57,
            ..slot
        };
        let expected = [slot.width, slot.height].map(|d| (d * scale - 0.5).ceil() as u32);
        assert_eq!(slot.buffer(scale), expected);
        assert_eq!(translated.buffer(scale), expected);
    }

    let half = motion::Slot {
        width: 707.5,
        height: 442.5,
        ..slot
    };
    assert_eq!(half.buffer(1.), [707, 442]);
}

#[test]
fn seeded_islands_are_stable_across_reloads_and_legacy_folders_are_distinct() {
    use std::path::Path;
    use terrain::World;

    for key in [
        "island-1-0-0",
        "island-1-4294967295-5",
        "island-1-1080021196-4",
    ] {
        let world = World::for_instance(Some(key), None);
        assert_eq!(world.key(), key);
        assert_eq!(
            World::for_instance(Some(key), Some(Path::new("renamed"))),
            world
        );
    }

    for invalid in [
        "island-1-4-6",
        "island-2-1-1",
        "island-1-9",
        "island-1-0-1-extra",
    ] {
        assert_eq!(World::for_instance(Some(invalid), None), World::default());
    }

    let mut forms = std::collections::HashSet::new();
    for i in 1..=32 {
        let name = format!("instance-{i:05}");
        let world = World::for_instance(None, Some(Path::new(&name)));
        let World::Island { seed, .. } = world else {
            panic!("missing generated island")
        };
        forms.insert((seed >> 21) & 7);
        assert_eq!(
            World::for_instance(None, Some(&Path::new("other").join(name))),
            world
        );
    }

    assert!(forms.len() >= 6);
}

#[test]
fn generated_geometry_preserves_routes_and_survives_poster_requests() {
    use terrain::generator::{field, paint, poster};

    let checksum = |bytes: &[u8]| {
        bytes.iter().fold(2166136261u32, |n, b| {
            (n ^ u32::from(*b)).wrapping_mul(16777619)
        })
    };

    // The mobile geometry retains the original demo. Desktop porches change
    // both versions of the mesh and the poster, but never the animals' routes.
    let seeds = [
        (0, 0, 2965992422),
        (134295341, 1, 1722259042),
        (268590682, 2, 2970229291),
    ];
    #[cfg(target_os = "android")]
    let geometry = [
        (1144581231, 131003228, 3706060694),
        (140893628, 2671527361, 244269265),
        (4033218468, 2735121458, 1861755557),
    ];
    #[cfg(not(target_os = "android"))]
    let geometry = [
        (1818592339, 4166050586, 2691326182),
        (395413946, 1219556185, 1665289233),
        (1207463551, 768252397, 3732801628),
    ];

    for ((seed, biome, routes), (baseline, faces, closeup)) in seeds.into_iter().zip(geometry) {
        let original = terrain::generator::original(seed, biome);
        assert_eq!(checksum(&original.faces), baseline);

        let sample = field(seed, biome);
        assert_eq!(checksum(&sample.faces), faces);
        assert_eq!(checksum(&sample.routes), routes);
        let large = paint(seed, biome, true, true);
        assert_eq!(large.dimensions(), (768, 720));
        assert_eq!(checksum(&large), closeup);

        let night = poster(seed, biome, true);
        let day = poster(seed, biome, false);
        assert_ne!(day, night);
        assert_eq!(day.dimensions(), (384, 360));
        let replay = field(seed, biome);
        assert_eq!(checksum(&replay.faces), faces);
        assert_eq!(checksum(&replay.routes), routes);
    }
}

#[test]
fn slot_clip_and_capped_buffer_stay_aligned_within_budget() {
    let overscanned = motion::Slot {
        x: 0.,
        y: 0.,
        width: 2200.,
        height: 1080.,
    };
    let clipped = overscanned.clip([1920., 1080.]);
    assert_eq!(clipped.x, 0.);
    assert_eq!(clipped.y, 0.);
    assert_eq!(clipped.width, 1920.);
    assert_eq!(clipped.height, 1080.);

    let shifted = motion::Slot {
        x: -240.,
        y: 0.,
        width: 2160.,
        height: 1080.,
    }
    .clip([1920., 1080.]);
    assert_eq!(shifted.x, 0.);
    assert_eq!(shifted.width, 1920.);

    assert_eq!(clipped.buffer(1.), [1920, 1080]);
    assert_eq!(shifted.buffer(1.), clipped.buffer(1.));
    let [w, h] = clipped.buffer(2.);
    assert!(w * h <= 2_602_000);

    for scale in [1.0, 1.5, 2.0] {
        let [w, h] = clipped.buffer_pingpong(scale);
        assert!(w <= 1024 && h <= 512);
        assert_eq!(w % 64, 0);
    }
}
