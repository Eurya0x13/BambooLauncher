//! Rigs for the five built-in river valleys.
use super::*;

// Both birds follow the original river ellipse. Cross the narrow bends
// faster and slow down on straights, keeping room to fold the wings at dusk.
fn paddle(world: World, clock: f32, baby: f32) -> (f32, f32, f32, f32) {
    let river = |y| world.river(y);
    let bend = (river(18.) - river(20.)) * 0.135;
    let alpha = clock * 0.446 - baby * 2.34;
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
        let y = 66. - 1.06 * stride;
        let speed = (stride.abs() * 1.3).min(1.) * self.pace();
        let turn = (2.59 * swing).atan2(10.7 * stride) + PI * ease_walk(self.turn());
        let phase = swing * PI * 3.3;
        let mut floor = Joint::ROOT.child(v(x, y, 29.), turn, 0., 0.);
        let e = self.express(floor, 0., speed, false, 13.);
        floor.pos[2] += 2.76 * e.bounce;

        let bob = speed * 0.20 * phase.sin().abs() - 2.41 * e.rest;
        let body = floor.child(v(0., 0., bob), 0., 0., 0.).torso(e, 2.78);
        let snow = world.index() == 1;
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
                let lift = f.sin().max(0.) * speed;
                let hip = v(h * 2.85, side * 1.63, 4. + bob);
                let knee = v(hip[0] + f.cos() * speed * 0.79, hip[1], 2.25 + bob * 0.62);
                let paw = v(
                    hip[0] + f.cos() * speed * 1.74 + e.rest,
                    hip[1],
                    0.32 + lift,
                );
                let color = if h > 0. { coat } else { back };

                self.link(floor, hip, knee, 1.7, 1.42, color);
                self.link(floor, knee, paw, 1.16, 1.13, black);
                self.block(floor, paw, v(1.6, 1.23, 0.64), black);
            }
        }

        self.block(body, v(0., 0., 5.03), v(8.45, 4.49, 4.24), coat);
        self.block(body, v(-0.45, 0., 6.96), v(7.2, 4.07, 0.68), back);
        self.block(body, v(1., 0., 3.3), v(6.9, 4.56, 1.04), cream);
        self.block(body, v(3.68, 0., 5.6), v(2.25, 4.8, 4.46), cream);
        let head = body.child(v(4.33, 0., 7.54), e.yaw, e.pitch, e.roll);
        self.block(head, v(0.26, 0., 0.18), v(4.75, 5.35, 4.3), coat);
        self.block(head, v(0.52, 0., -1.13), v(4.5, 5.57, 1.5), cream);
        self.block(head, v(3.01, 0., -0.87), v(2.35, 2.52, 1.6), cream);
        self.block(head, v(4.19, 0., -0.36), v(0.58, 1.62, 0.92), black);

        if e.yawn > 0.01 {
            let jaw = head.child(v(2., 0., -1.54), 0., -0.58 * e.yawn, 0.);
            self.block(jaw, v(0.97, 0., 0.), v(1.87, 1.97, 0.38), cream);
        }

        for side in [-1., 1.] {
            let twitch = pulse(t * 2.25 + side * 0.32) * (1. - e.rest);
            let ear = head.child(
                v(-0.78, side * 1.94, 2.23),
                0.1 * side,
                0.,
                side * (-0.26 + 0.23 * e.ear + 0.13 * twitch - 0.58 * e.rest),
            );
            self.block(ear, v(0., 0., 0.88), v(1.2, 1.36, 2.36), back);
            self.block(ear, v(0., 0., 2.05), v(1.27, 1.04, 0.86), black);
            self.block(ear, v(0.64, 0., 0.95), v(0.12, 0.79, 1.25), cream);

            let blink = 0.91 * e.eyes(blink(t));
            self.block(
                head,
                v(2.65, side * 2.20, 0.21),
                v(0.32, 0.98, blink),
                0x17181d,
            );
            self.block(
                head,
                v(2.36, side * 2.68, 0.21),
                v(0.81, 0.14, blink),
                0x17181d,
            );
            self.block(head, v(2.66, side * 1.94, 0.81), v(0.10, 1.09, 0.19), cream);
            self.block(
                head,
                v(2.82, side * 2.07, 0.38),
                v(0.12, 0.2, blink * 0.2),
                cream,
            );
        }

        let mut tail = body.child(
            v(-3.76, 0., 5.38),
            e.tail + across(0.19 * (t * 2.72).sin(), 1.06, e.rest),
            across(0.32 + 0.12 * (t * 2.3).cos(), 0.23, e.rest),
            0.,
        );
        for (k, d) in [1.8, 2.68, 3.08, 2.72, 1.87].into_iter().enumerate() {
            let tint = match k {
                0 => back,
                1 | 2 => coat,
                _ => cream,
            };
            self.block(tail, v(-0.87, 0., 0.), v(2.11, d, d), tint);
            tail = tail.child(
                v(-1.73, 0., 0.),
                across(0.11 * (t * 2.72 - k as f32 * 0.46).sin(), 0.56, e.rest),
                across(-0.22 + 0.05 * (t * 3.).sin(), -0.12, e.rest),
                0.,
            );
        }

        ([x, y, 34.7], [turn.cos(), turn.sin()])
    }

    fn duck(&mut self, world: World, t: f32, small: bool) -> V3 {
        self.actor = if small { Actor::Young } else { Actor::Duck };
        let baby = u8::from(small) as f32;
        let (x, y, heading, phase) = paddle(world, self.clock(t), baby);
        let beat = t * 3.64 + phase;
        let mut body = Joint::ROOT.child(
            v(x, y, 15.20 + 0.18 * beat.sin()),
            heading,
            0.048 * beat.sin(),
            0.08 * beat.cos(),
        );
        let e = self.express(body, 0., self.pace(), true, 5.);
        let flap = e.flutter * (t * 30.).sin();
        body = body.torso(e, 0.);
        if small {
            body.basis = body.basis.map(|axis| axis.map(|n| n * 0.66));
        }

        let (color, wing) = if small {
            (0xffcb52, 0xf39e21)
        } else {
            (0xfff4cf, 0xe1dfce)
        };
        self.block(body, v(0., 0., 0.68), v(5.9, 3.52, 2.68), color);
        self.block(body, v(-3., 0., 1.48), v(1.08, 2.39, 1.64), color);
        let head = body.child(
            v(1.96 - 1.23 * e.rest, 0., 1.72 - 0.52 * e.rest),
            e.yaw + 0.37 * flap + 2.28 * e.rest,
            e.pitch - 0.88 * pulse(t * 1.55 - baby * 2.4) * (1. - e.focus) * (1. - e.rest),
            e.roll,
        );
        self.block(head, v(0.12, 0., 1.44), v(2.56, 2.53, 2.69), color);
        self.block(head, v(1.83, 0., 0.86), v(1.4, 1.74, 0.58), 0xf88b18);

        for k in [-1., 1.] {
            let eye = e.eyes(blink(t + baby));
            self.block(
                head,
                v(1.23, k * 1.10, 1.72),
                v(0.5, 0.49, eye * 0.5),
                0x161920,
            );
            let lift = k * (1.35 * e.flutter + 0.81 * flap);
            let joint = body.child(v(-0.66, k * 1.68, 1.68), 0., 0., lift);
            self.block(joint, v(0., 0., -0.83), v(3.88, 0.72, 1.72), wing);
        }
        v(x, y, 15.65)
    }

    fn finch(&mut self, world: World, t: f32) {
        self.actor = Actor::Finch;
        let f = (((self.clock(t) + 1.34) % 13. - 6.4) / 5.35).clamp(0., 1.);
        let phase = 2. * PI * f * f * (3. - 2. * f);
        let arc = (PI * f).sin();
        let air = (arc * 4.38).clamp(0., 1.);
        let wing = t * 19.;
        let yaw = phase - 1.15;
        let i = world.index();
        let x = if i == 2 { 109. } else { 116. } + 16. * phase.sin();
        let y = if i == 2 { 100. } else { 99. } - 13. * (1. - phase.cos());
        let perch = [24., 24., 27., 34., 24.][i];
        let z = world.elevation() + perch + arc * (12.1 + (phase * 2.).sin() * 1.8);
        let body = Joint::ROOT.child(
            v(x, y, z + 1.59 + 0.17 * wing.sin() * air),
            yaw,
            0.16 * arc * (PI * f).cos(),
            -0.22 * air,
        );
        let e = self.express(body, air, air, false, 4.);
        let feet = body;
        let body = body.torso(e, -0.95);
        let head = body.child(v(1., 0., 0.84), e.yaw, e.pitch, e.roll);
        let feather = if i == 1 { 0x47677a } else { 0x176580 };
        self.block(body, v(0., 0., 0.05), v(2.97, 1.96, 1.91), feather);
        self.block(body, v(0.4, 0., -0.49), v(2.52, 2.05, 0.93), 0xffd38a);
        self.block(head, v(0., 0., 0.37), v(1.82, 1.91, 1.64), 0x205268);
        self.block(head, v(1.09, 0., 0.12), v(0.84, 0.84, 0.47), 0xea891c);

        let tail = body.child(v(-1.1, 0., 0.12), e.tail, -0.24 + 0.15 * e.ear, 0.);
        self.block(tail, v(-1.12, 0., 0.), v(2.34, 1.24, 0.54), 0x1a425c);
        for side in [-1., 1.] {
            self.block(
                head,
                v(0.39, side * 0.949, 0.41),
                v(0.45, 0.23, 0.44 * e.eyes(blink(t))),
                0x121622,
            );
            self.block(
                head,
                v(-0.18, side * 0.96, 0.1),
                v(0.71, 0.19, 0.43),
                0xeef6e9,
            );
            let flap = (1. - air) * 1.41 + air * (0.23 + 1.03 * wing.sin());
            let arm = body.child(v(0., side * 0.91, 0.58), 0., 0., -side * flap);
            self.block(
                arm,
                v(-0.08, side * 0.86, 0.),
                v(2.22, 1.83, 0.38),
                0x438ba1,
            );
            let wrist = (1. - air) * 1.28 + air * 0.36 * wing.cos();
            let tip = arm.child(v(-0.49, side * 1.56, 0.), 0., 0., side * wrist);

            if air > 0.08 {
                self.block(tip, v(0., side * 1.06, 0.), v(1.42, 2.14, 0.32), 0x1e4d71);
            }

            let foot = feet.child(v(0.2, side * 0.53, -0.79), 0., -air * 1.25, 0.);
            self.block(foot, v(0., 0., -0.36), v(0.24, 0.17, 0.83), 0x633b25);
            self.block(foot, v(0.18, 0., -0.71), v(0.62, 0.29, 0.18), 0xce7a25);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
