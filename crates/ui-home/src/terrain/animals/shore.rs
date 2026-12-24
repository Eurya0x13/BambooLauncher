use super::*;

impl Joint {
    fn contact_z(self, bottom: V3, [w, d]: [f32; 2]) -> f32 {
        self.point(bottom)[2] - self.basis[0][2].abs() * w - self.basis[1][2].abs() * d
    }
}

impl Rig<'_> {
    pub(super) fn seabird(&mut self, a: &Habitat, t: f32, n: f32) -> V3 {
        self.actor = if n == 0. { Actor::Lead } else { Actor::Finch };
        let cycle = self.clock(t - a.phase) * 0.52 + a.phase * 0.52 + n * 0.93;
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
        self.rounded_box(body, [0.; 3], v(5.82, 3.66, 3.11), MILK, 0.21);
        self.block(body, v(-2.83, 0., 0.22), v(2.56, 2.62, 0.91), 0xdce7ed);
        self.block(body, v(-3.84, 0., 0.23), v(1.26, 3.28, 0.66), 0xbecedb);

        let head = body.child(v(2.18, 0., 1.21), e.yaw, e.pitch, e.roll);
        self.rounded_box(head, [0.; 3], v(3.46, 3.91, 3.36), MILK, 0.2);
        self.cute_eyes(
            head,
            1.73,
            1.,
            -0.15,
            0.78,
            e.eyes(blink(t + n)),
            e.happy,
            e.rest,
        );
        self.block(head, v(2.05, 0., -0.54), v(1.08, 1.23, 0.59), 0xffb14f);
        self.block(head, v(2.51, 0., -0.61), v(0.69, 0.85, 0.5), 0xf39745);

        for s in SIDES {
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
            self.block(tip, v(-0.16, s * 4.76, 0.), v(2.13, 1.88, 0.55), 0x526478);
            self.block(tip, v(0.4, s * 5.7, 0.), v(0.93, 1.12, 0.43), 0x425566);
        }

        focus
    }

    pub(super) fn duckling(&mut self, a: &Habitat, t: f32, n: f32) -> V3 {
        self.actor = match n as usize {
            0 => Actor::Duck,
            1 => Actor::Young,
            _ => Actor::Last,
        };
        let swim = self.swimming(n as usize);
        let [x, y, yaw] = a.paddle(self.clock(t - a.phase) + a.phase, swim.lag);
        let x = x - yaw.sin() * swim.side;
        let y = y + yaw.cos() * swim.side;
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
            .scaled(if n != 0. { 0.66 } else { 1. });
        let e = self.express(body, 0., self.pace(), true, 5.);
        self.waterfowl(body, e, t, n);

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
            0x67b58e,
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
        let hue = if frog { 0x9dc454 } else { 0x67b58e };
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
        if frog {
            self.rounded_box(body, v(0., 0., 1.76), v(6.2, 6.42, 3.1), hue, 0.22);
            self.block(body, v(0.18, 0., 0.88), v(5.2, 6.48, 1.26), 0xffedaf);
        } else {
            // The carapace tapers in two steps above a single pale plastron.
            self.block(body, v(0., 0., 1.13), v(8., 6.04, 1.84), 0xffe8ae);
            self.rounded_layers(
                body,
                v(-0.48, 0., 3.12),
                v(8.16, 7.08, 3.94),
                [0x418663, 0x8ec878, 0x52a268],
                0.21,
            );
        }

        let scan = if frog { 0. } else { shell.look };
        let mut head = body.child(
            v(
                if frog { 2.48 } else { 3.55 } - 1.18 * e.rest,
                0.,
                2.29 + (1.16 + 0.74 * m.swim) * scan,
            ),
            e.yaw,
            0.62 * e.pitch + 0.25 * scan,
            e.roll,
        );
        let width = if frog { 6.89 } else { 4.6 };
        let bottom = v(0.68, 0., -1.375);
        let half = [2.19, width * 0.5];
        let jaw = head.contact_z(bottom, half);
        let floor = (m.z + 0.04 + bounce - jaw).max(0.);
        head.pos[2] += floor.max(m.clearance(a, head, bottom, half, false));

        self.rounded_box(head, v(0.63, 0., 0.38), v(4.12, width, 3.28), hue, 0.18);
        let (front, half_y, level, size) = if frog {
            for s in SIDES {
                let brow = v(1.42, s * 1.88, 1.98);
                self.block(head, brow, v(2.35, 2.24, 2.48), hue);
                self.block(head, brow, v(1.93, 1.82, 2.83), hue);
                self.block(head, v(1.5, s * 2.37, 0.47), v(2.34, 2.32, 1.79), 0xb1d35e);
            }
            self.block(head, v(2.7, 0., 0.25), v(0.14, 1.55, 0.16), 0x716043);
            (2.70, 1.88, 1.74, 1.26)
        } else {
            (2.69, 1.14, 0.21, 0.94)
        };

        self.cute_eyes(
            head,
            front,
            half_y,
            level,
            size,
            e.eyes(blink(t)),
            e.happy,
            e.rest,
        );
        // Leave the blush visible above the turtle's pale lower jaw.
        let chin = if frog { 0.91 } else { 0.58 };
        self.block(
            head,
            v(1.13, 0., -1.375 + chin * 0.5),
            v(3.34, if frog { 5.48 } else { 3.71 }, chin),
            0xffefbb,
        );

        if frog {
            let swell = pulse(3.47 * t) * (1. - e.rest);
            let mut throat = head.child(v(1.85, 0., -1.17 + 0.45 * swell), 0., 0., 0.);
            let h = 1.02 + swell * 1.62;
            let floor = throat.contact_z(v(0., 0., -h * 0.5), [0.65, 1.46]);
            throat.pos[2] += (m.z + 0.04 - floor).max(0.);

            self.block(throat, v(0., 0., 0.), v(1.3, 2.92, h), 0xffde99);
        }

        for s in SIDES {
            for k in SIDES {
                if frog {
                    let swing = 0.47 * m.drive * f32::sin(m.stride);
                    let yaw = k * s * (swing + hop * 0.76);
                    let mut limb =
                        limbs.child(v(k * 2.28, s * 2.17, 0.93 + hop * 0.86), yaw, 0., -s * 0.16);

                    // Short forefeet, broad folded hind legs that fan out during the hop.
                    let hind = k < 0.;
                    let span = if hind { 2.94 } else { 1.94 };
                    let toe = v(0.13, s * span * 0.49, -0.37);
                    let width = if hind { 1.78 } else { 1.39 };
                    let floor = limb.contact_z(toe, [width * 0.5, span * 0.5]);
                    limb.pos[2] += (m.z + bounce + 0.02 - floor) * (1. - ease_walk(hop * 5.));

                    self.block(limb, v(toe[0], toe[1], 0.), v(width, span, 0.74), 0xb1d35e);

                    let knee = if hind {
                        v(2.13, 2.25, 1.86)
                    } else {
                        v(1.22, 1.26, 1.41)
                    };
                    self.block(limb, v(-0.36, s * 0.85, 0.78), knee, hue);
                } else {
                    self.flipper(base, &shell, m, t, s, k);
                }
            }
        }

        focus
    }

    pub(super) fn fish(&mut self, a: &Habitat, t: f32, n: f32) {
        let phase = t * 1.29 + n * 2.3;
        let leap = pulse(phase);
        if leap < 0.025 {
            return;
        }

        let clock = if a.swim > 6. {
            self.brain
                .as_ref()
                .map_or(t, |b| b.clock(Actor::Duck) + a.phase)
        } else {
            t
        };
        let [x, y, yaw] = a.fish_lane(clock, n);
        let frame = a
            .root
            .child(v(x, y, 13.91 + 5.48 * leap), yaw, -2.11 * phase.sin(), 0.);

        let coral = n % 2. != 0.;
        let body = if coral { 0xf5875b } else { 0x77c8c2 };
        let fin = if coral { 0xd95e49 } else { 0x4288a1 };
        self.illuminate(frame.pos);
        self.rounded_box(frame, [0.; 3], v(3.46, 2.11, 2.42), body, 0.24);
        self.block(frame, v(-0.19, 0., -0.86), v(2.41, 1.91, 0.68), 0xffe3ac);
        self.block(frame, v(0.12, 0., 1.13), v(1.29, 0.41, 0.63), fin);
        self.cute_eyes(frame, 1.73, 0.51, 0.02, 0.47, 1., 0., 0.);

        let tail = frame.child(v(-1.49, 0., 0.), 0.68 * f32::sin(13.51 * t), 0., 0.);
        for side in SIDES {
            let fork = tail.child([0.; 3], 0., side * 0.46, 0.);
            self.block(fork, v(-0.61, 0., 0.), v(1.41, 0.46, 0.94), fin);
        }
    }
}
