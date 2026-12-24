//! Check the emitted boxes, including the faces used by the actual scene shader.
use super::*;

const WALKERS: [usize; 11] = [1, 2, 3, 4, 5, 9, 10, 11, 15, 16, FOAL];

pub(super) fn corners(q: &Quad) -> impl Iterator<Item = V3> + '_ {
    [[0., 0.], [1., 0.], [0., 1.], [1., 1.]]
        .map(|[u, w]| std::array::from_fn(|k| q[k] + q[k + 4] * u + q[k + 7] * w))
        .into_iter()
}

fn level_trail(kind: usize) -> Path {
    let path = [2, 0, 9, 0, 40, 70, 20, 0, 98, 70, 20, 0];
    Path::new(&[20; 1296], None, &path, kind, 17, 0, 0.).unwrap()
}

#[test]
fn cute_proportions_keep_head_wider_than_body_for_chibi_animals() {
    let mut out = Vec::new();
    for kind in WALKERS {
        let cub = Cub::new(kind);
        assert!(cub.head[1] >= cub.body[1] * 1.15);
        assert!(cub.hip < cub.body[2] * 0.7);

        // Include the snout, horns and tilted ear tips at both gaze limits.
        for turn in [-0.85, 0., 0.85] {
            let pivot = v(cub.neck(), 0., 0.);
            let head = Joint::ROOT.child(pivot, turn, 0., 0.);
            out.clear();
            let mut rig = Rig::fixture(-turn, 0.32, Some(&mut out));
            rig.cub_head(head, cub, Expression::default(), 1.);

            let reach = out
                .iter()
                .flat_map(corners)
                .map(|[x, y, _]| x.hypot(y))
                .fold(0., f32::max);

            // Trail radii in hikes.hh for a leader, a bridge and a visitor.
            for (scale, radius) in [(1., 9.), (0.81, 7.), (0.83, 8.)] {
                assert!(reach * scale <= radius, "kind {kind}, reach {reach}");
            }
        }
    }
}

#[test]
fn a_shorter_step_keeps_the_soles_apart_and_bobs_on_each_lift() {
    for kind in WALKERS {
        let path = level_trail(kind);
        let hip = Cub::new(kind).hip;
        let width = Cub::new(kind).body[0];
        let (spacing, paw) = match kind {
            3 => (0.72 * width, 2.19),
            4 => (0.766 * width, 2.08),
            15 => (0.62 * width, 1.90),
            _ => (0.62 * width, 2.08),
        };

        for scale in [0.81, 1.] {
            let mut m = Motion {
                path: &path,
                step: path.walk(1.),
            };
            m.step.drive = 1.;
            m.step.hop = 0.;
            let cycle = 4. * 0.54 * hip * scale;
            let mut bobs = 0;
            let mut high = false;

            for tick in 0..=64 {
                let distance = cycle * tick as f32 / 64.;
                m.step.stride = 2. * PI * distance / path.stride_length();
                let gait = m.patter(hip, scale);
                let [front, left] = gait.paw(1., 1.);
                let [back, right] = gait.paw(-1., 1.);

                assert!(spacing + front - back >= paw);
                assert!(front.abs() < 0.4 * hip);
                assert!(left * right == 0.);
                assert!((gait.bob - 0.26 * (left + right)).abs() < 1e-5);
                if !high && gait.bob > 0.2 {
                    bobs += 1;
                }
                high = gait.bob > 0.2;
            }

            assert_eq!(bobs, 2);
            m.step.drive = 0.;
            let gait = m.patter(hip, scale);
            assert_eq!(gait.paw(1., 1.), [0.; 2]);
            assert_eq!(gait.bob, 0.);
        }
    }
}

#[test]
fn four_short_whiskers_have_an_equal_cross_section_at_every_angle() {
    let mut out = Vec::new();
    let mut rig = Rig::fixture(0.4, 0.3, Some(&mut out));
    let head = Joint::ROOT.child([0.; 3], 0.29, 0.22, -0.12);
    rig.cub_head(head, Cub::new(15), Expression::default(), 1.);

    let mut count = 0;
    let span = |v: &[f32]| v.iter().map(|x| x * x).sum::<f32>().sqrt();
    for part in out.chunks_exact(3) {
        let length = span(&part[0][4..7]);
        let width = span(&part[1][4..7]);
        let depth = span(&part[2][4..7]);
        if (length - 1.36).abs() < 1e-4 && width < 0.5 {
            assert!((width - 0.30).abs() < 1e-4);
            assert!((depth - 0.30).abs() < 1e-4);
            count += 1;
        }
    }
    assert_eq!(count, 4);
}

#[test]
fn short_legs_keep_a_diagonal_pair_planted_at_every_stride_phase() {
    let habitat = wild::habitat(&[0.; 43], 0);
    let mut out = Vec::new();

    for kind in WALKERS {
        let path = level_trail(kind);
        let mut step = path.walk(1.);
        step.x = 70.;
        step.y = 70.;
        step.yaw = 0.42;
        step.z = 20.;
        step.drive = 1.;
        step.hop = 0.;
        step.climbing = 0.;
        step.tilt = 0.;
        step.crouch = 0.;

        for scale in [1., 0.81, 0.83] {
            for tick in 0..24 {
                step.stride = tick as f32 * PI / 12.;
                let m = Motion { path: &path, step };
                out.clear();
                let mut rig = Rig::fixture(0., -PI * 0.5, Some(&mut out));
                rig.walker(&habitat, 1., kind, &m, scale);

                // Inspect the emitted underside instead of assuming a part order.
                let sole =
                    |q: &&Quad| (q[2] - step.z).abs() < 0.03 && q[6].abs() + q[9].abs() < 0.0001;
                let feet = out.iter().filter(sole).count();
                let min = out
                    .iter()
                    .flat_map(corners)
                    .map(|p| p[2])
                    .fold(f32::MAX, f32::min);
                assert!(
                    min >= step.z - 0.005,
                    "kind {kind}, phase {tick}, height {min}"
                );
                assert!(feet >= 2, "kind {kind}, phase {tick}, feet {feet}");
            }
        }
    }
}

#[test]
fn hue_shifted_emit_keeps_shadow_faces_clean_and_bounded() {
    let mut out = Vec::new();
    for color in [INK, BLUSH, MILK, 0xea7a3c] {
        out.clear();
        for view in [[1., 1., -1.], [-1., -1., 1.]] {
            Joint::ROOT.emit(&mut out, [0.; 3], [1.; 3], color, view, (0.7, 0.8));
        }

        assert_eq!(out.len(), 6);
        for face in &out {
            assert!(face[10..13].iter().all(|c| (0.0..=255.).contains(c)));
            assert_eq!(face[13..17], [0.7; 4]);
            assert_eq!(face[17..21], [0.8; 4]);
        }

        let shade = &out[0][10..13];
        let sun = &out[3][10..13];
        assert!(shade[0] < sun[0]);
        assert!(shade[2] / shade[0] > sun[2] / sun[0]);
        if color == MILK {
            assert!(shade[1] > 180. && shade[2] > shade[0]);
            assert!(sun[0] > sun[2]);
        }
    }
}

#[test]
fn only_open_eyes_catch_light_and_smiling_eyes_form_two_arches() {
    let draw = |blink, happy, sleep| {
        let mut out = Vec::new();
        let mut rig = Rig::fixture(0.12, 0.23, Some(&mut out));
        rig.cute_eyes(Joint::ROOT, 2., 1.6, -0.45, 1., blink, happy, sleep);
        out
    };

    for (blink, happy, sleep, highlights) in [
        (1., 0., 0., 2),
        (0.1, 0., 0., 0),
        (1., 1., 0., 0),
        (1., 1., 1., 0),
    ] {
        let out = draw(blink, happy, sleep);
        assert_eq!(out.iter().filter(|q| q[3] == 41.).count(), highlights);
    }

    let smile = draw(1., 1., 0.);
    assert_eq!(smile.len(), 2 * 3 * 3);
    for eye in smile.chunks_exact(9) {
        let angle = |q: &Quad| q[6].atan2(q[5]).to_degrees();
        assert!((angle(&eye[0]) - 26.).abs() < 0.01);
        assert!((angle(&eye[3]) + 26.).abs() < 0.01);
        assert!(eye[6][10] > eye[0][10]);
    }

    let asleep = draw(1., 1., 1.);
    assert_eq!(asleep.len(), 2 * 2 * 3);
    assert!(asleep.chunks_exact(6).all(|eye| eye[0][6] == 0.));
}

#[test]
fn woodland_and_shore_animals_fit_their_individual_box_budgets() {
    // Phase-one counts for species 0–16 followed by bee, fish, chick and duckling.
    let original = [
        45, 31, 31, 28, 29, 31, 14, 8, 13, 31, 32, 28, 14, 13, 22, 34, 31, 7, 4, 12, 8,
    ];
    let habitat = wild::habitat(&[0.; 43], 0);
    let path = level_trail(5);
    let m = Motion {
        path: &path,
        step: path.walk(1.),
    };
    let mut out = Vec::new();

    for (kind, before) in original.into_iter().enumerate() {
        out.clear();
        let mut rig = Rig::fixture(0.7, 0.47, Some(&mut out));
        match kind {
            0 => {
                rig.bamboo_bear(&habitat, &m, 1.);
            }
            6 => {
                rig.seabird(&habitat, 1., 0.);
            }
            7 | 20 => {
                rig.duckling(&habitat, 1., f32::from(kind == 20));
            }
            8 => {
                rig.songbird(&habitat, 1.);
            }
            12 | 19 => {
                rig.chicken(&habitat, 1., f32::from(kind == 19), &m);
            }
            13 | 14 => {
                rig.coast(&habitat, 1., &m, kind == 13);
            }
            17 => rig.apiary(&habitat, 1., 0.),
            18 => rig.fish(&habitat, 0., 0.),
            _ => {
                rig.walker(&habitat, 1., kind, &m, 1.);
            }
        }

        assert!(!out.is_empty());
        assert!(
            out.len() <= (before + 18) * 3,
            "kind {kind}: {} faces",
            out.len()
        );
        assert!(out.iter().flatten().all(|x| x.is_finite()));
    }
}

#[test]
fn chick_turns_clear_of_both_the_hen_and_the_farmland_wall() {
    let mut values = [0.; 43];
    values[12] = 1.;
    values[33] = 12.;

    let mut paths = [0; 1376];
    paths[40..52].copy_from_slice(&[2, 0, 8, 0, 112, 54, 28, 0, 122, 65, 28, 1]);
    for (i, height) in paths[80..].iter_mut().enumerate() {
        *height = if i / 36 >= 18 { 44 } else { 28 };
    }

    let farm = Colony::new(17, 0, &values, &paths, &[0; 20736]);
    let hen = farm.visit.as_ref().unwrap();
    let chick = farm.chick.as_ref().unwrap();
    let stop = hen.at(hen.span);
    let perch = chick.at(chick.span);
    assert!((perch.x - stop.x).hypot(perch.y - stop.y) > 6.);

    let mut step = chick.walk(1.);
    step.x = perch.x;
    step.y = perch.y;
    step.z = 28.;
    let mut out = Vec::new();

    for tick in 0..32 {
        step.yaw = tick as f32 * PI / 16.;
        let m = Motion { path: chick, step };
        out.clear();
        let mut rig = Rig::fixture(0., -PI * 0.5, Some(&mut out));
        rig.chicken(&farm, 1., 1., &m);

        for [x, y, z] in out.iter().flat_map(corners) {
            assert!(
                z >= chick.surface(x, y) as f32,
                "phase {tick}: {x}, {y}, {z}"
            );
        }
    }
}

#[test]
fn bee_orbit_clears_the_pandas_face_even_on_a_reflected_trail() {
    let lead = level_trail(0);

    for mirror in [0., 1.] {
        let mut values = [0.; 43];
        values[19] = mirror;
        values[25..29].copy_from_slice(&[60., 78., 20., 0.]);
        values[33] = -1.;
        let mut field = wild::habitat(&values, 0);
        wild::plan_routes(&mut field, &[20; 20736], Some(&lead), None);

        let [x, y, _] = field.bees;
        // The former default orbit was centred exactly on this trail.
        assert!((x - x.clamp(40., 98.)).hypot(y - 70.) >= 20.);
    }
}

#[test]
fn leaping_fish_stay_clear_of_duck_bills_and_tails_on_tight_bends() {
    let mut values = [0.; 43];
    values[12] = 5.;
    values[25..29].copy_from_slice(&[78., 66., 15., 7.]);
    values[30..33].copy_from_slice(&[78., 66., 11.]);
    let mut lake = wild::habitat(&values, 0);

    let mut columns = [20; 20736];
    for row in columns.chunks_exact_mut(144).skip(55).take(22) {
        row[59..97].fill(15);
    }
    wild::plan_routes(&mut lake, &columns, None, None);

    for tick in 0..900 {
        let t = tick as f32 / 60.;
        for fish in [0., 1.] {
            let [x, y, _] = lake.fish_lane(t, fish);
            assert_eq!(columns[y as usize * 144 + x as usize], 15);

            for duck in [0., 1., 2.] {
                let [u, v, _] = lake.paddle(t, duck);
                assert!(
                    (x - u).hypot(y - v) > 8.,
                    "time {t}, fish {fish}, duck {duck}"
                );
            }
        }
    }
}

#[test]
fn a_tilted_hoof_clears_the_planks_after_its_sole_reaches_the_bank() {
    // At the west end of this reflected bridge the lower leg trails the
    // planted sole by a fraction of a voxel. Check the entire leg, not just the toe.
    let seed = 3_882_237_869;
    let field = super::super::generator::field(seed, 4);
    let valley = Colony::new(seed, 4, &field.anchors, &field.routes, &[0; 20736]);
    let path = valley.track.as_ref().unwrap();
    let mut out = Vec::new();

    for tick in -24..=24 {
        let t = 33.918 + tick as f32 / 240.;
        let m = Motion {
            path,
            step: path.walk(t),
        };
        out.clear();
        let mut rig = Rig::fixture(0., -PI * 0.5, Some(&mut out));
        rig.walker(&valley, t + valley.phase, 4, &m, 0.81);

        // The edge midpoint can hit a stair when both endpoints clear it.
        for face in &out {
            for u in [0., 0.5, 1.] {
                for w in [0., 0.5, 1.] {
                    let [x, y, z]: V3 =
                        std::array::from_fn(|i| face[i] + u * face[4 + i] + w * face[7 + i]);
                    let [x, y, _] = valley.point(x, y, z);
                    let floor = path.surface(x, y) as f32;
                    assert!(z >= floor - 0.005, "time {t}, height {z}, floor {floor}");
                }
            }
        }
    }
}

#[test]
fn whiskers_tails_and_resting_paws_clear_terrace_edges() {
    use crate::terrain::{Interaction, Shot};

    // A step just outside the planted feet can catch a turning face or a sleeping arm.
    for (seed, biome, id, start, frames, kind) in [
        (3_642_887_477, 0, Actor::Guest, 42. * 0.827, 210, 15),
        (3_037_841_617, 2, Actor::Lead, 63. * 0.827, 295, FOAL),
        (3_928_544_385, 0, Actor::Guest, 41. * 0.827, 250, 15),
        (3_928_544_385, 0, Actor::Lead, 41. * 0.827, 590, 0),
    ] {
        let (world, ..) = crate::terrain::generator::field(seed, biome).geometry(seed, biome);
        let a = &world.colony;
        let (path, scale, shot) = if id == Actor::Lead {
            assert_eq!(a.species, kind);
            (a.track.as_ref().unwrap(), 0.93, Shot::Fox)
        } else {
            assert_eq!(a.guest as usize, kind);
            (a.visit.as_ref().unwrap(), 0.83, Shot::Pond)
        };
        let mut out = Vec::new();
        let mut brain = WorldBrain::step_deterministic(seed, start);
        let input = Interaction {
            attention: Some(shot),
            viewer_dir: v(0.8, 0.4, 0.21),
            ..Interaction::default()
        };

        for frame in 0..frames {
            let t = start + frame as f32 / 20.;
            let night = f32::from(frame >= 520);
            brain.tick(t, input, night, Some(a), false);
            out.clear();
            let mut rig = Rig {
                actor: id,
                brain: Some(&mut brain),
                quads: Some(&mut out),
                view: v(0., 0., -1.),
                ..Rig::default()
            };
            let m = Motion {
                step: rig.step(path, t, 0.),
                path,
            };
            if kind == 0 {
                rig.bamboo_bear(a, &m, t + a.phase);
            } else {
                rig.walker(a, t + a.phase, kind, &m, scale);
            }

            for [x, y, z] in out.iter().flat_map(corners) {
                let [x, y, _] = a.point(x, y, z);
                let ground = f32::from(path.surface(x, y));
                assert!(z >= ground - 0.026, "{seed} frame {frame}: {z} vs {ground}");
            }
        }
    }
}

#[test]
fn foraging_pauses_for_a_leaf_and_stops_at_bedtime() {
    let path = level_trail(0);
    let mut m = Motion {
        path: &path,
        step: path.walk(0.),
    };
    m.step.sit = 1.;
    m.step.rest = 1.;
    m.step.pause.duration = 4.;
    m.step.pause.alternate = false;
    m.step.pause.age = 0.89;

    let mut e = Expression::default();
    assert!(posture::Lunch::sample(&m, &mut e).chew.abs() > 0.5);
    assert!(posture::graze(&m, &mut e, 0.) > 0.8);
    assert!(e.chew.abs() > 0.5);
    assert_eq!(posture::graze(&m, &mut e, 1.), 0.);

    m.step.pause.age = 2.2;
    let pause = posture::Lunch::sample(&m, &mut e);
    assert!(pause.stare > 0.95 && e.roll > 0.35);
    assert_eq!(pause.chew, 0.);
    assert_eq!(pause.bite, 0.);

    m.step.pause.age = 3.;
    assert!(posture::Lunch::sample(&m, &mut e).bite > 0.);
    e.rest = 1.;
    assert_eq!(posture::Lunch::sample(&m, &mut e).chew, 0.);
    assert_eq!(posture::graze(&m, &mut e, 0.), 0.);
    assert_eq!(e.chew, 0.);
}
