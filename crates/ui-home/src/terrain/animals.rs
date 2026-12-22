//! Rigid joints in model space. Each visible box face becomes one instanced quad.
//! The camera, contact shadows and click targets all use the same sampled pose.

use super::{Quad, V3, World, v};
use std::f32::consts::PI;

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
}

pub(super) struct Animals<'a> {
    pub quads: &'a mut Vec<Quad>,
    pub world: World,
    pub time: f32,
}

impl Animals<'_> {
    fn cube(&mut self, joint: Joint, center: V3, size: V3, color: u32) {
        let rgb = [16, 8, 0].map(|n| ((color >> n) & 255) as f32);
        let corner: V3 = std::array::from_fn(|k| center[k] - size[k] * 0.5);
        let edges: [V3; 3] = std::array::from_fn(|k| joint.basis[k].map(|n| n * size[k]));

        for axis in 0..3 {
            let [x, y, z] = joint.basis[axis];
            for dir in [-1., 1.] {
                let light = (-0.52 * x - 0.75 * y + z) * dir;
                let shade = 0.76 + 0.14 * z * dir + light.max(0.) * 0.23;
                let mut base = corner;

                if dir > 0. {
                    base[axis] += size[axis];
                }

                let mut quad = [0.; 21];
                quad[..3].copy_from_slice(&joint.point(base));
                quad[3] = 40.;
                quad[4..7].copy_from_slice(&edges[(axis + 1) % 3]);
                quad[7..10].copy_from_slice(&edges[(axis + 2) % 3]);
                quad[10..13].copy_from_slice(&rgb.map(|c| c * shade));
                self.quads.push(quad);
            }
        }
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
