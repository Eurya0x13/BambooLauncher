use super::*;

// A bridge with non-grid-aligned banks and a turtle crossing to sand.
fn reflected_crossing() -> Colony {
    let mut values = [0.; 43];
    values[12] = 3.;
    values[19] = 1.;
    values[25..29].copy_from_slice(&[73., 66., 29., 5.]);
    values[33] = 14.;

    let mut paths = [0; 1376];
    paths[..16].copy_from_slice(&[3, 1, 12, 0, 30, 66, 25, 1, 73, 66, 29, 0, 118, 66, 25, 3]);
    paths[40..56].copy_from_slice(&[3, 1, 12, 0, 21, 30, 15, 0, 36, 30, 15, 0, 64, 30, 19, 0]);
    for (i, height) in paths[80..].iter_mut().enumerate() {
        *height = if i >= 36 * 12 {
            25
        } else if i % 36 < 11 {
            15
        } else {
            19
        };
    }

    Colony::new(12345, 0, &values, &paths, &[0; 20736])
}

fn close(actual: &[f32], expected: V3) {
    for (x, y) in actual.iter().zip(expected) {
        assert!((x - y).abs() < 0.001, "{actual:?} != {expected:?}");
    }
}

#[test]
fn breathing_keeps_the_pivot_and_turned_faces_do_not_disappear() {
    let e = Expression {
        breath: 0.055,
        squash: 0.12,
        ..Expression::default()
    };
    let torso = Joint::ROOT.torso(e, -2.);
    close(&torso.point(v(0., 0., -2.)), [0., 0., -2.]);

    // At a glancing angle the scaled X axis and the face normal can point
    // to different sides of the view plane. Keep the near face.
    let chin = torso.child(v(0., 0., 0.), 0., PI / 4., 0.);
    let view = [0.72, 0., -0.69];
    let mut out = Vec::new();
    chin.emit(&mut out, [0.; 3], [2.; 3], OAT, view, (1., 1.));
    close(&out[0][..3], chin.point([1., -1., -1.]));
}

#[test]
fn night_transition_walks_forward_without_reverse_skating() {
    let island = reflected_crossing();
    let path = island.track.as_ref().unwrap();
    let mut directions = [false; 2];
    for sample in 0..60 {
        let t = sample as f32 * 0.73;
        let first = path.walk(t);
        let dx = path.walk(t + 0.01).x - first.x;
        if dx.abs() < 0.03 {
            continue;
        }

        directions[usize::from(dx > 0.)] = true;
        let mut brain = WorldBrain::step_deterministic(12345, t);
        let mut prev = first.x;
        for i in 1..=300 {
            let clock = t + i as f32 / 60.;
            brain.tick(clock, Default::default(), 1., Some(&island), false);
            let at = brain.clock(Actor::Lead);
            let turn = brain.turn(Actor::Lead);
            let step = path.return_home(at, turn);
            assert!((step.x - prev) * dx.signum() >= -0.001);
            assert!((step.x - prev).abs() < 0.8);
            if turn > 0. {
                assert_eq!(step.hop, 0.);
                assert!(step.climbing.abs() < 0.01);
            }
            prev = step.x;
        }

        let parked = brain.clock(Actor::Lead);
        let nap = path.return_home(parked, brain.turn(Actor::Lead));
        assert_eq!(brain.turn(Actor::Lead), 1.);
        assert!((nap.yaw - path.walk(parked).yaw - PI).abs() < 0.001);
        for i in 1..=35 {
            brain.tick(
                t + 5. + i as f32 / 60.,
                Default::default(),
                0.,
                Some(&island),
                false,
            );
            assert_eq!(brain.clock(Actor::Lead), parked);
        }
        for i in 36..=48 {
            brain.tick(
                t + 5. + i as f32 / 60.,
                Default::default(),
                0.,
                Some(&island),
                false,
            );
        }
        assert!(brain.clock(Actor::Lead) > parked);
    }

    assert_eq!(directions, [true, true]);
}

#[test]
fn a_turtle_stops_at_the_first_level_bank_in_both_directions() {
    use crate::terrain::generator;

    for (seed, biome, moment) in [(2856948336, 5, 38.97), (2286823685, 0, 10.89)] {
        let (island, ..) = generator::field(seed, biome).geometry(seed, biome);
        let path = island.colony.visit.as_ref().unwrap();
        let stop = path.rest_time(moment);
        let step = path.walk(stop);
        assert!(
            stop > moment && stop < moment + 3.,
            "seed {seed}, stop {stop}"
        );
        assert_eq!(step.hop, 0.);
        assert!(step.climbing.abs() < 0.01);
        assert!((step.z - f32::from(step.ground)).abs() < 0.02);
    }
}

#[test]
fn poke_interaction_decays_cleanly_and_stays_in_corridor() {
    use crate::terrain::{Interaction, Shot};

    let colony = reflected_crossing();
    let light = LightField::from_faces(&[]);
    let mut quads = Vec::new();
    let path = colony.track.as_ref().unwrap();
    let time = (0..3000)
        .map(|i| i as f32 * 0.05)
        .find(|&clock| {
            let step = path.walk(clock);
            step.drive > 0.8 && step.x < 38. && step.z == 25. && step.hop == 0.
        })
        .unwrap();
    let initial = colony.pose(time, 0., 0.).shadows[0];
    let mut brain = WorldBrain::step_deterministic(12345, time);
    let input = Interaction {
        attention: Some(Shot::Fox),
        poke: Some((Shot::Fox, 31)),
        viewer_dir: [0.53, -0.6, 0.4],
        ..Default::default()
    };
    let mut airborne = false;
    let mut jumps = 0;
    for i in 0..=150 {
        let time = time + i as f32 / 60.;
        brain.tick(time, input, 0., Some(&colony), false);
        let pose = Animals {
            quads: &mut quads,
            world: World::Island {
                seed: 12345,
                biome: 0,
            },
            time,
            light: &light,
            brain: &mut brain,
        }
        .pose([0., 0., -1.], Some(&colony));
        let [x, y, z] = pose.shadows[0];
        assert_eq!(colony.corridor(x, y), 2);
        assert!(colony.near_feet(x, y, z));
        assert!(quads.iter().flatten().all(|v| v.is_finite()));
        if i <= 60 {
            close(&pose.shadows[0], initial);
            // During anticipation one diagonal pair may still be finishing a stride.
            // A jump starts only when all four soles leave the support plane.
            let soles = (0..4).map(|leg| quads[(4 + leg * 3) * 3 + 2][2]);
            let bottom = soles.fold(f32::INFINITY, f32::min);
            assert!(bottom >= 25.);
            let up = bottom > 25.1;
            jumps += usize::from(up && !airborne);
            airborne = up;
        }

        let n = quads.len();
        brain.emit(&mut quads, [1., 0., 0.], [0., 0., 1.]);
        assert!(quads.len() <= n + 48);
        if i == 150 {
            assert_eq!(quads.len(), n);
        }
    }
    assert_eq!(jumps, 2);
    assert!(brain.clock(Actor::Lead) > time + 1.);
}

#[test]
fn touching_a_jumping_animal_does_not_freeze_it_in_midair() {
    use crate::terrain::{Interaction, Shot};

    let island = reflected_crossing();
    let path = island.track.as_ref().unwrap();
    let start = (1..1000)
        .map(|i| i as f32 / 30.)
        .find(|&time| path.walk(time).hop > 0.7)
        .unwrap();
    let mut brain = WorldBrain::step_deterministic(42, start);
    let input = Interaction {
        poke: Some((Shot::Fox, 1)),
        ..Default::default()
    };
    let mut landed = false;
    for tick in 1..=180 {
        let before = brain.clock(Actor::Lead);
        brain.tick(start + tick as f32 / 60., input, 0., Some(&island), false);
        if path.walk(before).hop == 0. {
            landed = true;
            break;
        }
        assert!(brain.clock(Actor::Lead) > before);
    }
    assert!(landed);
}

#[test]
fn bridge_corridor_tracks_the_reflected_deck_and_bank() {
    let colony = reflected_crossing();
    assert_eq!(colony.corridor(78., 71.), 2);
    assert!(colony.near_feet(78., 71., 29.));
    assert!(!colony.near_feet(78., 71., 20.));
    assert_eq!(colony.corridor(36., 66.), 0);

    let mut quads = Vec::new();
    let pose = colony.draw(3.4, 0.76, 0.45, &mut quads);
    close(&pose.fox, [78., 41.27283, 29.87562]);
    close(&pose.shadows[0], [78., 41.27283, 25.]);
    close(&quads[0][..3], [80.047676, 38.37576, 29.75233]);
}

#[test]
fn turtle_front_paddle_clears_sand_before_water_shadow_fades() {
    let colony = reflected_crossing();
    let mut quads = Vec::new();
    let pose = colony.draw(9.96, 0.76, 0.45, &mut quads);
    close(&pose.duck, [114., 103.3623, 18.80976]);
    close(&pose.shadows[2], [114., 103.3623, 16.87891]);
    close(&pose.shadows[3], [114., 103.3623, 15.]);
    assert_eq!(quads.len(), 159);
    close(&quads[156][..3], [111.58543, 100.45248, 19.06547]);

    let sampled = colony.pose(9.96, 0.76, 0.45);
    assert_eq!(sampled.shadows, pose.shadows);
    assert_eq!(sampled.duck, pose.duck);
}

#[test]
fn jaw_clears_diagonal_step_before_shell_reaches_it() {
    // Beach route and the last two sand terraces from island 3293958051.
    let packet = [
        5, 2, 8, 0, 95, 20, 15, 5, 102, 29, 15, 5, 112, 42, 16, 4, 118, 54, 18, 0, 124, 69, 20, 3,
    ];
    let heights = std::array::from_fn(|i| match (i % 36, i / 36) {
        (32.., 14) | (30.., 15) | (_, 16..) => 20,
        (_, 12..) => 18,
        (_, 8..) => 16,
        _ => 15,
    });
    let path = Path::new(&heights, None, &packet, 14, 3293958051, 40, 0.).unwrap();
    let habitat = wild::habitat(&[0.; 43], 3);
    let mut quads = Vec::new();
    let mut crossed = false;

    for tick in 1900..1940 {
        let time = tick as f32 / 60.;
        let m = Motion {
            path: &path,
            step: path.walk(time),
        };
        quads.clear();
        let mut rig = Rig {
            view: v(0., 0., -1.),
            quads: Some(&mut quads),
            ..Rig::default()
        };
        rig.coast(&habitat, time + 1.056, &m, false);

        // Looking up, the third face on the jaw box is the underside.
        let jaw = quads[13 * 3 + 2];
        for u in [0., 1.] {
            for w in [0., 0.5, 1.] {
                let [x, y, z]: V3 =
                    std::array::from_fn(|k| jaw[k] + u * jaw[k + 4] + w * jaw[k + 7]);
                if path.surface(x, y) == 20 {
                    crossed = true;
                    assert!(z >= 20., "jaw at {x}, {y}, {z} at {time}s");
                }
            }
        }
    }
    assert!(crossed);
}

#[test]
fn sheep_keeps_a_hoof_planted_down_a_diagonal_riser() {
    // Valley 3697686862, reduced to the bridge and the eastern stair.
    let packet = [
        7, 3, 7, 0, 24, 56, 32, 1, 34, 68, 28, 0, 48, 68, 29, 0, 64, 68, 29, 4, 80, 68, 29, 0, 94,
        68, 28, 0, 106, 58, 32, 3,
    ];
    let heights = std::array::from_fn(|i| {
        let x = i % 36;
        let y = i / 36;
        if x >= 24 + y.saturating_sub(14).min(3) {
            32
        } else {
            28
        }
    });
    let deck = Some([64., 68.]);
    let path = Path::new(&heights, deck, &packet, 4, 3697686862, 0, 0.).unwrap();
    let mut values = [0.; 43];
    values[19] = 1.;
    let a = wild::habitat(&values, 4);
    let mut quads = Vec::new();

    for tick in 2300..2370 {
        let t = tick as f32 / 60.;
        let m = Motion {
            path: &path,
            step: path.walk(t),
        };
        quads.clear();
        let mut rig = Rig {
            view: v(0., 0., -1.),
            quads: Some(&mut quads),
            ..Rig::default()
        };
        rig.walker(&a, t + 3.136, 4, &m, 0.81);

        // Each of the four legs ends in a flat hoof. The closest point
        // must touch one terrace even while the other legs are in swing.
        let mut gap = f32::INFINITY;
        for leg in 0..4 {
            let sole = quads[(4 + leg * 3) * 3 + 2];
            for u in [0., 0.5, 1.] {
                for w in [0., 0.5, 1.] {
                    let [x, y, z]: V3 =
                        std::array::from_fn(|k| sole[k] + u * sole[k + 4] + w * sole[k + 7]);
                    let [x, y, _] = a.point(x, y, z);
                    gap = gap.min(z - path.surface(x, y) as f32);
                }
            }
        }

        assert!((-0.01..0.22).contains(&gap), "gap {gap} at {t}s");
    }
}

#[test]
fn sheep_transfers_weight_from_bridge_to_bank() {
    // Valley 2254644130. The hoof has passed the edge of the planks
    // before the diagonal pair starts its return swing.
    let packet = [
        7, 3, 7, 0, 25, 49, 32, 1, 35, 60, 28, 0, 49, 60, 29, 0, 65, 60, 29, 4, 81, 60, 29, 0, 95,
        60, 28, 0, 107, 44, 32, 3,
    ];
    let heights = std::array::from_fn(|i| {
        let x = i % 36;
        let y = i / 36;
        if x < (21 - y.min(15)).min(9) {
            32
        } else if x == 10 && (13..=16).contains(&y) {
            29
        } else {
            28
        }
    });
    let deck = Some([65., 60.]);
    let path = Path::new(&heights, deck, &packet, 4, 2254644130, 0, 0.).unwrap();
    let m = Motion {
        path: &path,
        step: path.walk(33.2),
    };
    let rear = m.foothold(0.81, v(-3.1, -2.046, 3.8), 0., 0., 1.5);
    let sole = m.z + 0.81 * rear[2];

    assert!((28.0..28.05).contains(&sole), "rear hoof at {sole}");
}

#[test]
fn panda_can_turn_its_head_over_a_terrace() {
    // Island 556629266. The taller bank meets a lower trail diagonally.
    let packet = [
        5, 2, 11, 0, 46, 26, 24, 1, 59, 31, 28, 0, 76, 42, 28, 4, 97, 39, 32, 3, 110, 34, 32, 1,
    ];
    let heights = std::array::from_fn(|i| {
        if i % 36 >= 13 + usize::from(i / 36 < 6) {
            28
        } else {
            24
        }
    });
    let path = Path::new(&heights, None, &packet, 0, 556629266, 0, 0.).unwrap();
    let a = wild::habitat(&[0.; 43], 0);
    let mut quads = Vec::new();
    let mut crossed = false;

    for tick in 510..565 {
        let time = tick as f32 / 60.;
        let m = Motion {
            path: &path,
            step: path.walk(time),
        };
        quads.clear();
        let mut rig = Rig {
            view: v(0., 0., -1.),
            quads: Some(&mut quads),
            ..Rig::default()
        };
        rig.bamboo_bear(&a, &m, time + 5.73);

        // Sweep all underside corners against the higher terrace.
        for q in quads.iter().skip(2).step_by(3) {
            for u in [0., 1.] {
                for w in [0., 1.] {
                    let [x, y, z]: V3 = std::array::from_fn(|k| q[k] + u * q[k + 4] + w * q[k + 7]);
                    if path.surface(x, y) == 28 {
                        crossed = true;
                        assert!(z >= 27.96, "corner at {x}, {y}, {z} at {time}s");
                    }
                }
            }
        }
    }
    assert!(crossed);
}
