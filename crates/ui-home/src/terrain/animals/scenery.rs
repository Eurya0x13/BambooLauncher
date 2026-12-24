use super::*;

impl Rig<'_> {
    pub(super) fn songbird(&mut self, a: &Habitat, t: f32) -> V3 {
        self.actor = Actor::Lead;
        let clock = self.clock(t - a.phase) + a.phase;
        let f = (((clock + 2.) % 12. - 4.) / 6.42).clamp(0., 1.);
        let phase = 2. * PI * f * f * (3. - 2. * f);
        let fly = f32::sin(PI * f);
        let air = f32::min(1., fly * 4.);
        let x = a.x + 17. * f32::sin(phase);
        let y = a.y - 20. * (1. - f32::cos(phase));
        let z = a.z + 18. * fly + 0.26 * f32::sin(t * 16.) * air + a.lift(phase) * air;
        let focus = a.point(x, y, z + 2.);
        if self.quads.is_none() {
            return focus;
        }

        let mut feet = a
            .root
            .child(v(x, y, z + 1.59 * 1.24), -phase - 0.42, 0., 0.26 * air);
        let e = self.express(feet, air, air, false, 5.);

        feet.pos[2] += 1.92 * e.bounce;
        self.tit(feet.scaled(1.24), e, t, air, 0x4c86ab);

        focus
    }

    pub(super) fn apiary(&mut self, a: &Habitat, t: f32, n: f32) {
        let r = 3.42 + 0.62 * f32::cos(t * 0.7);
        let phase = t * 1.46 + n * PI;
        let x = a.bees[0] + r * f32::sin(phase);
        let y = a.bees[1] + 3.2 * f32::cos(phase);
        let z = a.bees[2] + 2.61 * f32::sin(phase * 0.73) + 0.31 * f32::cos(t * 7.);
        let body = a
            .root
            .child(v(x, y, z), -phase, 0.31 * f32::sin(t * 3.42), 0.);
        self.illuminate(body.pos);

        self.rounded_box(body, [0.; 3], v(3.27, 2.78, 2.69), 0xffcd62, 0.22);
        self.cute_eyes(body, 1.635, 0.67, -0.16, 0.57, blink(t + n), 0., 0.);

        for s in SIDES {
            let stripe = v(-0.34 + s * 0.67, 0., 0.);
            self.block(body, stripe, v(0.55, 2.88, 1.69), 0x885333);
            self.block(body, stripe, v(0.51, 1.68, 2.75), 0x885333);
            let antenna = body.child(v(1., s * 0.68, 1.01), 0., -0.31, -s * 0.34);
            self.block(antenna, v(0., 0., 0.29), v(0.19, 0.21, 0.79), 0x694435);

            let wing = body.child(
                v(-0.47, s * 0.49, 1.26),
                s * 0.28,
                0.,
                s * (0.54 + 0.64 * f32::sin(t * 31. + n)),
            );

            self.block(wing, v(0., s * 1.02, 0.), v(1.42, 2.08, 0.19), 0xc6e8ed);
            self.block(wing, v(0., s * 1.27, 0.), v(1.02, 1.91, 0.25), 0xeefbff);
        }
    }

    pub(super) fn breeze(&mut self, parent: Joint, t: f32, origin: V3) {
        let mut part = parent.child(origin, 0., 0., 0.);
        self.illuminate(part.pos);

        for n in 0..8 {
            let n = n as f32;
            part = part.child(
                v(if n != 0. { 1.45 } else { 0. }, 0., 0.),
                0.22 * f32::sin(4.8 * t - n * 0.94),
                0.04 * f32::cos(3.1 * t - n * 0.66),
                0.,
            );
            self.block(
                part,
                v(0.73, 0., 0.),
                v(1.63, 0.43, 5.34),
                if n == 1. { OAT } else { 0xe44029 },
            );
        }
    }

    pub(super) fn skiff(&mut self, a: &Habitat, t: f32) -> V3 {
        let body = a.root.child(
            v(
                66. + 1.98 * f32::sin(0.71 * t),
                27. + 2.18 * f32::cos(0.65 * t),
                15. + 0.29 * f32::sin(t * 2.7),
            ),
            0.13 + 0.17 * f32::sin(t * 0.67),
            0.034 * f32::sin(t * 2.3),
            0.071 * f32::cos(t * 1.66),
        );
        self.illuminate(body.pos);
        let focus = body.point(v(0., 0., 1.));
        if self.quads.is_none() {
            return focus;
        }

        for i in 0..3 {
            let i = i as f32;
            self.block(
                body,
                v(0., 0., i + 0.41),
                v(17.84 + i * 2., 6.54 + i * 2., 1.24),
                if i == 2. { 0xae572e } else { 0x60372a },
            );
        }

        self.block(body, v(0., 0., 2.96), v(18.7, 8.32, 0.46), 0xe39e56);
        self.block(body, v(0., 0., 15.), v(1.54, 1.43, 26.), 0x64372c);
        self.block(body, v(0., 0., 4.65), v(22.3, 1.12, 0.91), 0x674032);

        for j in 0..12 {
            let j = j as f32;
            let width = (12. - j) * 0.86;
            let rise = 0.71 * f32::sin(j * 0.26) * f32::sin(t * 1.7);

            for s in SIDES {
                self.block(
                    body,
                    v(s * (width * 0.5 + 1.), rise, j * 1.61 + 6.),
                    v(width, 0.63, 1.65),
                    if j < 2. { 0xc55129 } else { OAT },
                );
            }
        }

        self.breeze(body, t, v(0., 0., 26.));

        focus
    }

    pub(super) fn wheel(&mut self, a: &Habitat, t: f32) {
        let rotor = a.root.child(
            v(a.cx, a.cy - 19., a.base + 24.),
            0.,
            t * 0.49 + 0.14 * f32::sin(0.8 * t),
            0.,
        );

        self.illuminate(rotor.pos);
        for k in 0..4 {
            let k = k as f32;
            let vane = rotor.child(v(0., 0., 0.), 0., k * PI * 0.5, 0.);

            self.block(vane, v(11., 0., 0.), v(22., 1.61, 1.41), 0x65321e);
            self.block(vane, v(13.8, 0., 3.13), v(15.6, 0.69, 5.18), OAT);

            for j in 0..4 {
                let j = j as f32;
                self.block(
                    vane,
                    v(6. + j * 5., -0.54, 3.1),
                    v(0.38, 0.55, 5.6),
                    0xb7986a,
                );
            }

            self.block(vane, v(20.34, -0.43, 3.16), v(1.67, 0.25, 5.28), 0xbe4327);
        }

        self.block(rotor, v(0., 0., 0.), v(4.13, 5., 4.13), 0x553427);
        self.block(rotor, v(0., -2.75, 0.), v(2.3, 0.53, 2.3), 0xc58142);
    }

    pub(super) fn fire(&mut self, a: &Habitat, t: f32) {
        let grove = a.scene == 4;
        let f = (if grove {
            a.root.child(v(72., 72., 43.), 0., 0., 0.)
        } else {
            a.root.child(v(107., 22., 27.), 0., 0., 0.)
        })
        .scaled(if grove { 1. } else { 0.53 });

        self.illuminate(f.pos);
        for j in 0..9 {
            let j = j as f32;
            let phase = 2. * PI * j / 9.;
            let h = 6. + 1.84 * f32::sin(6.8 * t + 4. * phase) + 1.44 * f32::sin(t * 9. + phase);
            let cell = f.child(
                v(3.25 * f32::cos(phase), 3.25 * f32::sin(phase), -0.6),
                phase,
                0.2 * f32::cos(t * 4. + phase),
                0.,
            );

            self.block(
                cell,
                v(0., 0., h * 0.5),
                v(2.27, 2.47, h),
                if j % 2. != 0. { 0xff5120 } else { 0xf79515 },
            );
            self.block(
                cell,
                v(0.42, 0., h * 0.27),
                v(2.38, 2.66, h * 0.52),
                0xffcb21,
            );
        }

        for k in 0..5 {
            let k = k as f32;
            let h = 8. + 3.4 * f32::sin(t * 5.9 + k * 4.);

            self.block(
                f,
                v(1.4 * f32::cos(k * 4.), 1.4 * f32::sin(k * 4.), h * 0.5),
                v(2.61, 2.59, h),
                0xffda45,
            );
        }

        for j in 0..16 {
            let j = j as f32;
            let cycle = (t * 0.59 + j * 0.618) % 1.;
            let size = (1. - cycle) * 1.33;

            self.block(
                f,
                v(
                    3.62 * f32::sin(t + j * 8.) + cycle.powi(2) * 5.,
                    f32::cos(j + t * 0.9) * 3.34,
                    5. + cycle * 20.,
                ),
                v(size, size, 1.7 * size),
                if j % 2. != 0. { 0xffbe25 } else { 0xff6634 },
            );
        }
    }
}
