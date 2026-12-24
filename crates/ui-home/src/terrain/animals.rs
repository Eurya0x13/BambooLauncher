//! Rigid joints in model space. Each visible box face becomes one instanced quad.
//! The camera, contact shadows and click targets all use the same sampled pose.

mod birds;
mod brain;
mod contact;
mod cub;
#[cfg(test)]
mod figurines;
mod flight;
mod fx;
mod herd;
mod life;
mod posture;
mod pounce;
mod scenery;
mod shore;
mod social;
mod swim;
mod trail;
mod valley;
mod wild;

use super::{Quad, V3, World, lighting::LightField, v};
pub(super) use brain::WorldBrain;
use brain::{Actor, Expression};
use contact::{Motion, Patter, Shell};
use cub::Cub;
use std::f32::consts::PI;
use trail::{Path, Step};
use wild::Habitat;

#[derive(Clone, Copy)]
struct Joint {
    pos: V3,
    basis: [V3; 3],
}

impl Joint {
    const ROOT: Self = Self {
        pos: [0.; 3],
        basis: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
    };

    // Scale around the underside, leaving the support plane and feet unchanged.
    fn torso(mut self, e: Expression, bottom: f32) -> Self {
        let mut scale = life::squash_from_impulse(e.squash);
        scale[2] *= 1. + e.breath;
        self.pos = self.point(v(0., 0., bottom * (1. - scale[2])));
        for (axis, factor) in self.basis.iter_mut().zip(scale) {
            *axis = axis.map(|x| x * factor);
        }
        self
    }

    fn scaled(mut self, scale: f32) -> Self {
        for axis in &mut self.basis {
            *axis = axis.map(|v| v * scale);
        }

        self
    }

    fn vector(&self, [x, y, z]: V3) -> V3 {
        let [a, b, c] = self.basis;
        std::array::from_fn(|k| x * a[k] + y * b[k] + z * c[k])
    }

    fn point(&self, pos: V3) -> V3 {
        let delta = self.vector(pos);
        std::array::from_fn(|k| self.pos[k] + delta[k])
    }

    fn child(&self, pos: V3, yaw: f32, pitch: f32, roll: f32) -> Self {
        let (s, c) = yaw.sin_cos();
        let (b, a) = pitch.sin_cos();
        let (g, f) = roll.sin_cos();
        let basis = [
            [c * a, s * a, b],
            [-s * f - c * b * g, c * f - s * b * g, a * g],
            [s * g - c * b * f, -c * g - s * b * f, a * f],
        ];

        Self {
            pos: self.point(pos),
            basis: basis.map(|axis| self.vector(axis)),
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Pose {
    pub fox: V3,
    pub duck: V3,
    pub chick: V3,
    pub gait: [f32; 2],
    // Land leader, boat or duck, duckling or swimmer, land visitor.
    pub shadows: [V3; 4],
}

pub(super) struct Animals<'a> {
    pub quads: &'a mut Vec<Quad>,
    pub world: World,
    pub time: f32,
    pub light: &'a LightField,
    pub brain: &'a mut WorldBrain,
}

impl Animals<'_> {
    pub fn pose(self, view: V3, colony: Option<&Colony>) -> Pose {
        self.quads.clear();
        let mut rig = Rig {
            view,
            quads: Some(self.quads),
            light: Some(self.light),
            brain: Some(self.brain),
            ..Rig::default()
        };

        match colony {
            Some(colony) => colony.sample(self.time, &mut rig),
            None => rig.valley(self.world, self.time),
        }
    }
}

impl Joint {
    fn emit(
        self,
        quads: &mut Vec<Quad>,
        center: V3,
        size: V3,
        color: u32,
        view: V3,
        (sky, sun): (f32, f32),
    ) {
        let rgb = [16, 8, 0].map(|n| ((color >> n) & 255) as f32);
        let corner: V3 = std::array::from_fn(|k| center[k] - size[k] * 0.5);
        let edges: [V3; 3] = std::array::from_fn(|k| self.basis[k].map(|n| n * size[k]));

        for axis in 0..3 {
            // Rotating a child of a stretched torso skews its basis. Derive the
            // face normal from the actual plane, accounting for mirrored islands.
            let [a, b, c] = self.basis[(axis + 1) % 3];
            let [d, e, f] = self.basis[(axis + 2) % 3];
            let [x, y, z] = [b * f - c * e, c * d - a * f, a * e - b * d];
            let dot = |[u, v, w]: V3| x * u + y * v + z * w;
            let facing = dot(view);
            let positive = facing * dot(self.basis[axis]) > 0.;
            let dir = (x * x + y * y + z * z).sqrt().recip().copysign(facing);
            let light = (-0.52 * x - 0.75 * y + z) * dir;
            let paint = figurine_color(rgb, light, z * dir);
            let mut base = corner;

            if positive {
                base[axis] += size[axis];
            }

            let mut quad = [0.; 21];
            quad[..3].copy_from_slice(&self.point(base));
            // Material 5 has one extra face variant for the eye's front plane.
            quad[3] = if axis == 0 && positive && color & GLAZE != 0 {
                41.
            } else {
                40.
            };
            quad[4..7].copy_from_slice(&edges[(axis + 1) % 3]);
            quad[7..10].copy_from_slice(&edges[(axis + 2) % 3]);
            quad[10..13].copy_from_slice(&paint);
            quad[13..17].fill(sky);
            quad[17..21].fill(sun);
            quads.push(quad);
        }
    }
}

const SIDES: [f32; 2] = [-1., 1.];
const BRIDGE_SCALE: f32 = 0.81;
const FOAL: usize = 17;
const ABSENT: V3 = [-300.; 3];
const GLAZE: u32 = 1 << 24;
const INK: u32 = 0x2b2228;
const OAT: u32 = 0xfff2d7;
const MILK: u32 = 0xfffdf5;
const BLUSH: u32 = 0xf49b96;

// Keep the cool bounce in the shaded planes. The baked sky and the night
// tint are still applied once, in the same space as the rest of the island.
fn figurine_color(rgb: V3, light: f32, up: f32) -> V3 {
    let sun = ease_walk(light / 0.2);
    let lift = 0.93 + up * 0.07 + light.max(0.) * 0.025;
    let shade = [0.84, 0.80, 0.92];
    let cream = [1.03, 1.01, 0.96];

    std::array::from_fn(|i| {
        let bounce = rgb[i] * shade[i] + [4., 3., 5.][i];
        (across(bounce, rgb[i] * cream[i], sun) * lift).clamp(0., 255.)
    })
}

fn pulse(x: f32) -> f32 {
    x.cos().max(0.).powi(6)
}

fn blink(t: f32) -> f32 {
    1. - 0.9 * (t * 1.83 + 0.42 * t.sin()).cos().max(0.).powi(120)
}

fn across(a: f32, b: f32, p: f32) -> f32 {
    a + (b - a) * p
}

fn ease_walk(t: f32) -> f32 {
    let s = t.clamp(0., 1.);
    s * s * (3. - 2. * s)
}

#[derive(Default)]
struct Rig<'a> {
    light: Option<&'a LightField>,
    exposure: (f32, f32),
    brain: Option<&'a mut WorldBrain>,
    actor: Actor,
    view: V3,
    quads: Option<&'a mut Vec<Quad>>,
}

impl<'a> Rig<'a> {
    #[cfg(test)]
    fn fixture(yaw: f32, tilt: f32, quads: Option<&'a mut Vec<Quad>>) -> Self {
        let view = v(yaw.cos() * tilt.cos(), -yaw.sin() * tilt.cos(), tilt.sin());
        Self {
            view,
            quads,
            ..Self::default()
        }
    }

    fn illuminate(&mut self, [x, y, _]: V3) {
        self.exposure = self.light.map_or((1., 1.), |light| light.sample(x, y));
    }

    fn express(
        &mut self,
        frame: Joint,
        hop: f32,
        drive: f32,
        wet: bool,
        height: f32,
    ) -> Expression {
        self.illuminate(frame.pos);
        self.brain
            .as_deref_mut()
            .map_or_else(Expression::default, |brain| {
                let mut pose = brain.react(self.actor, frame, hop, drive, wet, height);
                brain.encounter.greet(self.actor, &mut pose);
                pose
            })
    }

    fn clock(&self, time: f32) -> f32 {
        self.brain
            .as_ref()
            .map_or(time, |brain| brain.clock(self.actor))
    }

    fn turn(&self) -> f32 {
        self.brain
            .as_ref()
            .map_or(0., |brain| brain.turn(self.actor))
    }

    fn pace(&self) -> f32 {
        self.brain
            .as_ref()
            .map_or(1., |brain| brain.pace(self.actor))
    }

    fn step(&self, path: &Path, time: f32, delay: f32) -> Step {
        let mut step = path.return_home(self.clock(time) - delay, self.turn());
        step.drive *= self.pace();
        if let Some(brain) = self.brain.as_ref() {
            brain.encounter.turn(self.actor, &mut step);
        }
        step
    }

    fn block(&mut self, joint: Joint, center: V3, size: V3, color: u32) {
        if let Some(out) = self.quads.as_deref_mut() {
            joint.emit(out, center, size, color, self.view, self.exposure);
        }
    }

    // Each axis owns the outermost plane on that axis. The small differences
    // in the other spans avoid coplanar faces, even while the body breathes.
    fn rounded_box(&mut self, joint: Joint, center: V3, size: V3, color: u32, chamfer: f32) {
        self.rounded_layers(joint, center, size, [color; 3], chamfer);
    }

    fn rounded_layers(
        &mut self,
        joint: Joint,
        center: V3,
        size: V3,
        [side, crown_color, face]: [u32; 3],
        chamfer: f32,
    ) {
        let [w, d, h] = size;
        let inset = 1. - chamfer;
        let core = 1. - 0.84 * chamfer;
        let crown = 1. - 1.94 * chamfer;

        self.block(joint, center, v(w * core, d, h * crown), side);
        self.block(joint, center, v(w * crown, d * crown, h), crown_color);
        self.block(joint, center, v(w, d * inset, h * inset), face);
    }

    #[allow(clippy::too_many_arguments)]
    fn cute_eyes(
        &mut self,
        head: Joint,
        x_front: f32,
        half_y: f32,
        z_eye: f32,
        size: f32,
        blink_h: f32,
        happy: f32,
        sleep: f32,
    ) {
        let smile = ease_walk((happy - 0.25) / 0.33);
        let open = blink_h * (1. - ease_walk(happy * 4.));

        for side in SIDES {
            let eye = head
                .child(v(x_front, side * half_y, z_eye), 0., 0., 0.)
                .scaled(size);

            if sleep > 0.7 {
                self.block(eye, v(0.04, 0., -0.04), v(0.15, 0.93, 0.15), INK);
            } else if happy > 0.25 {
                for end in SIDES {
                    let tilt = -end * (26.0f32).to_radians() * smile;
                    let arc = eye.child(v(0.05, end * 0.25, 0.), 0., 0., tilt);

                    self.block(arc, [0.; 3], v(0.16, 0.69, 0.23), INK);
                }
            } else {
                // Step the silhouette in both axes. Keep the catchlight on the
                // front face so it follows a blink without an extra box.
                let height = open.max(0.16);
                let ink = if open > 0.28 { INK | GLAZE } else { INK };
                self.block(eye, v(0.03, 0., 0.), v(0.16, 1., height * 0.76), INK);
                self.block(eye, v(0.06, 0., 0.), v(0.19, 0.78, height * 1.06), ink);
            }

            let cheek = v(0.02, side * 0.29, -0.85);
            self.block(eye, cheek, v(0.11, 0.75, 0.42 + 0.09 * smile), BLUSH);
        }
    }

    fn link(&mut self, frame: Joint, [x, y, z]: V3, to: V3, w: f32, d: f32, tint: u32) {
        let dx = to[0] - x;
        let dy = to[1] - y;
        let dz = z - to[2];
        let yaw = dy.atan2(dx);
        let arm = frame.child(v(x, y, z), yaw, dx.hypot(dy).atan2(dz), 0.);
        let length = dx.hypot(dy).hypot(dz);

        let inset = (length * 0.32).min(0.7);
        self.block(
            arm,
            v(0., 0., (inset - length) * 0.5),
            v(w, d, length + 0.44 - inset),
            tint,
        );
    }
}

pub(super) struct Colony {
    field: Habitat,
    track: Option<Path>,
    visit: Option<Path>,
    chick: Option<Path>,
    mask: [u8; 1296],
    bottom: [u8; 1296],
    top: [u8; 1296],
    pub views: [V3; 4],
}

impl std::ops::Deref for Colony {
    type Target = Habitat;

    fn deref(&self) -> &Habitat {
        &self.field
    }
}

impl Colony {
    pub fn new(seed: u32, biome: u8, values: &[f32], paths: &[u8], columns: &[u8; 20736]) -> Self {
        let mut field = wild::habitat(values, biome as i32);

        if field.species == 8 {
            field.z += flight::BOUGH_HEIGHT;
        }

        let deck = (field.scene == 3).then_some([field.x, field.y]);
        let heights = paths[80..1376].try_into().unwrap();
        let path = |k: usize, kind: usize, lane| {
            Path::new(heights, deck, &paths[k..k + 40], kind, seed, k as u32, lane)
        };
        let track = path(0, field.species, 0.);
        let visit = path(40, field.guest as usize, 0.);
        let chick = if field.guest == 12 {
            // The outer bend of the farm trail clears the terrace on the
            // inside and leaves space for the hen to turn with open wings.
            path(40, 12, -6.42)
        } else {
            None
        };

        let views = wild::plan_routes(&mut field, columns, track.as_ref(), visit.as_ref());
        let mut colony = Self {
            field,
            track,
            visit,
            chick,
            mask: [0; 1296],
            bottom: [255; 1296],
            top: [0; 1296],
            views,
        };

        // Keep vegetation away from the route and limit dynamic shadows to
        // the surface at foot height, including mirrored bridge approaches.
        for (path, radius) in [(&colony.track, 14.), (&colony.visit, 12.)] {
            let Some(path) = path else {
                continue;
            };
            let reach = radius + 2.5;
            let steps = path.span.ceil() as usize;
            for n in 0..=steps {
                let p = path.at(path.span * n as f32 / steps as f32);
                let [x, y, _] = colony.point(p.x, p.y, 0.);
                let z = path.surface(p.x, p.y);
                let cells =
                    |u: f32| ((u - reach) as usize >> 2)..=((u + reach) as usize >> 2).min(35);
                for j in cells(y) {
                    for i in cells(x) {
                        let index = i + j * 36;
                        let dx = (4 * i + 2) as f32 - x;
                        let dy = (4 * j + 2) as f32 - y;
                        let d = dx * dx + dy * dy;
                        if d > reach * reach {
                            continue;
                        }
                        if d < radius * radius {
                            let zone = if d < (radius - 6.).powi(2) { 2 } else { 1 };
                            colony.mask[index] = colony.mask[index].max(zone);
                        }

                        colony.bottom[index] = colony.bottom[index].min(z);
                        colony.top[index] = colony.top[index].max(z);
                    }
                }
            }
        }
        colony
    }

    fn cell(x: f32, y: f32) -> usize {
        (x as usize >> 2).min(35) + 36 * (y as usize >> 2).min(35)
    }

    pub fn corridor(&self, x: f32, y: f32) -> u8 {
        self.mask[Self::cell(x, y)]
    }

    pub fn near_feet(&self, x: f32, y: f32, z: f32) -> bool {
        let i = Self::cell(x, y);
        z + 6. >= self.bottom[i] as f32 && z <= self.top[i] as f32 + 2.
    }

    #[cfg(test)]
    fn pose(&self, clock: f32, yaw: f32, tilt: f32) -> Pose {
        self.sample(clock, &mut Rig::fixture(yaw, tilt, None))
    }

    #[cfg(test)]
    fn draw(&self, clock: f32, yaw: f32, tilt: f32, quads: &mut Vec<Quad>) -> Pose {
        quads.clear();
        self.sample(clock, &mut Rig::fixture(yaw, tilt, Some(quads)))
    }

    fn sample(&self, clock: f32, rig: &mut Rig<'_>) -> Pose {
        let a = &self.field;
        let t = clock + a.phase;
        let feet = |m: &Motion<'_>| a.point(m.x, m.y, m.ground as f32);
        let mut shadows = [ABSENT; 4];
        let mut first = ABSENT;
        let mut second = ABSENT;
        let mut other = None;

        match a.species {
            6 => {
                first = rig.seabird(a, t, 0.);
                other = Some(rig.seabird(a, t, 1.));
                shadows[1] = rig.skiff(a, t);
                for n in [0., 1., 2.] {
                    rig.fish(a, t, n);
                }
            }
            8 => first = rig.songbird(a, t),
            7 => {}
            kind => {
                if let Some(path) = &self.track {
                    let m = Motion {
                        path,
                        step: rig.step(path, clock, 0.),
                    };
                    shadows[0] = feet(&m);
                    first = if kind == 0 {
                        rig.bamboo_bear(a, &m, t)
                    } else {
                        let scale = match a.scene {
                            3 => BRIDGE_SCALE,
                            0 => 0.93,
                            _ => 1.,
                        };
                        rig.walker(a, t, kind, &m, scale)
                    };
                }
            }
        }

        if a.swim != 0. {
            shadows[1] = rig.duckling(a, t, 0.);
            shadows[2] = rig.duckling(a, t, 1.);
            if rig.quads.is_some() && a.swim > 6. {
                rig.duckling(a, t, 2.);
                rig.fish(a, t, 0.);
                rig.fish(a, t, 1.);
            }

            if a.species == 7 {
                first = shadows[1];
            } else {
                second = shadows[1];
            }
        }

        if let Some(path) = &self.visit {
            rig.actor = Actor::Guest;
            let m = Motion {
                path,
                step: rig.step(path, clock, 0.),
            };
            shadows[3] = feet(&m);
            second = match a.guest {
                12 => {
                    let hen = rig.chicken(a, t, 0., &m);
                    if rig.quads.is_some()
                        && let Some(path) = &self.chick
                    {
                        rig.actor = Actor::Chick;
                        let chick = Motion {
                            path,
                            step: rig.step(path, clock, 0.69),
                        };
                        rig.chicken(a, t, 1., &chick);
                    }
                    hen
                }
                13 | 14 => {
                    if m.swim > 0. {
                        shadows[2] = a.point(m.x, m.y, m.z);
                    }
                    rig.coast(a, t, &m, a.guest == 13)
                }
                kind => rig.walker(a, t + 2.8, kind as usize, &m, 0.83),
            };
        }

        if rig.quads.is_some() {
            if matches!(a.scene, 0 | 1) && !matches!(a.bio, 1 | 2) {
                rig.apiary(a, t, 0.);
                rig.apiary(a, t, 1.);
            }
            if matches!(a.scene, 4 | 6) {
                rig.fire(a, t);
            }
            if a.scene == 6 {
                rig.breeze(a.root, t, v(113., 44.5, 54.));
            }
            if a.home == 5 {
                rig.wheel(a, t);
            }
        }
        Pose {
            fox: first,
            duck: second,
            chick: other.unwrap_or(second),
            gait: [0.; 2],
            shadows,
        }
    }
}

#[cfg(test)]
mod tests {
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
            5, 2, 8, 0, 95, 20, 15, 5, 102, 29, 15, 5, 112, 42, 16, 4, 118, 54, 18, 0, 124, 69, 20,
            3,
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
            7, 3, 7, 0, 24, 56, 32, 1, 34, 68, 28, 0, 48, 68, 29, 0, 64, 68, 29, 4, 80, 68, 29, 0,
            94, 68, 28, 0, 106, 58, 32, 3,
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
            7, 3, 7, 0, 25, 49, 32, 1, 35, 60, 28, 0, 49, 60, 29, 0, 65, 60, 29, 4, 81, 60, 29, 0,
            95, 60, 28, 0, 107, 44, 32, 3,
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
                        let [x, y, z]: V3 =
                            std::array::from_fn(|k| q[k] + u * q[k + 4] + w * q[k + 7]);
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
}
