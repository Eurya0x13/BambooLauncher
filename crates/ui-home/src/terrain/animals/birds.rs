//! Shared shapes for the two duck families and the perch birds.
use super::*;

const DOWN: u32 = 0xffd452;
const HONEY: u32 = 0xf5b448;
const BEAK: u32 = 0xffa34b;

impl Rig<'_> {
    pub(super) fn waterfowl(&mut self, body: Joint, mut e: Expression, t: f32, n: f32) {
        let swim = self.swimming(n as usize);
        let angle = -115.0_f32.to_radians() * swim.dive;
        let rise = 0.84 * (1. - angle.cos());
        let body = body.child(v(0., 0., rise), 0., angle, swim.shake * 0.14);

        e.yaw = e.yaw * (1. - swim.dive) + swim.shake * 0.59;
        e.pitch *= 1. - swim.dive;
        e.focus = e.focus.max(swim.dive);
        e.flutter = e.flutter.max(0.58 * swim.shake.abs());

        self.diving_feet(body, t, swim.dive);
        let body = body.torso(e, 0.);
        let small = n != 0.;
        let plumage = if small { DOWN } else { MILK };
        let wing = if small { HONEY } else { 0xe8e1d4 };
        let flap = e.flutter * (t * 30.).sin();
        let dip = pulse(t * 1.55 - n * 2.4) * (1. - e.focus) * (1. - e.rest);

        self.rounded_box(body, v(0., 0., 0.84), v(4.92, 3.97, 3.13), plumage, 0.21);
        let tail = body.child(v(-1.86, 0., 1.21), 0.36 * e.tail, -0.42, 0.);
        self.block(tail, v(-0.42, 0., 0.), v(1.38, 2., 1.23), plumage);
        self.block(tail, v(-0.56, 0., 0.25), v(1.04, 1.26, 1.28), plumage);

        let neck = body.child(
            v(1.24 - 1.08 * e.rest, 0., 1.91 - 0.42 * e.rest),
            e.yaw + 0.37 * flap + 2.28 * e.rest,
            e.pitch - 0.87 * dip,
            e.roll,
        );
        let head = neck.child(v(0.09, 0., 1.2), 0., 0., 0.);
        let eyes = e.eyes(blink(t + n));
        self.rounded_box(head, [0.; 3], v(3.72, 4.1, 3.57), plumage, 0.19);
        self.cute_eyes(head, 1.86, 1.04, -0.24, 0.79, eyes, e.happy, e.rest);
        self.block(head, v(2.19, 0., -0.61), v(1.02, 1.66, 0.51), BEAK);
        self.block(head, v(2.38, 0., -0.65), v(0.99, 1.26, 0.39), BEAK);
        if small {
            let tuft = head.child(v(-0.4, 0., 1.63), 0.08, 0.64 + 0.14 * e.ear, 0.);
            self.block(tuft, v(0., 0., 0.24), v(0.65, 0.61, 0.94), DOWN);
        }

        for s in SIDES {
            let lift = 0.27 * pulse(t * 1.2 - n) * (1. - e.rest) + 1.23 * e.flutter + 0.81 * flap;
            let arm = body.child(v(-0.4, s * 1.56, 1.72), 0., -0.16, s * lift);
            self.block(arm, v(0., s * 0.21, -0.56), v(3.01, 0.94, 1.21), wing);
            self.block(arm, v(0., s * 0.22, -0.58), v(2.14, 1.04, 1.43), wing);
        }
    }

    pub(super) fn tit(
        &mut self,
        feet: Joint,
        e: Expression,
        t: f32,
        air: f32,
        brake: f32,
        blue: u32,
    ) {
        let body = feet.torso(e, -1.27);
        let tail = body.child(v(-1.07, 0., 0.1), e.tail, -0.29 + 0.16 * e.ear, 0.);
        let peck = (1. - air) * pulse(t * 2.9) * (1. - e.rest) * (1. - e.focus);
        let head = body.child(v(0.76, 0., 1.), e.yaw, e.pitch - peck * 0.63, e.roll);

        self.rounded_box(body, [0.; 3], v(3.2, 2.69, 2.54), MILK, 0.21);
        self.block(tail, v(-1., 0., 0.), v(2.33, 1.13, 0.51), blue);
        self.block(tail, v(-1.96, 0., 0.), v(0.52, 1.21, 0.45), 0x465971);
        self.rounded_box(head, [0.; 3], v(2.37, 2.74, 2.32), MILK, 0.2);
        self.cute_eyes(
            head,
            1.185,
            0.67,
            -0.16,
            0.56,
            e.eyes(blink(t)),
            e.happy,
            e.rest,
        );
        self.block(head, v(1.4, 0., -0.35), v(0.58, 0.63, 0.29), BEAK);

        let open = air.max(e.flutter);
        let beat = 29. * t;
        for s in SIDES {
            let tuft = head.child(v(-0.26, s * 0.19, 1.02), s * 0.27, 0.63 + 0.2 * e.ear, 0.);
            self.block(tuft, v(0., 0., 0.15), v(0.36, 0.3, 0.71 + s * 0.16), blue);
            self.block(head, v(-0.32, s * 1.27, 0.43), v(0.94, 0.28, 1.03), blue);

            let beat_angle = across(0.2 + beat.sin(), 0.36, brake);
            let flap = across(-1.42, beat_angle, open);
            let span = across(1.29, 1.84, open);
            let anchor = v(-0.36, s * 1.13, 0.67);
            let wing = body.child(anchor, -0.33 * brake * s, -0.28, s * flap);
            self.block(
                wing,
                v(-0.21, s * span * 0.47, 0.),
                v(2.25, span, 0.54),
                blue,
            );
            self.block(
                wing,
                v(-0.31, s * span * 0.52, 0.),
                v(1.48, span + 0.07, 0.61),
                0x82aec3,
            );

            if open > 0.04 {
                let twist = s * 0.42 * beat.cos() * (1. - brake);
                let wrist = wing.child(v(-0.4, s * 1.58, 0.), 0.12 * s, 0., twist);
                self.block(
                    wrist,
                    v(0., s * open, 0.),
                    v(1.46, 2.14 * open, 0.37),
                    0x465971,
                );
            }

            let tuck = -air * 1.21 + 1.36 * brake;
            let foot = feet.child(v(0.14, s * 0.5, -1.), 0., tuck, 0.);
            self.block(foot, v(0., 0., -0.21), v(0.28, 0.21, 0.52), 0x714737);
            self.block(foot, v(0.11, 0., -0.49), v(0.67, 0.28, 0.2), 0xe39b4f);
        }
    }
}
