//! The valley shuttle and island loop share a landing and preening sequence.
use super::*;

const ANTICIPATE: f32 = 0.15;
const CROSSING: f32 = 1.4;
const LAP: f32 = 6.42;
pub(super) const BOUGH_HEIGHT: f32 = 3.5;

impl Colony {
    // A little fork rooted in the moss on the highest ruin. Bake it once,
    // using the same mirrored anchor as the landing and the camera.
    pub(in super::super) fn add_perch(&self, light: &LightField, quads: &mut Vec<Quad>) {
        if self.species != 8 {
            return;
        }

        let mut place = |offset: V3, size: V3, color, kind| {
            let [u, v, h] = offset;
            let [x, y, z] = self.point(self.x + u, self.y + v, self.z - BOUGH_HEIGHT + h);
            let [w, d, h] = size.map(f64::from);
            let (w, d) = if self.root.pos[0] == 0. {
                (w, d)
            } else {
                (d, w)
            };

            super::super::dress::block(
                light,
                quads,
                x.into(),
                y.into(),
                z.into(),
                w,
                d,
                h,
                color,
                kind,
            );
        };

        let tip = match self.bio {
            1 => 0xe0f5ff,
            2 | 4 => 0xfbb346,
            3 => 0xffbdc8,
            _ => 0xb2d961,
        };

        place(v(-2.6, 1.4, 0.), v(1.7, 1.8, 2.4), 0x6c402d, 10);
        place(v(-2.1, 0.7, 1.4), v(1.6, 2., 2.), 0x875237, 10);
        place(v(-0.2, 0., 2.4), v(4.8, 1.6, 1.1), 0x9c603c, 10);
        place(v(2.22, 0., 2.47), v(0.12, 1.4, 0.94), 0xe8b47b, 7);
        place(v(-2.9, 2.5, 1.7), v(1.1, 1.7, 1.9), 0x734734, 10);
        place(v(-3.2, 3.25, 3.), v(2.6, 2.2, 1.3), 0x507c44, 3);
        place(v(-3.4, 3.8, 4.3), v(1.7, 2.2, 0.8), tip, 3);
        place(v(-1.6, 3.45, 3.22), v(1.1, 1.4, 0.7), 0x91ba55, 3);
        place(v(-2.46, 2.03, 2.93), v(0.74, 0.63, 0.82), 0xe35133, 21);
        place(v(-1.89, 2.44, 2.49), v(0.65, 0.71, 0.72), 0xfc813f, 21);
    }
}

pub(super) struct Roost {
    age: f32,
    interval: f32,
    bridge: bool,
    startled: bool,
}

impl Roost {
    pub fn new(seed: u32) -> Self {
        Self {
            age: 0.,
            interval: 12. + (seed % 7) as f32,
            bridge: false,
            startled: false,
        }
    }

    pub fn tick(&mut self, dt: f32, awake: bool, swirl: f32) {
        // A slow pan can accelerate into a flick. Rearm only after the flick fades.
        let flush = swirl > 0.48 && !self.startled;
        self.startled = flush || (self.startled && swirl > 0.10);

        if self.age < self.interval && !awake {
            // Never pause the little settling hop at its apex.
            if self.age > 0. && self.age < 2. {
                self.age += dt;
            }
            return;
        }
        if flush && self.age < self.interval {
            self.age = self.interval;
        }

        self.age += dt;
        if self.age >= self.interval + ANTICIPATE + CROSSING {
            self.age -= self.interval + ANTICIPATE + CROSSING;
            self.bridge = !self.bridge;
            // Measure between departures, including flight and braking.
            self.interval = 10.5 + (self.interval * 1.63).rem_euclid(5.8);
        }
    }

    pub fn flying(&self) -> bool {
        self.age >= self.interval
    }

    pub fn pose(&self, world: World) -> Flight {
        let mut route = anchors(world);
        if self.bridge {
            route.swap(0, 1);
        }

        let elapsed = self.age - self.interval;
        let takeoff = ease_walk(elapsed / ANTICIPATE);
        let u = ease_walk((elapsed - ANTICIPATE) / CROSSING);
        let (air, brake) = wings(u);
        let [a, b] = route;
        let crest = v(
            (a[0] + b[0]) * 0.5,
            (a[1] + b[1]) * 0.5 - 14.,
            a[2].max(b[2]) + 30.,
        );

        let left: V3 = std::array::from_fn(|i| across(a[i], crest[i], u));
        let right: V3 = std::array::from_fn(|i| across(crest[i], b[i], u));
        let feet = std::array::from_fn(|i| across(left[i], right[i], u));
        let [dx, dy, dz] = std::array::from_fn(|i| right[i] - left[i]);
        let idle = if self.bridge { -0.46 } else { -1.15 };
        let arrival = if self.bridge { -1.15 } else { -0.46 };
        let facing = across(idle, arrival, u);
        let yaw = steer(facing, dy.atan2(dx), air);
        let turn = (b[0] - a[0]) * 28.;
        let bank = (turn / (dx * dx + dy * dy)).clamp(-1.1, 1.1);

        Flight {
            feet,
            yaw,
            pitch: air * dz.atan2(dx.hypot(dy)) * 0.52,
            roll: -air * bank * 0.29,
            air,
            brake,
            crouch: takeoff * (1. - ease_walk(u / 0.06)),
            landed: self.age,
        }
    }
}

fn anchors(world: World) -> [V3; 2] {
    // Ridge of the baked roof (a gate in Sakura) and the outer downstream
    // post. Keep both soles over the two-unit cap, outside the fox's lane.
    let roof = match world {
        World::Mesa => v(109., 100., world.elevation() + 27.),
        World::Sakura => v(116., 99., world.elevation() + 34.),
        _ => v(116., 99., world.elevation() + 24.),
    };
    [roof, v(world.bridge() + 23.26, 62., 35.23)]
}

fn steer(from: f32, to: f32, weight: f32) -> f32 {
    let (s, c) = (to - from).sin_cos();
    from + s.atan2(c) * weight
}

fn wings(u: f32) -> (f32, f32) {
    let fold = ease_walk((1. - u) / 0.06);
    let air = ease_walk(u / 0.055) * fold;
    let brake = ease_walk((u - 0.81) / 0.13) * fold;

    (air, brake)
}

pub(super) struct Flight {
    pub feet: V3,
    yaw: f32,
    pitch: f32,
    roll: f32,
    air: f32,
    brake: f32,
    crouch: f32,
    landed: f32,
}

impl Flight {
    pub fn landing(clock: f32, habitat: &Habitat) -> f32 {
        let rest = 5. + habitat.phase.rem_euclid(4.);
        let local = (clock + habitat.phase).rem_euclid(rest + LAP);
        if local < 0.63 {
            clock + 0.63 - local
        } else if local < rest - ANTICIPATE {
            clock
        } else {
            clock + rest + LAP - local
        }
    }

    pub fn orbit(clock: f32, a: &Habitat) -> Self {
        let rest = 5. + a.phase.rem_euclid(4.);
        let landed = (clock + a.phase).rem_euclid(rest + LAP);
        let takeoff = ease_walk((landed - rest + ANTICIPATE) / ANTICIPATE);
        let u = ease_walk((landed - rest) / LAP);
        let phase = 2. * PI * u;
        let (s, c) = phase.sin_cos();
        let (air, brake) = wings(u);
        let bank = (1. - (2. * u - 1.).powi(4)) * air;
        let lift = 18. * (PI * u).sin() + a.lift(phase) * air;

        Self {
            feet: v(a.x + 17. * s, a.y - 20. * (1. - c), a.z + lift),
            yaw: steer(-0.42, (-20. * s).atan2(17. * c), air),
            pitch: 0.32 * (PI * u).cos() * air,
            roll: (0.34 - 0.11 * c) * bank,
            air,
            brake,
            crouch: takeoff * (1. - ease_walk(u / 0.055)),
            landed,
        }
    }
}

impl Rig<'_> {
    pub(super) fn perch_bird(&mut self, base: Joint, flight: Flight, t: f32, size: f32, blue: u32) {
        let Flight {
            feet,
            yaw,
            pitch,
            roll,
            air,
            brake,
            crouch,
            landed,
        } = flight;
        let at = base.child(feet, yaw, 0., 0.).scaled(size);
        let mut e = self.express(at, air, air, false, 4. * size);
        let awake = (1. - e.rest) * (1. - air);
        let hop = ((landed - 0.34) / 0.29).clamp(0., 1.);
        let lift = 4. * hop * (1. - hop) * awake;
        let shake = ease_walk(landed / 0.07) * (1. - ease_walk((landed - 0.15) / 0.15));
        let groom = ease_walk((landed - 0.78) / 0.29) * (1. - ease_walk((landed - 1.68) / 0.32));
        let preen = groom * awake * (1. - e.flutter);
        let flick = (landed * 24.).sin() * shake * awake;

        e.yaw = across(e.yaw * (1. - air * 0.89), -1.83, preen) + 0.44 * flick;
        e.roll += 0.21 * flick - 0.25 * preen;
        e.pitch -= (0.54 + 0.16 * (t * 19.).sin()) * preen;
        e.squash -= 0.13 * crouch;
        e.tail += flick * 0.26;
        e.focus = e.focus.max(preen);

        let flap = (air - brake) * (t * 23.).sin() * 0.12;
        let height = 1.59 + 1.9 * e.bounce + 1.36 * lift + flap + 0.38 * air;
        let pos = v(0., 0.32 * lift, height);
        let feet = at.child(pos, 0., across(pitch, 0.29, brake), roll);
        self.tit(feet, e, t, air, brake, blue);
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::{Interaction, Quad};
    use super::*;
    use flate2::read::GzDecoder;
    use std::io::Read;

    // A cap or a branch can end between cell boundaries. Check the real
    // top faces, preserving sub-voxel coordinates at both landing sites.
    fn height_at(faces: &[Quad], x: f32, y: f32) -> f32 {
        let mut top = 0.0f32;
        for face in faces {
            if face[3] as u32 % 8 != 5 || face[2] <= top {
                continue;
            }

            let covers = |i: usize, p: f32| {
                let a = face[i];
                let b = a + face[i + 4] + face[i + 7];
                (a.min(b)..=a.max(b)).contains(&p)
            };
            if covers(0, x) && covers(1, y) {
                top = face[2];
            }
        }
        top
    }

    #[test]
    fn finch_perch_flight_connects_real_roof_and_bridge_anchors() {
        for world in World::ALL {
            let mut mesh = Vec::new();
            GzDecoder::new(world.mesh()).read_to_end(&mut mesh).unwrap();
            let faces = bytemuck::cast_slice(&mesh[36 * 36 + 288 * 288..]);
            let [roof, post] = anchors(world);
            let mut bird = Roost::new(1);
            for (index, [from, to]) in [[roof, post], [post, roof]].into_iter().enumerate() {
                bird.bridge = index == 1;
                for step in 0..=280 {
                    bird.age = bird.interval + ANTICIPATE + CROSSING * step as f32 / 280.;
                    let [x, y, z] = bird.pose(world).feet;
                    let height = height_at(faces, x, y);

                    assert!(
                        z + 0.001 >= height,
                        "{world:?} {step}: {x} {y} {z} vs {height}"
                    );
                    if step == 0 || step == 280 {
                        let target = if step == 0 { from } else { to };
                        assert!((x - target[0]).hypot(y - target[1]) < 0.5);
                        assert!((z - height).abs() < 0.5);
                    }
                }
            }
        }
    }

    #[test]
    fn a_songbird_folds_its_wings_on_the_same_branch_at_dusk() {
        let seed = 4053700296;
        let (island, faces, ..) = crate::terrain::generator::field(seed, 1).geometry(seed, 1);
        let a = &island.colony;
        assert_eq!(a.species, 8);

        let takeoff = 5. + a.phase.rem_euclid(4.) - a.phase;
        let landing = Flight::landing(takeoff + 2., a);
        let perch = Flight::orbit(takeoff - 2., a);
        assert_eq!(perch.air, 0.);
        assert!((landing - takeoff - LAP).abs() < 0.001);
        let mut braking = false;

        for i in 0..=360 {
            let pose = Flight::orbit(across(takeoff, landing, i as f32 / 360.), a);
            let [x, y, z] = a.point(pose.feet[0], pose.feet[1], pose.feet[2]);
            let h = height_at(&faces, x, y);
            assert!(z >= h - 0.001);
            braking |= pose.brake > 0.9;
            if i == 360 {
                assert!(pose.air < 0.001);
                assert!((z - h).abs() < 0.01);
                for (p, q) in pose.feet.into_iter().zip(perch.feet) {
                    assert!((p - q).abs() < 0.01);
                }
            }
        }
        assert!(braking);
    }

    #[test]
    fn a_gentle_drag_can_accelerate_and_flush_only_once_until_release() {
        let mut roost = Roost::new(3);
        for swirl in [0.12, 0.26, 0.43, 0.46] {
            roost.tick(1. / 60., true, swirl);
            assert!(!roost.flying());
        }

        roost.tick(1. / 60., true, 0.71);
        assert!(roost.flying());
        for _ in 0..60 {
            roost.tick(1. / 60., true, 0.34);
            roost.tick(1. / 60., true, 0.76);
        }
        assert!(roost.bridge && !roost.flying());

        roost.tick(1. / 60., true, 0.04);
        roost.tick(1. / 60., true, 0.61);
        assert!(roost.flying());
    }

    #[test]
    fn swirl_impulse_flushes_rooftop_finch_into_flight() {
        let mut brain = WorldBrain::step_deterministic(3, 0.);
        let world = World::Spruce;
        let [roof, post] = anchors(world);

        for tick in 0..=210 {
            let input = Interaction {
                swirl_impulse: f32::from((5..24).contains(&tick) || tick == 196),
                ..Interaction::default()
            };
            let night = f32::from(tick >= 42);
            brain.tick(tick as f32 / 60., input, night, None, false);
            let pose = brain.roost.pose(world);
            if tick <= 13 {
                assert_eq!(pose.feet, roof);
            }
            if tick == 34 {
                assert!(pose.air > 0.9 && pose.feet[2] > roof[2]);
            }
            if tick > 100 {
                assert_eq!(pose.feet, post);
                assert_eq!(pose.air, 0.);
            }
        }
    }
}
