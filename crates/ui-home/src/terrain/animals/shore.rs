use super::*;

impl Joint {
    fn contact_z(self, bottom: V3, [w, d]: [f32; 2]) -> f32 {
        self.point(bottom)[2] - self.basis[0][2].abs() * w - self.basis[1][2].abs() * d
    }
}

impl Rig<'_> {
    pub(super) fn seabird(&mut self, a: &Habitat, t: f32, n: f32) -> V3 {
        self.actor = if n == 0. { Actor::Lead } else { Actor::Finch };
        let cycle = self.clock(t - a.phase) * 0.52 + a.phase * 0.52 + n * 0.72;
        let rise = f32::sin(2. * cycle + 0.4);
        let x = 42. + 28. * f32::sin(cycle);
        let y = 39. - 17. * f32::cos(cycle);
        let z = 71. + 8. * rise + n * 7. + a.lift(cycle);
        let focus = a.point(x, y, z);
        if self.quads.is_none() {
            return focus;
        }

        let turn = f32::atan2(17. * f32::sin(cycle), 28. * f32::cos(cycle));
        let bank = 0.24 + 0.19 * f32::sin(cycle);
        let beat = t * 9.43 + n;
        let energy = 0.25 + 0.75 * (0.5 + 0.5 * f32::sin(t * 1.64 + n)).powi(2);
        let body = a.root.child(
            v(x, y, z + 0.37 * energy * f32::sin(beat)),
            turn,
            0.09 * rise,
            bank,
        );

        let e = self.express(body, 0., 1., false, 4.);
        let body = body.torso(e, -1.38);
        self.block(body, v(0., 0., 0.), v(7.2, 2.95, 2.76), MILK);
        self.block(body, v(-3.61, 0., 0.38), v(2.53, 3.23, 1.17), 0xdee8f4);

        let head = body.child(v(3.08, 0., 1.15), e.yaw, e.pitch, e.roll);

        self.block(head, v(0., 0., 0.), v(2.8, 2.87, 2.55), MILK);
        self.block(head, v(1.87, 0., -0.28), v(2.05, 1.28, 0.7), 0xff9820);

        for s in SIDES {
            self.block(
                head,
                v(0.73, s * 1.45, 0.12),
                v(0.55, 0.28, 0.55 * e.eyes(blink(t))),
                INK,
            );

            let flap = 0.19 + (energy + 0.56 * e.flutter) * f32::sin(beat);
            let arm = body.child(v(-0.2, s * 1.21, 0.76), s * 0.13, 0., s * flap);

            self.block(arm, v(0.03, s * 2.39, 0.), v(3.67, 5.12, 0.91), 0xd6e0e7);

            let tip = arm.child(
                v(-0.55, 4.75 * s, 0.),
                s * 0.35,
                0.,
                s * (-0.48 + 0.63 * energy * f32::sin(beat - 1.05)),
            );

            self.block(tip, v(0., s * 1.93, 0.), v(2.9, 4.15, 0.63), 0xe4e8ed);
            self.block(tip, v(-0.16, s * 4.76, 0.), v(2.13, 1.88, 0.55), 0x324559);
            self.block(tip, v(0.4, s * 5.7, 0.), v(0.93, 1.12, 0.43), 0x29364c);
        }

        focus
    }

    pub(super) fn duckling(&mut self, a: &Habitat, t: f32, n: f32) -> V3 {
        self.actor = match n as usize {
            0 => Actor::Duck,
            1 => Actor::Young,
            _ => Actor::Last,
        };
        let [x, y, yaw] = a.paddle(self.clock(t - a.phase) + a.phase, n);
        let focus = a.point(x, y, 16.5);
        if self.quads.is_none() {
            return focus;
        }

        let beat = 4.2 * t - n;
        let body = a
            .root
            .child(
                v(x, y, 15. + 0.15 * f32::sin(beat)),
                yaw,
                0.075 * f32::sin(beat),
                0.08 * f32::cos(beat),
            )
            .scaled(if n != 0. { 0.72 } else { 1. });
        let e = self.express(body, 0., self.pace(), true, 5.);
        let body = body.torso(e, 0.);
        let flap = e.flutter * (t * 30.).sin();
        let hue = if n != 0. { 0xffc535 } else { MILK };

        self.block(body, v(0., 0., 1.), v(6.61, 4.25, 3.), hue);
        self.block(body, v(-3.16, 0., 1.6), v(1.86, 3., 1.77), hue);

        let head = body.child(
            v(2.05 - 1.3 * e.rest, 0., 1.88 - 0.58 * e.rest),
            e.yaw + 0.42 * flap + 2.28 * e.rest,
            e.pitch - 0.99 * pulse(1.68 * t - n * 2.2) * (1. - e.focus) * (1. - e.rest),
            e.roll,
        );

        self.block(head, v(0.22, 0., 1.53), v(3., 2.93, 3.), hue);
        self.block(head, v(2.26, 0., 1.12), v(1.87, 2.13, 0.7), 0xf4931c);

        for s in SIDES {
            self.block(
                head,
                v(1.39, s * 1.41, 1.74),
                v(0.73, 0.32, 0.65 * e.eyes(blink(t + n))),
                INK,
            );

            let wing = body.child(
                v(0., s * 1.88, 1.86),
                0.,
                -0.07,
                s * (0.56 * pulse(t * 1.2 - n) * (1. - e.rest) + 1.23 * e.flutter + 0.83 * flap),
            );

            self.block(
                wing,
                v(-0.45, s * 0.34, -0.5),
                v(4.13, 1.09, 1.9),
                if n != 0. { 0xeb9a18 } else { 0xe6ddd1 },
            );
        }

        focus
    }

    fn flipper(
        &mut self,
        frame: Joint,
        shell: &Shell,
        m: &Motion<'_>,
        t: f32,
        side: f32,
        end: f32,
    ) {
        let drive = m.drive;
        let swim = m.swim;
        let stride = m.stride;
        let beat = f32::sin(stride) * side * end;
        let paddle = 0.39 * drive * f32::sin(stride) + 0.27 * f32::sin(t * 4.);
        let stroke = across(0.49 * drive * beat, paddle, swim);
        let yaw = end * side * stroke;
        let x = end * 2.28;
        let y = side * 2.17;
        let base = 0.82 + x * f32::sin(shell.pitch) + y * f32::sin(shell.roll);
        let u = x - 0.35 * f32::cos(yaw) - side * 2.82 * f32::sin(yaw);
        let lateral = y - 0.35 * f32::sin(yaw) + side * 2.82 * f32::cos(yaw);

        // The paddle may be on shore while the turtle is still afloat.
        let ground = |a, b| m.sample(t, a, b, 1.25) - shell.up + 0.56;
        let mid = ground((x + u) * 0.5, (y + lateral) * 0.5);
        let anchor = base.max(ground(x, y)).max(mid);
        let target = mid.max(ground(u, lateral));
        let lift = 0.4 * drive * f32::max(0., -f32::cos(stride) * side * end);
        let stroke_tip = across(
            target + lift,
            anchor - 1.17 + 0.34 * f32::sin(t * 4.1),
            swim,
        );
        let tip = stroke_tip.max(across(
            -2.,
            target,
            ease_walk((target + shell.up - 14.5) / 1.7),
        ));
        let angle = side * f32::atan2(tip - anchor, 3.26);
        let fluke = frame.child(v(x, y, anchor), yaw, 0., angle);

        self.block(
            fluke,
            v(-0.35, side * 1.73, 0.),
            v(2.02, 3.43, 1.03),
            0x45b77f,
        );
    }

    pub(super) fn coast(&mut self, a: &Habitat, t: f32, m: &Motion<'_>, frog: bool) -> V3 {
        let focus = a.point(m.lens.x, m.lens.y, m.camera + 3.);
        if self.quads.is_none() {
            return focus;
        }

        let hop = m.hop;
        let shell = if frog {
            Shell::default()
        } else {
            Shell::new(m, t)
        };
        let up = if frog {
            m.z + 0.08 - 0.165 * m.crouch
        } else {
            shell.up
        };
        let mut base = a.root.child(v(m.x, m.y, up), m.yaw, 0., 0.);
        let e = self.express(base, hop, m.drive, m.swim > 0.4, 6.);
        let bounce = 1.86 * e.bounce;
        base.pos[2] += bounce;
        let hue = if frog { 0x96ad41 } else { 0x45b77f };
        let roll = if frog {
            0.025 * f32::sin(m.stride) * m.drive
        } else {
            shell.roll
        };
        let body = base.child(
            v(0., 0., if frog { 0.04 * f32::sin(t * 2.33) } else { 0. }),
            0.,
            if frog { m.tilt } else { shell.pitch },
            roll,
        );

        let limbs = body;
        let body = body.torso(e, 0.21);
        self.block(body, v(0., 0., 1.66), v(8., 6., 2.9), hue);
        self.block(
            body,
            v(0., 0., 1.18),
            v(7., 6.2, 1.67),
            if frog { 0xf6e498 } else { 0xd3d58c },
        );

        if !frog {
            self.block(body, v(-0.54, 0., 3.), v(7.45, 6.78, 2.52), 0x206a56);

            for i in -1..2 {
                let i = i as f32;
                for j in -1..2 {
                    let j = j as f32;
                    self.block(
                        body,
                        v(i * 2.18 - 0.6, j * 2., 4.27),
                        v(2.04, 1.87, 1.68 - 0.51 * (i * i + j * j)),
                        if (i + j) % 2. != 0. {
                            0x368b54
                        } else {
                            0x51ac64
                        },
                    );
                }
            }
        }

        let scan = if frog { 0. } else { shell.look };
        let mut head = body.child(
            v(
                3.55 - 1.18 * e.rest,
                0.,
                2.29 + (1.16 + 0.74 * m.swim) * scan,
            ),
            e.yaw,
            0.62 * e.pitch + 0.25 * scan,
            e.roll,
        );
        let chin = head.contact_z(v(1.13, 0., -1.375), [1.76, 1.86]);
        head.pos[2] += (m.z + 0.04 + bounce - chin).max(0.);

        self.block(
            head,
            v(0.71, 0., 0.25),
            v(3.65, if frog { 5.25 } else { 3.59 }, 2.61),
            hue,
        );
        self.block(
            head,
            v(1.13, 0., -0.92),
            v(if frog { 3.52 } else { 3. }, 3.71, 0.91),
            0xded893,
        );

        if frog {
            let swell = pulse(3.47 * t) * (1. - e.rest);
            let mut throat = head.child(v(1.85, 0., -1.17 + 0.45 * swell), 0., 0., 0.);
            let h = 1.02 + swell * 1.62;
            let floor = throat.contact_z(v(0., 0., -h * 0.5), [0.65, 1.46]);
            throat.pos[2] += (m.z + 0.04 - floor).max(0.);

            self.block(throat, v(0., 0., 0.), v(1.3, 2.92, h), 0xffde81);
        }

        for s in SIDES {
            self.block(
                head,
                v(1.7, s * 1.74, if frog { 1.75 } else { 0.49 }),
                v(1.68, 1.17, if frog { 1.63 } else { 0.86 }),
                hue,
            );
            self.block(
                head,
                v(2.54, s * 1.74, if frog { 1.84 } else { 0.56 }),
                v(0.34, 1.18, e.eyes(blink(t))),
                INK,
            );

            for k in SIDES {
                if frog {
                    let swing = 0.47 * m.drive * f32::sin(m.stride);
                    let yaw = k * s * (swing + hop * 0.76);
                    let mut limb =
                        limbs.child(v(k * 2.28, s * 2.17, 0.93 + hop * 0.86), yaw, 0., -s * 0.16);

                    let bottom = v(-0.35, s * 1.73, -0.335);
                    // Keep the feet planted through the breath and crouch.
                    let floor = limb.contact_z(bottom, [1.01, 1.715]);
                    limb.pos[2] += (m.z + bounce + 0.02 - floor) * (1. - ease_walk(hop * 5.));

                    self.block(limb, v(-0.35, s * 1.73, 0.18), v(2.02, 3.43, 1.03), hue);
                } else {
                    self.flipper(base, &shell, m, t, s, k);
                }
            }
        }

        focus
    }

    pub(super) fn fish(&mut self, a: &Habitat, t: f32, n: f32) {
        let pool = a.scene == 2;
        let cx = if pool { 42. } else { a.px };
        let cy = if pool { 28. } else { a.py };
        let r = if pool { 9. } else { a.swim * 0.88 };
        let phase = t * 1.1 + n * 1.38 + a.phase;
        let x = cx + r * f32::sin(phase);
        let y = cy - 3.71 * f32::cos(phase);
        let leap = pulse(t * 1.29 + n * 2.3);

        if leap < 0.025 {
            return;
        }

        let frame = a.root.child(
            v(x, y, 13.91 + 5.48 * leap),
            f32::atan2(3.71 * f32::sin(phase), r * f32::cos(phase)),
            -0.96 * f32::sin(t * 1.29 + n * 2.3) * 2.2,
            0.,
        );

        self.illuminate(frame.pos);
        self.block(
            frame,
            v(0., 0., 0.),
            v(3.99, 1.57, 1.97),
            if n % 2. != 0. { 0xea6831 } else { 0x76c3c1 },
        );
        self.block(frame, v(0., 0., -0.68), v(3.32, 1.66, 0.66), 0xffd181);
        self.block(frame, v(1.34, 0., 0.32), v(0.41, 1.71, 0.49), INK);

        let tail = frame.child(v(-1.89, 0., 0.), 0.68 * f32::sin(13.51 * t), 0., 0.);

        self.block(
            tail,
            v(-0.75, 0., 0.),
            v(1.53, 0.53, 2.52),
            if n % 2. != 0. { 0xe64c20 } else { 0x147599 },
        );
    }
}
