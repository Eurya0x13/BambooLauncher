//! Rigs for the five built-in river valleys.
use super::*;

pub(super) const CURRENT: f32 = 0.446;
pub(super) const GAP: f32 = 2.58;

// Both birds follow the original river ellipse. Cross the narrow bends
// faster and slow down on straights, keeping room to fold the wings at dusk.
pub(super) fn paddle(world: World, clock: f32, baby: f32) -> (f32, f32, f32, f32) {
    let river = |y| world.river(y);
    let bend = (river(18.) - river(20.)) * 0.135;
    let alpha = clock * CURRENT - baby * GAP;
    let (s, c) = (2. * alpha).sin_cos();
    let phase = alpha - 0.22 * s + bend * c;
    let (s, c) = phase.sin_cos();
    let y = 19. + 7.2 * s;
    let x = river(y) + 2.95 * c;
    let dy = 7.2 * c;
    let dx = (river(y + 0.05) - river(y - 0.05)) * 10. * dy - 2.95 * s;

    (x, y, dy.atan2(dx), phase)
}

impl Rig<'_> {
    pub(super) fn valley(&mut self, world: World, t: f32) -> Pose {
        self.finch(world, t);
        let (fox, gait) = self.fox(world, t);

        Pose {
            fox,
            gait,
            duck: self.duck(world, t, false),
            chick: self.duck(world, t, true),
            shadows: [ABSENT; 4],
        }
    }

    fn fox(&mut self, world: World, t: f32) -> (V3, [f32; 2]) {
        self.actor = Actor::Lead;
        let cycle = self.clock(t) * PI / 6.8 - 0.80;
        let (swing, stride) = cycle.sin_cos();
        let x = world.bridge() + 10.7 * swing;
        let speed = (stride.abs() * 1.3).min(1.) * self.pace();
        // Four full trots per crossing. Reverse the distance clock with the
        // body so a planted foot moves against travel in both directions.
        let phase = swing * stride.signum() * PI * 4.;
        let gait = Patter::new(phase, 10.7 / (4. * PI * BRIDGE_SCALE), speed);

        // The posts leave eight units between their inside edges (63 and 71).
        // Pivot at the ends of the walk and always lie down along the planks.
        let lane = ease_walk((0.32 - stride) / 0.64);
        let rest = f32::from(stride >= 0.);
        let turn = PI.copysign(swing) * across(lane, rest, ease_walk(self.turn()));
        let (side, forward) = turn.sin_cos();
        let tuck = ease_walk(side.abs() / 0.4);
        let mut floor = Joint::ROOT
            .child(v(x, 67., 29.), turn, 0., 0.)
            .scaled(BRIDGE_SCALE);
        let mut e = self.express(floor, 0., speed, false, 13.);
        let ahead = (cycle + 0.22 * PI / 6.8).cos();
        let lead = PI.copysign(swing) * (ease_walk((0.32 - ahead) / 0.64) - lane);
        let hunt = self.hunt(&mut e, lead);
        floor.pos[2] += 2.76 * e.bounce + 1.92 * hunt.arc;

        let cub = Cub::new(if world == World::Frost { 1 } else { 5 });
        let bob = gait.bob - 2.04 * e.rest - hunt.crouch;
        self.fox_paws(floor, cub, e.rest, gait, bob, &hunt);

        // Sit back on the haunches as the shoulders turn across the bridge.
        // Only the upper body shortens. The soles keep their support plane.
        let mut body = floor
            .child(v(0., 0., 4.4 + bob), hunt.sway, hunt.pitch, 0.)
            .torso(e, -cub.body[2] * 0.5);
        body.basis[0] = body.basis[0].map(|v| v * (1. - 0.25 * tuck));

        self.cub_body(body, cub);
        self.block(body, v(0.88, 0., -1.64), v(4.88, 4.69, 1.19), 0xfff4e2);

        // Pivot inside the cheek line and lean away from the nearer rail.
        e.yaw *= (1. - tuck) * (0.70 - 0.9 * e.roll.abs());
        e.pitch = across(e.pitch, 0.04, tuck);
        e.roll *= 0.6 * (1. - tuck);
        let neck = v(3.4 - 1.06 * tuck, 0., 2.17 + 2.45 * tuck);
        let mut head = body.child(neck, e.yaw, e.pitch, e.roll);
        head.pos[1] -= 0.5 * head.basis[0][1] + 2.65 * (1. - side.abs()) * side;
        self.cub_head(head, cub, e, t);

        // Keep the tail upright on the turn and curl it inwards at rest.
        e.tail = e.tail * 0.29 * (1. - tuck) - e.rest * 1.16;
        let raise = across(0.65, 1.03 - 0.27 * speed, tuck);
        self.cub_tail(body, cub, e, t, speed, raise);

        ([x, 67., 34.7], [forward, side])
    }

    fn fox_paws(
        &mut self,
        floor: Joint,
        cub: Cub,
        rest: f32,
        gait: Patter,
        bob: f32,
        hunt: &pounce::Hunt,
    ) {
        let fold = 0.37 * rest;
        let knee_z = 1.73 + bob * 0.53 + rest * 0.62;

        for h in SIDES {
            for side in SIDES {
                let [reach, lift] = gait.paw(-side * h, 0.76);
                let reach = reach + h * 0.74 * hunt.arc;
                let lift = lift + hunt.arc * (0.55 - 0.28 * h);
                let hip = v(h * 2.05, side * 1.56, cub.hip + bob + 2.05 * h * hunt.pitch);
                let knee = v(hip[0] + reach * 0.45 + fold, hip[1], knee_z);
                let paw = v(hip[0] + reach + fold, hip[1], 0.36 + lift);
                let color = if h > 0. { cub.coat } else { cub.back };

                self.link(floor, hip, knee, 1.78, 1.58, color);
                self.link(floor, knee, paw, 1.36, 1.33, cub.paw());
                self.block(floor, paw, v(1.81, 1.49, 0.72), cub.paw());
            }
        }
    }

    fn duck(&mut self, world: World, t: f32, small: bool) -> V3 {
        self.actor = if small { Actor::Young } else { Actor::Duck };
        let swim = self.swimming(small as usize);
        let (x, y, heading, phase) = paddle(world, self.clock(t), swim.lag);
        let x = x - heading.sin() * swim.side;
        let y = y + heading.cos() * swim.side;
        let beat = t * 3.64 + phase;
        let mut body = Joint::ROOT.child(
            v(x, y, 15.20 + 0.18 * beat.sin()),
            heading,
            0.048 * beat.sin(),
            0.08 * beat.cos(),
        );
        let e = self.express(body, 0., self.pace(), true, 5.);
        if small {
            body = body.scaled(0.62);
        }

        self.waterfowl(body, e, t, f32::from(small));
        v(x, y, 15.65)
    }

    fn finch(&mut self, world: World, t: f32) {
        self.actor = Actor::Finch;
        let flight = self.brain.as_deref().map_or_else(
            || flight::Roost::new(world.index() as u32).pose(world),
            |brain| brain.roost.pose(world),
        );
        let blue = if world == World::Frost {
            0x66839b
        } else {
            0x4d88a1
        };

        self.perch_bird(Joint::ROOT, flight, t, 1., blue);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valley_animals_stay_within_their_individual_box_budgets() {
        let mut quads = Vec::new();

        for world in World::ALL {
            for time in [1.7, 8.1] {
                let mut rig = Rig::fixture(0.6, 0.3, Some(&mut quads));
                rig.fox(world, time);
                assert!(quads.len() <= (39 + 18) * 3);
                quads.clear();

                for baby in [false, true] {
                    let mut rig = Rig::fixture(0.6, 0.3, Some(&mut quads));
                    rig.duck(world, time, baby);
                    assert!(quads.len() <= (8 + 18) * 3);
                    quads.clear();
                }

                let mut rig = Rig::fixture(0.6, 0.3, Some(&mut quads));
                rig.finch(world, time);
                assert!(quads.len() <= (15 + 18) * 3);
                quads.clear();
            }
        }
    }

    #[test]
    fn fox_pounce_stays_within_safe_reach_and_clears_deck() {
        use super::super::figurines::corners;
        use super::super::pounce::RunUp;

        let mut quads = Vec::new();
        for world in World::ALL {
            let mut brain = WorldBrain::step_deterministic(42, 0.);
            let mut start = None;
            let mut highest = 29.0_f32;
            let mut landings = 0;
            let mut last = 0.;
            for tick in 0..=2000 {
                let t = tick as f32 / 60.;
                brain.tick(t, Default::default(), 0., None, world == World::Frost);
                quads.clear();
                let mut rig = Rig::fixture(0., -PI * 0.5, Some(&mut quads));
                rig.brain = Some(&mut brain);
                let ([x, _, _], _) = rig.fox(world, t);
                let clock = brain.clock(Actor::Lead);
                assert!(clock >= last);
                last = clock;

                let Some(action) = brain.pounce(Actor::Lead) else {
                    start = None;
                    continue;
                };
                let origin = *start.get_or_insert(x);
                let dist = x - origin;
                assert!((-0.001..=2.2).contains(&dist));
                let mut sole = f32::MAX;
                for [_, y, z] in quads.iter().flat_map(corners) {
                    sole = sole.min(z);
                    assert!(z >= 28.995 && (z > 35.35 || (63.0..=71.0).contains(&y)));
                }
                highest = highest.max(sole);

                if action.landed {
                    let cycle = RunUp::BRIDGE;
                    let at = cycle.at + landings as f32 * cycle.repeat;
                    assert!((clock - at - cycle.advance).abs() < 0.001);
                    assert!((29. - sole).abs() < 0.005 && dist > 1.7);

                    quads.clear();
                    brain.emit(&mut quads, [1., 0., 0.], [0., 0., 1.]);
                    assert_eq!(quads.len(), 3);
                    landings += 1;
                }
            }
            assert!(highest > 30.8);
            assert_eq!(landings, 2);
        }
    }

    #[test]
    fn fox_tucks_its_cheeks_and_tail_inside_the_rails_even_when_petted() {
        use super::super::super::{Interaction, Shot};
        use super::super::figurines::corners;

        let mut out = Vec::new();
        for world in [World::Spruce, World::Frost] {
            let mut brain = WorldBrain::step_deterministic(17, 0.);
            for tick in 0..900 {
                let t = tick as f32 / 30.;
                let yaw = t * 0.73;
                let input = Interaction {
                    attention: Some(Shot::Fox),
                    poke: (tick >= 145).then_some((Shot::Fox, (tick / 8).min(20))),
                    viewer_dir: [yaw.cos(), yaw.sin(), 0.42],
                    ..Interaction::default()
                };
                let night = f32::from((540..=749).contains(&tick));
                brain.tick(t, input, night, None, world == World::Frost);

                out.clear();
                let mut rig = Rig::fixture(yaw, -PI * 0.5, Some(&mut out));
                rig.brain = Some(&mut brain);
                rig.fox(world, t);

                for [_, y, z] in out.iter().flat_map(corners) {
                    assert!(z >= 28.995, "below bridge at {t}, height {z}");
                    if z < 35.35 {
                        assert!((63.0..=71.0).contains(&y), "rail at {t}, y {y}");
                    }
                }
            }
        }
    }

    #[test]
    fn duckling_has_room_to_sleep_at_each_bend() {
        for world in World::ALL {
            for step in 0..900 {
                let t = step as f32 / 60.;
                let (x, y, _, _) = paddle(world, t, 0.);
                let (u, w, _, _) = paddle(world, t, 1.);
                assert!((x - u).hypot(y - w) > 4.5);
                assert!((u - world.river(w)).abs() < 3.);
            }
        }
    }
}
