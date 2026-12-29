//! Market companions share the island cub models, without their patrol or idle clock.
use super::super::market;
use super::*;

pub(in crate::terrain) fn draw_keeper(
    quads: &mut Vec<Quad>,
    world: World,
    resident: Option<usize>,
    [right, up, view]: [V3; 3],
    night: f32,
    pet: Option<f32>,
) {
    // Match the resident where its rig can sit on the paving. Presets and
    // islands with swimming or flying residents use the biome's companion.
    let kind = match resident {
        Some(id @ (1..=6 | 9..=11 | 15..=17)) => id,
        _ => [16, 1, 2, 3, 15, 4][market::biome(world)],
    };
    let rest = ease_walk((night - 0.32) / 0.36);
    let age = pet.unwrap_or(2.);
    let happy = (age * 10.).min(1. - ease_walk(age / 1.4)) * (1. - rest);
    let yawn = rest * ease_walk(age * 4.) * (1. - ease_walk(age / 1.8));
    let e = Expression {
        rest,
        happy,
        yawn,
        tail: (age * 15.).sin() * happy * 0.54,
        ear: (age * 17.).sin() * (happy + 0.38 * yawn),
        ..Expression::default()
    };
    quads.clear();
    let mut rig = Rig {
        view,
        quads: Some(quads),
        exposure: (0.98, 0.86),
        ..Rig::default()
    };
    let yaw = view[1].atan2(view[0]);
    let at = if kind == 6 {
        let seat = Joint::ROOT
            .child(market::keeper_base(), yaw, 0., 0.)
            .scaled(0.8);
        let e = Expression {
            pitch: (view[2].asin() - 0.12) / 0.45 * (1. - rest),
            ..e
        };
        let head = rig.otter_pose(seat, e, POSE);
        head.point(v(2.8, 0., 2.2))
    } else {
        cub_pose(&mut rig, Cub::new(kind), e, yaw)
    };

    if happy > 0. && rest < 0.5 {
        let mut effects = fx::FxPool::default();
        effects.burst(fx::Kind::Heart, [0.; 3], false);
        effects.tick(age);
        let start = quads.len();
        effects.emit(quads, right, up);
        for face in &mut quads[start..] {
            for i in 0..3 {
                face[i] = at[i] + face[i] * 0.42;
                face[4 + i] *= 0.42;
                face[7 + i] *= 0.42;
            }
        }
    }
}

// Sample a fixed open-eyed pose. Only the touch envelope changes over time.
const POSE: f32 = 1.2;

fn cub_pose(rig: &mut Rig<'_>, cub: Cub, e: Expression, yaw: f32) -> V3 {
    let Expression {
        rest, happy, yawn, ..
    } = e;
    let view = rig.view;
    let turn = across(0.35, 1.14, rest);
    let root = Joint::ROOT
        .child(market::keeper_base(), yaw - turn, 0., 0.)
        .scaled(4.5 / cub.head[1]);
    let hip = across(cub.hip * 0.72, 0.14, rest);
    let chest = hip + cub.body[2] * 0.5;
    let body = root.child(v(0., 0., chest), 0., 0., 0.);
    let level = across(chest + 2., cub.head[2] * 0.5 + 0.45, rest);
    let head = root.child(
        v(cub.neck(), 0., level + 0.35 * happy + 0.27 * yawn),
        turn * (1. - 0.67 * rest),
        across(view[2].asin(), -0.08, rest) + 0.21 * yawn,
        -0.23 * happy,
    );

    for side in SIDES {
        for sign in SIDES {
            let x = sign * cub.body[0] * 0.31;
            let y = side * cub.body[1] * 0.31;
            rig.block(root, v(x, y, hip * 0.5), v(1.45, 1.34, hip), cub.coat);
            rig.block(root, v(x + 0.2, y, 0.37), v(1.8, 1.4, 0.74), cub.paw());
        }
    }
    rig.cub_body(body, cub);
    rig.cub_tail(body, cub, e, POSE, 0., 0.38 * (1. - rest));
    rig.cub_head(head, cub, e, POSE);

    head.point(v(cub.head[0] * 0.6, 0., cub.head[2] * 0.54))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_keeper_faces_the_visitor_and_returns_to_its_idle_or_sleeping_pose() {
        let axes = [[1., 0., 0.], [0., 0.5, 0.866], [0., -0.866, 0.5]];
        let mut coats = Vec::new();
        let species = [5, 6, 9, 10, 11, 17];
        for index in 0..(6 + species.len()) {
            let biome = (index % 6) as u8;
            let resident = index.checked_sub(6).map(|i| species[i]);
            let world = World::Island { seed: 77, biome };
            let sample = |night, pet| {
                let mut quads = Vec::new();
                draw_keeper(&mut quads, world, resident, axes, night, pet);
                quads
            };
            let awake = sample(0., None);
            let asleep = sample(1., None);
            let eyes = |frame: &[Quad]| frame.iter().filter(|q| q[3] == 41.).count();
            assert_eq!(eyes(&awake), 2, "biome {biome}");
            assert_eq!(eyes(&asleep), 0);
            assert_eq!(eyes(&sample(1., Some(0.35))), 0);
            assert_ne!(awake, sample(0., Some(0.35)));
            assert_ne!(asleep, sample(1., Some(0.35)));
            assert_eq!(awake, sample(0., Some(2.)));
            assert_eq!(asleep, sample(1., Some(2.)));
            assert!(!coats.contains(&awake));
            coats.push(awake);
        }
    }
}
