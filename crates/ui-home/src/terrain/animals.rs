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
mod keeper;
mod life;
mod posture;
mod pounce;
mod scenery;
mod shore;
mod social;
mod swim;
#[cfg(test)]
mod tests;
mod trail;
mod valley;
mod wild;

use super::{Quad, V3, World, lighting::LightField, v};
pub(super) use brain::WorldBrain;
use brain::{Actor, Expression};
use contact::{Motion, Patter, Shell};
use cub::Cub;
pub(super) use keeper::draw_keeper;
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

        match a.species {
            6 => {
                let boat = rig.skiff(a, t);
                first = rig.otter(boat, t);
                shadows[1] = boat.point(v(0., 0., 1.));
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
            chick: second,
            gait: [0.; 2],
            shadows,
        }
    }
}
