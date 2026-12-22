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
        assert_eq!(terrain::World::for_instance(Some(world.key()), None), world);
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

#[test]
fn scene_output_matches_snapped_destination_edges_at_fractional_scale() {
    let slot = motion::Slot {
        x: 8.39,
        y: 11.65,
        width: 659.3,
        height: 459.1,
    };

    for scale in [1., 1.25, 1.5, 1.75, 2.] {
        let [w, h] = slot.buffer(scale);
        let edge = |value: f32| (value * scale).round() as u32;
        assert_eq!(w, edge(slot.x + slot.width) - edge(slot.x));
        assert_eq!(h, edge(slot.y + slot.height) - edge(slot.y));
    }
}
