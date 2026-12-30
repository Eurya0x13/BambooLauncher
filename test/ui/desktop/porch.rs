// Representative generated landmarks include both mirror orientations, the arch,
// the campsite, obstructed lake views and the ruined grove.
fn gathering_worlds() -> impl Iterator<Item = World> {
    let seeds = [
        (2_232_237_635, 5),
        (2_802_362_286, 0),
        (4_112_119_562, 2),
        (3_929_271_828, 0),
        (204_429_183, 3),
        (3_041_712_678, 0),
        (1_936_384_585, 1),
        (1_401_181_143, 3),
        (3_668_339_987, 5),
        (683_129_967, 3),
        (147_926_525, 5),
        (2_415_085_369, 1),
        (1_051_969_053, 3),
        (129_488_694, 0),
    ];

    World::ALL.into_iter().chain(
        seeds
            .into_iter()
            .map(|(seed, biome)| World::Island { seed, biome }),
    )
}

#[test]
fn seats_stay_in_frame_from_panorama_to_porch() -> Result<()> {
    let mut seen = [false; 2];
    for world in gathering_worlds() {
        let mesh = PreparedMesh::new(world)?;
        let porch = mesh.porch.as_ref().unwrap();
        seen[porch.mirrored as usize] = true;
        assert!((6. ..=10.).contains(&porch.spacing));
        for logical in [[432., 310.], [802., 732.], [1110., 486.]] {
            let mut request = desktop_request();
            request.logical = logical;
            request.framing = Framing::Gathering;
            request.world = world;
            let mut width = 0.;
            for step in 0..=8 {
                let close = step as f32 / 8.;
                request.camera = porch.camera(close);
                let projection = request.project(
                    Default::default(),
                    &mesh.heights,
                    mesh.island.as_ref(),
                    Some(porch),
                );
                let group = projection.portrait.unwrap();
                assert!(group.spacing > width);
                width = group.spacing;
                for [x, y] in group.places {
                    assert!(x > 0. && x < logical[0], "{world:?} {x} {logical:?}");
                    assert!(y > 0. && y < logical[1], "{world:?} {y} {logical:?}");
                }
                if step == 8 {
                    let order = [3, 1, 0, 2, 4].map(|i| group.places[i][0]);
                    assert!(order.windows(2).all(|ab| ab[1] - ab[0] > width * 0.82));
                    assert!(group.places.iter().all(|p| p[1] > width * 1.7));
                }
            }
        }
    }
    assert_eq!(seen, [true; 2]);
    Ok(())
}

#[test]
#[ignore = "requires a desktop GPU"]
fn same_landmark_keeps_its_seats_across_light_and_world_changes() -> Result<()> {
    let mut renderer = Renderer::new_for_world(World::Spruce)?;
    let mut request = desktop_request();
    request.logical = [532., 406.];
    request.size = [532, 406];
    request.camera = Shot::Cabin.camera();
    request.framing = Framing::Gathering;
    for world in gathering_worlds() {
        request.world = world;
        request.night = 0.;
        let day = renderer.render(request)?;
        request.night = 1.;
        let night = renderer.render(request)?;
        let portrait = day.projection.portrait.unwrap();
        assert_eq!(night.projection.portrait, Some(portrait));
        assert_ne!(day.images[0].1, night.images[0].1);
        for [x, y] in portrait.places {
            let i = (y as usize * 532 + x as usize) * 4;
            assert_eq!(day.images[0].1[i + 3], 255, "{world:?} {x} {y}");
        }
        let plain = renderer.render(Request {
            framing: Framing::Landscape,
            ..request
        })?;
        assert!(plain.projection.portrait.is_none());
    }
    Ok(())
}

#[test]
#[ignore = "requires a desktop GPU"]
fn transparent_preset_previews() -> Result<()> {
    let mut renderer = Renderer::new_for_world(World::Spruce)?;
    let mut request = desktop_request();
    request.logical = [768., 720.];
    request.size = [1536, 1440];
    request.camera = Shot::Panorama.camera();
    request.framing = Framing::Cutout;
    let write = std::env::var_os("BAMBOO_BAKE_PREVIEWS").is_some();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/scene-assets");
    if write {
        std::fs::create_dir_all(&root)?;
    }

    for world in World::ALL {
        request.world = world;
        for light in ["light", "dark"] {
            request.night = f32::from(light == "dark");
            let result = renderer.render(request)?;
            let bgra = &result.images[0].1;
            let coverage = bgra.chunks_exact(4).filter(|px| px[3] > 0).count();
            assert!((300_000..1_900_000).contains(&coverage));

            if write {
                let name = format!("{}-{light}.bgra", world.key());
                std::fs::write(root.join(name), bgra)?;
            }
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires a desktop GPU"]
fn moving_fox_keeps_its_body_across_the_porch_cut_plane() -> Result<()> {
    let world = World::Island {
        seed: 791_233_956,
        biome: 4,
    };
    let mut renderer = Renderer::new_for_world(world)?;
    let mut request = Request {
        world,
        logical: [640., 580.],
        size: [640, 580],
        camera: Shot::Cabin.camera(),
        framing: Framing::Gathering,
        ..desktop_request()
    };

    // Follow the red fox through the windmill courtyard. The ground is opaque too,
    // so alpha alone cannot detect a torso disappearing while the paws remain.
    for step in 46..=50 {
        request.time = step as f32 * 0.5;
        let frame = renderer.render(request)?;
        let [x, y] = frame
            .projection
            .anchor(Shot::Fox)
            .unwrap()
            .map(|v| v as usize);
        let pixels = &frame.images[0].1;
        let mut fur = 0;
        for row in y - 32..y {
            let start = (row * 640 + x - 16) * 4;
            for bgra in pixels[start..start + 32 * 4].chunks_exact(4) {
                let [b, g, r] = [bgra[0], bgra[1], bgra[2]].map(f32::from);
                if r > 110. && r > g * 1.45 && r > b * 1.65 {
                    fur += 1;
                }
            }
        }
        assert!(fur > 400, "time {}s, only {fur} fox pixels", request.time);
    }
    Ok(())
}

fn animal_worlds() -> impl Iterator<Item = World> {
    // Bits 21..24 select the island layout. Vary the lower bits for different
    // animals, paths and mirror orientations within each layout.
    let islands = (0..8).flat_map(|layout| {
        (0..6).map(move |biome| World::Island {
            seed: (layout << 21) | (u32::from(biome) * 71_273 + 37),
            biome,
        })
    });
    // The six farm variants above all place pigs on the second path.
    let chickens = World::Island {
        seed: 4098,
        biome: 0,
    };
    World::ALL.into_iter().chain(islands).chain([chickens])
}

#[test]
#[ignore = "requires a desktop GPU"]
fn porch_cut_does_not_remove_moving_parts_on_any_layout() -> Result<()> {
    let mut renderer = Renderer::new_for_world(World::Spruce)?;
    for world in animal_worlds() {
        let mut request = Request {
            world,
            logical: [320., 256.],
            size: [320, 256],
            camera: Shot::Cabin.camera(),
            framing: Framing::Gathering,
            interactive: true,
            ..desktop_request()
        };
        let samples = request.samples();
        for time in [0., 3.5, 7., 13., 18.5, 23.5, 30., 38.] {
            request.time = time;
            let (changed, count, mut view) = renderer.prepare_frame(&mut request, samples)?;

            // Compare the same pose twice without static scenery. Widen the lens
            // to include trails that normally leave the close-up at either side.
            let mesh = &mut renderer.meshes[0].1;
            mesh.opaque_buckets.fill(0..0);
            mesh.foliage = 0..0;
            view.params[3] = [72., 72., 40., 0.];
            view.params[4] = [2. / 224., 2. / 180., 0., 0.];
            assert_ne!(view.params[0][3], 0.);
            assert!(!renderer.packed_joints.is_empty());
            let cut = renderer.render_prepared(request, samples, changed, count, view)?;

            view.params[0][3] = 0.;
            let full = renderer.render_prepared(request, samples, false, count, view)?;
            assert!(
                cut.images[0].1 == full.images[0].1,
                "foreground cut changed moving geometry at {time}s on {world:?}"
            );
        }
    }
    Ok(())
}
