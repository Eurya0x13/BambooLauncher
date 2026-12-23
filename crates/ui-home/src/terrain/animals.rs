//! Rigid joints in model space. Each visible box face becomes one instanced quad.
//! The camera, contact shadows and click targets all use the same sampled pose.

mod contact;
mod herd;
mod scenery;
mod shore;
mod trail;
mod wild;

use super::{Quad, V3, World, v};
use contact::{Motion, Shell};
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
}

impl Animals<'_> {
    fn cube(&mut self, joint: Joint, center: V3, size: V3, color: u32) {
        joint.emit(self.quads, center, size, color, None);
    }

    pub fn pose(&mut self, close: f32) -> Pose {
        self.quads.clear();
        self.finch();
        let (fox, gait) = self.fox(close);

        Pose {
            fox,
            gait,
            duck: self.duck(false),
            chick: self.duck(true),
            shadows: [ABSENT; 4],
        }
    }

    fn fox(&mut self, close: f32) -> (V3, [f32; 2]) {
        let t = self.time;
        let cycle = t * PI / 6.8 - 0.80;
        let (swing, stride) = cycle.sin_cos();
        let x = self.world.bridge() + 10.7 * swing;
        let y = 66. - 1.06 * stride;
        let speed = (stride.abs() * 1.3).min(1.);
        let turn = (2.59 * swing).atan2(10.7 * stride);
        let phase = swing * PI * 3.3;
        let z = 29. + speed * 0.20 * phase.sin().abs() + 0.06 * (3. * t).sin();
        let body = Joint::ROOT.child(v(x, y, z), turn, 0., 0.);
        let snow = self.world.index() == 1;
        let (coat, back) = if snow {
            (0xc4e5f4, 0x9abaca)
        } else {
            (0xed6322, 0xbf4217)
        };
        let cream = 0xffefd7;
        let black = 0x282025;

        for h in [-1., 1.] {
            for side in [-1., 1.] {
                let f = phase + if side * h > 0. { PI } else { 0. };
                let lift = f.sin().max(0.);
                let leg = body.child(v(h * 2.85, side * 1.63, 4.), 0., 0.44 * f.cos() * speed, 0.);
                let color = if h > 0. { coat } else { back };
                self.cube(leg, v(0., 0., -0.72), v(1.7, 1.42, 2.28), color);

                let foot = leg.child(v(0., 0., -1.72), 0., -h * speed * 0.62 * lift, 0.);
                self.cube(foot, v(0., 0., -1.14), v(1.16, 1.13, 2.33), black);
                self.cube(foot, v(0.24, 0., -2.), v(1.6, 1.23, 0.58), black);
            }
        }

        self.cube(body, v(0., 0., 5.03), v(8.45, 4.49, 4.24), coat);
        self.cube(body, v(-0.45, 0., 6.96), v(7.2, 4.07, 0.68), back);
        self.cube(body, v(1., 0., 3.3), v(6.9, 4.56, 1.04), cream);
        self.cube(body, v(3.68, 0., 5.6), v(2.25, 4.8, 4.46), cream);
        let head = body.child(
            v(4.33, 0., 7.54),
            (-0.28 - 0.06 * close) * (t * 1.78).sin() + 0.07 * (t * 2.5).sin() - 0.20 * stride,
            0.075 * (t * 2.71).cos() - 0.42 * (t * 1.54).cos().max(0.).powi(8),
            0.056 * (t * 2.24).sin(),
        );
        self.cube(head, v(0.26, 0., 0.18), v(4.75, 5.35, 4.3), coat);
        self.cube(head, v(0.52, 0., -1.13), v(4.5, 5.57, 1.5), cream);
        self.cube(head, v(3.01, 0., -0.87), v(2.35, 2.52, 1.6), cream);
        self.cube(head, v(4.19, 0., -0.36), v(0.58, 1.62, 0.92), black);

        for side in [-1., 1.] {
            let twitch = (t * 4. + side * 0.32).sin().max(0.).powi(18);
            let ear = head.child(
                v(-0.78, side * 1.94, 2.23),
                0.1 * side,
                0.,
                side * (-0.14 + 0.40 * twitch),
            );
            self.cube(ear, v(0., 0., 0.88), v(1.2, 1.36, 2.36), back);
            self.cube(ear, v(0., 0., 2.05), v(1.27, 1.04, 0.86), black);
            self.cube(ear, v(0.64, 0., 0.95), v(0.12, 0.79, 1.25), cream);

            let blink = if (3.35 * t).cos() > 0.988 { 0.17 } else { 0.91 };
            self.cube(
                head,
                v(2.65, side * 2.20, 0.21),
                v(0.32, 0.98, blink),
                0x17181d,
            );
            self.cube(
                head,
                v(2.36, side * 2.68, 0.21),
                v(0.81, 0.14, blink),
                0x17181d,
            );
            self.cube(head, v(2.66, side * 1.94, 0.81), v(0.10, 1.09, 0.19), cream);
            self.cube(
                head,
                v(2.82, side * 2.07, 0.38),
                v(0.12, 0.2, blink * 0.2),
                cream,
            );
        }

        let mut tail = body.child(
            v(-3.76, 0., 5.38),
            0.32 * (t * 2.72).sin(),
            0.32 + 0.12 * (t * 2.3).cos(),
            0.,
        );
        for (k, d) in [1.8, 2.68, 3.08, 2.72, 1.87].into_iter().enumerate() {
            let tint = match k {
                0 => back,
                1 | 2 => coat,
                _ => cream,
            };
            self.cube(tail, v(-0.87, 0., 0.), v(2.11, d, d), tint);
            tail = tail.child(
                v(-1.73, 0., 0.),
                0.11 * (t * 2.72 - k as f32 * 0.46).sin(),
                -0.22 + 0.05 * (t * 3.).sin(),
                0.,
            );
        }

        ([x, y, 34.7], [turn.cos(), turn.sin()])
    }

    fn duck(&mut self, small: bool) -> V3 {
        let t = self.time;
        let baby = u8::from(small) as f32;
        let phase = t * 0.446 - baby * 1.66;
        let y = 19. + 7.2 * phase.sin();
        let river = |y| self.world.river(y);
        let x = river(y) + 2.95 * phase.cos();
        let dy = 7.2 * phase.cos();
        let dx = (river(y + 0.05) - river(y - 0.05)) * 10. * dy - 2.95 * phase.sin();
        let beat = t * 3.64 + phase;
        let mut body = Joint::ROOT.child(
            v(x, y, 15.20 + 0.18 * beat.sin()),
            dy.atan2(dx),
            0.048 * beat.sin(),
            0.08 * beat.cos(),
        );
        if small {
            body.basis = body.basis.map(|axis| axis.map(|n| n * 0.66));
        }

        let (color, wing) = if small {
            (0xffcb52, 0xf39e21)
        } else {
            (0xfff4cf, 0xe1dfce)
        };
        self.cube(body, v(0., 0., 0.68), v(5.9, 3.52, 2.68), color);
        self.cube(body, v(-3., 0., 1.48), v(1.08, 2.39, 1.64), color);
        let head = body.child(
            v(1.96, 0., 1.72),
            0.22 * (t * 1.96).sin(),
            -0.91 * (t * 1.55 - baby * 2.4).cos().max(0.).powi(12),
            0.,
        );
        self.cube(head, v(0.12, 0., 1.44), v(2.56, 2.53, 2.69), color);
        self.cube(head, v(1.83, 0., 0.86), v(1.4, 1.74, 0.58), 0xf88b18);

        for k in [-1., 1.] {
            self.cube(head, v(1.23, k * 1.10, 1.72), v(0.5, 0.49, 0.50), 0x161920);
            self.cube(body, v(-0.66, k * 1.68, 0.85), v(3.88, 0.72, 1.72), wing);
        }
        v(x, y, 15.65)
    }

    fn finch(&mut self) {
        let t = self.time;
        let f = (((t + 1.34) % 13. - 6.4) / 5.35).clamp(0., 1.);
        let phase = 2. * PI * f * f * (3. - 2. * f);
        let arc = (PI * f).sin();
        let air = (arc * 4.38).clamp(0., 1.);
        let wing = t * 19.;
        let yaw = phase - 1.15 - 0.25 * (t * 1.75).sin() * (1. - air);
        let i = self.world.index();
        let x = if i == 2 { 109. } else { 116. } + 16. * phase.sin();
        let y = if i == 2 { 100. } else { 99. } - 13. * (1. - phase.cos());
        let perch = [24., 24., 27., 34., 24.][i];
        let z = self.world.elevation() + perch + arc * (12.1 + (phase * 2.).sin() * 1.8);
        let body = Joint::ROOT.child(
            v(x, y, z + 1.59 + 0.17 * wing.sin() * air),
            yaw,
            0.025 * (t * 2.35).sin() + 0.16 * arc * (PI * f).cos(),
            -0.22 * air,
        );
        let head = body.child(
            v(1., 0., 0.84),
            0.44 * (3.1 * t).sin(),
            -0.73 * (t * 2.04).cos().max(0.).powi(10) * (1. - air),
            0.,
        );
        let feather = if i == 1 { 0x47677a } else { 0x176580 };
        self.cube(body, v(0., 0., 0.05), v(2.97, 1.96, 1.91), feather);
        self.cube(body, v(0.4, 0., -0.49), v(2.52, 2.05, 0.93), 0xffd38a);
        self.cube(head, v(0., 0., 0.37), v(1.82, 1.91, 1.64), 0x205268);
        self.cube(head, v(1.09, 0., 0.12), v(0.84, 0.84, 0.47), 0xea891c);

        let tail = body.child(v(-1.1, 0., 0.12), 0., -0.24 - 0.14 * (4.3 * t).sin(), 0.);
        self.cube(tail, v(-1.12, 0., 0.), v(2.34, 1.24, 0.54), 0x1a425c);
        for side in [-1., 1.] {
            self.cube(
                head,
                v(0.39, side * 0.949, 0.41),
                v(0.45, 0.23, 0.44),
                0x121622,
            );
            self.cube(
                head,
                v(-0.18, side * 0.96, 0.1),
                v(0.71, 0.19, 0.43),
                0xeef6e9,
            );
            let flap = (1. - air) * 1.41 + air * (0.23 + 1.03 * wing.sin());
            let arm = body.child(v(0., side * 0.91, 0.58), 0., 0., -side * flap);
            self.cube(
                arm,
                v(-0.08, side * 0.86, 0.),
                v(2.22, 1.83, 0.38),
                0x438ba1,
            );
            let wrist = (1. - air) * 1.28 + air * 0.36 * wing.cos();
            let tip = arm.child(v(-0.49, side * 1.56, 0.), 0., 0., side * wrist);

            if air > 0.08 {
                self.cube(tip, v(0., side * 1.06, 0.), v(1.42, 2.14, 0.32), 0x1e4d71);
            }

            let foot = body.child(v(0.2, side * 0.53, -0.85), 0., -air * 1.25, 0.);
            self.cube(foot, v(0., 0., -0.36), v(0.24, 0.17, 0.83), 0x633b25);
            self.cube(foot, v(0.18, 0., -0.71), v(0.62, 0.29, 0.18), 0xce7a25);
        }
    }
}

impl Joint {
    fn emit(self, quads: &mut Vec<Quad>, center: V3, size: V3, color: u32, view: Option<V3>) {
        let rgb = [16, 8, 0].map(|n| ((color >> n) & 255) as f32);
        let corner: V3 = std::array::from_fn(|k| center[k] - size[k] * 0.5);
        let edges: [V3; 3] = std::array::from_fn(|k| self.basis[k].map(|n| n * size[k]));

        for axis in 0..3 {
            let [x, y, z] = self.basis[axis];
            let front = view.map(|[u, v, w]| x * u + y * v + z * w > 0.);
            for dir in [-1., 1.] {
                if front.is_some_and(|positive| positive != (dir > 0.)) {
                    continue;
                }

                let light = (-0.52 * x - 0.75 * y + z) * dir;
                let shade = if view.is_some() {
                    0.79 + 0.14 * z * dir + light.max(0.) * 0.21
                } else {
                    0.76 + 0.14 * z * dir + light.max(0.) * 0.23
                };
                let mut base = corner;

                if dir > 0. {
                    base[axis] += size[axis];
                }

                let mut quad = [0.; 21];
                quad[..3].copy_from_slice(&self.point(base));
                quad[3] = 40.;
                quad[4..7].copy_from_slice(&edges[(axis + 1) % 3]);
                quad[7..10].copy_from_slice(&edges[(axis + 2) % 3]);
                quad[10..13].copy_from_slice(&rgb.map(|c| c * shade));
                quads.push(quad);
            }
        }
    }
}

const SIDES: [f32; 2] = [-1., 1.];
const ABSENT: V3 = [-300.; 3];
const INK: u32 = 0x24232c;
const OAT: u32 = 0xfff2d7;
const MILK: u32 = 0xfffcf2;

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

struct Rig<'a> {
    view: V3,
    quads: Option<&'a mut Vec<Quad>>,
}

impl Rig<'_> {
    fn block(&mut self, joint: Joint, center: V3, size: V3, color: u32) {
        if let Some(out) = self.quads.as_deref_mut() {
            joint.emit(out, center, size, color, Some(self.view));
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
        let deck = (field.scene == 3).then_some([field.x, field.y]);
        let heights = paths[80..1376].try_into().unwrap();
        let path = |k: usize, kind: usize, lane| {
            Path::new(heights, deck, &paths[k..k + 40], kind, seed, k as u32, lane)
        };
        let track = path(0, field.species, 0.);
        let visit = path(40, field.guest as usize, 0.);
        let chick = if field.guest == 12 {
            path(40, 12, 4.36)
        } else {
            None
        };

        wild::flight_paths(&mut field, columns);
        let views = wild::views_for(&field, columns, track.as_ref(), visit.as_ref());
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
    pub fn pose(&self, clock: f32, yaw: f32, tilt: f32) -> Pose {
        self.sample(clock, yaw, tilt, None)
    }

    pub fn draw(&self, clock: f32, yaw: f32, tilt: f32, quads: &mut Vec<Quad>) -> Pose {
        quads.clear();
        self.sample(clock, yaw, tilt, Some(quads))
    }

    fn sample(&self, clock: f32, yaw: f32, tilt: f32, quads: Option<&mut Vec<Quad>>) -> Pose {
        let a = &self.field;
        let t = clock + a.phase;
        let view = v(yaw.cos() * tilt.cos(), -yaw.sin() * tilt.cos(), tilt.sin());
        let mut rig = Rig { view, quads };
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
                        step: path.walk(clock),
                    };
                    shadows[0] = feet(&m);
                    first = if kind == 0 {
                        rig.bamboo_bear(a, &m, t)
                    } else {
                        let scale = match a.scene {
                            3 => 0.81,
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
            let m = Motion {
                path,
                step: path.walk(clock),
            };
            shadows[3] = feet(&m);
            second = match a.guest {
                12 => {
                    let hen = rig.chicken(a, t, 0., &m);
                    if rig.quads.is_some()
                        && let Some(path) = &self.chick
                    {
                        let chick = Motion {
                            path,
                            step: path.walk(clock - 0.69),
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
