//! Shared proportions and markings for the valley fox and the trail walkers.
use super::*;

const CREAM: u32 = 0xfff4e2;
const COCOA: u32 = 0x3b2a26;
const FLEECE: u32 = 0xfff8ec;

#[derive(Clone, Copy)]
pub(super) struct Cub {
    pub kind: usize,
    pub body: V3,
    pub head: V3,
    pub hip: f32,
    pub coat: u32,
    pub back: u32,
}

impl Cub {
    pub fn new(kind: usize) -> Self {
        // Length, width and height in the unscaled joint frame. The two fox
        // rigs share the bridge silhouette, even on reflected islands.
        let (body, head, hip, coat, back) = match kind {
            3 => ([5.2, 4.6, 4.0], [4.8, 5.8, 4.6], 2.1, 0xffdfc7, 0xe7b59d),
            4 => ([8.1, 6.6, 5.6], [5.5, 7.8, 5.1], 3.35, FLEECE, 0x8b6a56),
            9 => ([7.0, 5.1, 4.8], [5.1, 6.3, 4.9], 3.2, 0xffefd8, 0xad8062),
            10 => ([8.0, 6.4, 5.5], [5.7, 7.5, 5.4], 3.35, MILK, 0x835548),
            11 => ([6.7, 5.7, 4.7], [5.4, 6.8, 4.8], 2.5, 0xffb8b2, 0xe87f86),
            FOAL => (
                [7.8, 5.56, 5.1],
                [5.5, 6.58, 5.48],
                3.49,
                0xd48b56,
                0x734332,
            ),
            15 => ([6.0, 4.6, 3.8], [5.4, 6.2, 4.8], 2.4, 0xf7b365, 0xc77743),
            _ => {
                let (orange, cinnamon) = match kind {
                    1 => (0xd8eef8, 0xb0cfe0),
                    2 => (0xf6c17b, 0xd99252),
                    16 => (0x93a1b5, 0x667891),
                    _ => (0xea7a3c, 0xc7592c),
                };

                ([6.8, 5.1, 4.4], [5.6, 6.4, 5.1], 2.9, orange, cinnamon)
            }
        };

        Self {
            kind,
            body,
            head,
            hip,
            coat,
            back,
        }
    }

    pub fn neck(self) -> f32 {
        // The fleece and bangs on a lamb meet at the shoulder. Tuck the
        // neck into the wool so the turned head still fits on the bridge.
        self.body[0] * if self.kind == 4 { 0.43 } else { 0.49 }
    }

    // The white bib is anchored at the shoulder, above the centre of the belly.
    pub fn shoulder(self) -> f32 {
        if self.canine() { 1.34 } else { 0. }
    }

    pub fn canine(self) -> bool {
        matches!(self.kind, 1 | 2 | 5 | 16)
    }

    pub fn hoof(self) -> bool {
        matches!(self.kind, 4 | 9..=11 | FOAL)
    }

    pub fn paw(self) -> u32 {
        match self.kind {
            1 => 0x849cb6,
            3 | 15 => MILK,
            11 => 0xb36d66,
            16 => 0x485166,
            _ => COCOA,
        }
    }
}

impl Rig<'_> {
    pub(super) fn cub_body(&mut self, joint: Joint, cub: Cub) {
        let [w, d, h] = cub.body;
        let belly = v(0., 0., -0.7);
        match cub.kind {
            4 => {
                // Offset the four locks in all three axes so they read as tufts in profile.
                for (x, z, len, width) in [
                    (-2.63, 0.25, 2.84, 0.86),
                    (-0.17, 0.74, 3.44, 0.94),
                    (2.34, 0.39, 3.36, 0.83),
                ] {
                    self.block(joint, v(x, 0., z), v(len, d * width, h * 0.84), FLEECE);
                }

                self.block(
                    joint,
                    v(0., 0., -0.53),
                    v(w * 0.91, d * 0.92, h * 0.81),
                    FLEECE,
                );
                return;
            }
            10 => {
                self.block(
                    joint,
                    v(-1.72, 0., 0.37),
                    v(2.5, d + 0.12, h * 0.72),
                    cub.back,
                );
                self.block(
                    joint,
                    v(2.13, 0., 1.16),
                    v(1.85, d + 0.07, h * 0.53),
                    cub.back,
                );
                self.block(joint, v(-1.6, 0., 2.37), v(2.19, d * 0.84, 1.), cub.back);
            }
            FOAL => {
                let mane = joint.child(v(2.26, 0., 1.96), 0., 0.45, 0.);
                self.block(mane, [0.; 3], v(3.11, 4.17, 2.71), cub.coat);
                self.block(mane, v(-1.35, 0., 1.13), v(2.12, 1.49, 1.29), cub.back);
            }
            15 => {
                for x in [-1.6, -0.26, 1.08] {
                    self.block(joint, v(x, 0., 0.77), v(0.55, d + 0.09, 1.65), cub.back);
                }
            }
            _ if cub.canine() => {
                self.block(joint, v(3.1, 0., cub.shoulder()), v(2.2, 5., 4.), CREAM);
                let coat = [cub.coat, cub.back, cub.coat];
                self.rounded_layers(joint, [0.; 3], cub.body, coat, 0.17);
                return;
            }
            11 => {}
            _ => self.block(joint, belly, v(w * 0.83, d + 0.06, h * 0.54), CREAM),
        }
        self.rounded_box(joint, [0.; 3], cub.body, cub.coat, 0.17);
    }

    pub(super) fn fleece(&mut self, top: Joint) {
        for side in SIDES {
            for (x, y, z, span) in [
                (-2.26, 2.43, -0.33, 3.08),
                (0.05, 2.55, -0.76, 3.19),
                (2.42, 2.49, -0.31, 2.72),
            ] {
                let lock = top.child(v(x, side * y, z), 0., x * 0.07, 0.);
                self.block(lock, [0.; 3], v(2.73, 1.61, span), FLEECE);
            }
        }
    }

    pub(super) fn cub_head(&mut self, head: Joint, cub: Cub, e: Expression, t: f32) {
        let [length, width, height] = cub.head;
        let front = length * 0.5;
        let color = if cub.kind == 4 { cub.back } else { cub.coat };
        let small = matches!(cub.kind, 3 | 15);
        let eyes = width * 0.192;
        let level = -height * 0.088;
        let cheek = cub.canine() || cub.kind == 15;

        self.rounded_box(head, [0.; 3], cub.head, color, 0.16);
        if cub.kind == 4 {
            for (y, h, front) in [(0., 2.11, 0.73), (-2.26, 2.34, 0.39), (2.26, 1.99, 0.45)] {
                let lock = head.child(v(front, y, h), 0., 0., y * 0.088);
                self.block(lock, [0.; 3], v(5.18, 2.74, 1.97), FLEECE);
            }

            self.block(head, v(0.21, -0.47, 2.98), v(4.64, 3.03, 1.09), FLEECE);
        } else if cub.kind == 9 {
            let beard = head.child(v(1.96, 0., -1.63), 0., -0.17, 0.);
            self.block(beard, v(0., 0., -0.6), v(1.45, 1.4, 2.12), OAT);
            self.block(beard, v(0., 0., -1.37), v(1.14, 0.94, 1.29), CREAM);
        } else if cub.kind == 10 {
            self.block(head, v(0.85, -1.83, 1.5), v(4.15, 2.44, 1.85), cub.back);
        } else if cub.kind == FOAL {
            self.block(head, v(front, 0., 0.81), v(0.20, 1.03, 2.82), CREAM);
            let fringe = head.child(v(1.03, -0.24, 2.69), -0.26, -0.13, 0.);
            self.block(fringe, [0.; 3], v(3.65, 2.94, 1.27), cub.back);
            self.block(fringe, v(1.52, 0.91, -0.27), v(1.25, 1.24, 1.14), cub.back);
        } else if cub.kind == 15 {
            for i in [-1., 0., 1.] {
                let spot = v(front - 0.39, 0.64 * i, 1.54 + i * i * 0.22);
                self.block(head, spot, v(0.9, 0.38, 1.24), cub.back);
            }
        }

        for side in SIDES {
            if cheek {
                let base = v(front - 1.23, side * width * 0.26, -height * 0.322);
                let tuft = head.child(base, 0., 0., side * 0.152);
                self.block(tuft, [0.; 3], v(2.5, width * 0.566, height * 0.303), CREAM);
            }

            if cub.kind == 15 {
                for slope in SIDES {
                    let cheek = v(front + 0.07, side * 2.39, -1.34 + slope * 0.09);
                    let root = head.child(cheek, -side * 0.14, 0., side * slope * 0.29);

                    self.block(root, v(0., side * 0.61, 0.), v(0.30, 1.36, 0.30), 0xa9694a);
                }
            }

            self.cub_ear(head, cub, e, t, side);
        }

        if cub.kind == FOAL {
            // The blaze continues down a tapered bridge to a soft, mobile lower lip.
            let jaw = head.child(v(front - 0.52, 0., -1.18), 0., -0.17, 0.);
            self.block(jaw, v(0.86, 0., 0.), v(1.98, 2.21, 1.63), CREAM);
            self.block(jaw, v(1.83, 0., -0.14), v(0.76, 2.46, 1.15), 0x986150);
            self.block(
                jaw,
                v(1.31, 0., -0.76 - 0.23 * e.chew),
                v(1.54, 1.93, 0.39),
                cub.back,
            );

            for side in SIDES {
                let nostril = jaw.child(v(2.2, side * 0.74, 0.06), 0., 0., side * 0.38);
                self.block(nostril, [0.; 3], v(0.13, 0.40, 0.25), COCOA);
            }
        } else if matches!(cub.kind, 10 | 11) {
            let pink = if cub.kind == 11 { cub.back } else { 0xf2b6a2 };
            let muzzle = v(front + 0.32, 0.082 * e.chew, -1.29 + 0.11 * e.chew);
            self.block(head, muzzle, v(1.07, 2.66, 1.21), pink);
            self.block(head, muzzle, v(1.15, 2.28, 1.52), pink);

            for side in SIDES {
                self.block(
                    head,
                    v(front + 0.94, muzzle[1] + side * 0.59, muzzle[2] + 0.05),
                    v(0.16, 0.37, 0.52),
                    COCOA,
                );
            }
        } else {
            let nose = if small || cub.kind == 1 {
                0xde7979
            } else {
                INK
            };
            let reach = if small { 0.74 } else { 1.35 };
            let size = if small { 0.76 } else { 1. };
            let muzzle = v(front - 0.25 + 0.09 * e.sniff, 0., -1.24 + 0.13 * e.sniff);
            let snout = head.child(muzzle, 0., 0.11 + 0.11 * e.chew, 0.);
            self.block(snout, v(reach * 0.5, 0., 0.), v(reach, 2.21, 1.17), CREAM);
            self.block(
                snout,
                v(reach, 0., 0.37),
                v(0.45, 0.95 * size, 0.62 * size),
                nose,
            );

            if e.lick > 0.01 {
                let tongue = snout.child(v(reach, 0., -0.33), 0., -0.73, 0.);
                let len = 0.9 * e.lick;
                self.block(tongue, v(len * 0.5, 0., 0.), v(len, 0.53, 0.26), 0xe47881);
            }

            if e.yawn > 0.01 {
                let jaw = snout.child(v(0., 0., -0.46), 0., -0.53 * e.yawn, 0.);
                self.block(jaw, v(reach * 0.47, 0., 0.), v(reach, 1.49, 0.31), CREAM);
            }
        }

        self.cute_eyes(
            head,
            front,
            width * 0.256,
            level,
            eyes,
            e.eyes(blink(t)),
            e.happy,
            e.rest,
        );
    }

    fn cub_ear(&mut self, head: Joint, cub: Cub, e: Expression, t: f32, side: f32) {
        let [_, d, h] = cub.head;
        let twitch = pulse(t * 2.25 + side * 0.32) * (1. - e.rest);
        let mut tilt = 0.23 * e.ear + 0.13 * twitch - 0.53 * e.rest;
        if cub.kind == 3 {
            // Even an alert ear has to clear its folded neighbour.
            tilt = tilt.min(0.17);
        }
        if cub.kind == FOAL {
            let ear = head.child(
                v(-0.72, side * d * 0.28, h * 0.41),
                -side * 0.16,
                0.21,
                side * (tilt - 0.29),
            );
            self.block(ear, v(0., 0., 0.89), v(1.19, 1.34, 2.6), cub.back);
            self.block(ear, v(0., 0., 2.16), v(0.86, 0.89, 0.67), cub.back);
            self.block(ear, v(0.56, 0., 1.13), v(0.19, 0.88, 1.59), 0xf6ab93);
            return;
        }
        if cub.hoof() {
            let ear = head.child(
                v(-0.48, side * d * 0.39, h * 0.31),
                -side * 0.17,
                0.,
                side * (-0.42 + tilt),
            );
            let coat = if cub.kind == 11 { cub.coat } else { cub.back };

            self.block(ear, v(0., side * 0.84, 0.), v(1.37, 2.12, 1.01), coat);
            self.block(ear, v(0.74, side * 1.01, 0.), v(0.21, 1.28, 0.58), 0xf2ada0);
            if matches!(cub.kind, 9 | 10) {
                let goat = cub.kind == 9;
                let len = if goat { 2.08 } else { 1.19 };
                let horn = head.child(v(-0.84, side * 1.32, 1.82), 0., 0.32, -side * 0.27);
                let horn_color = if goat { 0x81604a } else { 0xe4bc85 };

                self.block(horn, v(0., 0., len * 0.5), v(1.27, 1.19, len), horn_color);
                let tip = horn.child(v(0., 0., len * 0.82), 0., 0.29, 0.);
                self.block(
                    tip,
                    v(0., 0., len * 0.32),
                    v(0.82, 0.84, len * 0.8),
                    horn_color,
                );
            }
            return;
        }

        let rabbit = cub.kind == 3;
        let long = cub.kind == 2;
        let lean = if rabbit { 0.14 } else { 0.29 };
        let ear = head.child(
            v(-0.64, side * d * 0.298, h * 0.39),
            0.08 * side,
            0.06 + 0.52 * e.rest,
            side * (tilt - lean),
        );

        if rabbit {
            self.block(ear, v(0., 0., 1.36), v(1.37, 1.68, 3.59), cub.coat);
            self.block(ear, v(0.69, 0., 1.57), v(0.18, 0.91, 2.86), BLUSH);

            let radar = e.ear.clamp(0., 1.);
            let fold = if side > 0. {
                -1.15 + 1.08 * radar
            } else {
                0.12
            };
            let tip = ear.child(v(0., 0., 2.74), 0., fold, -0.21 * side);
            self.block(tip, v(0., 0., 0.84), v(1.25, 1.42, 2.18), cub.coat);
            self.block(tip, v(0.65, 0., 0.71), v(0.18, 0.81, 1.69), BLUSH);
        } else {
            let length = if long { 3.47 } else { 2.26 };
            let rim = if cub.kind == 15 { cub.back } else { cub.paw() };
            let base = v(0., 0., length * 0.33);
            self.block(ear, base, v(1.53, 2.01, length), cub.coat);
            self.block(ear, v(0., 0., length * 0.86), v(1.39, 1.32, 0.91), rim);
            self.block(
                ear,
                v(0.72, 0., length * 0.47),
                v(0.21, 1.18, length * 0.57),
                0xffc3ac,
            );
        }
    }

    pub(super) fn cub_tail(
        &mut self,
        top: Joint,
        cub: Cub,
        e: Expression,
        t: f32,
        drive: f32,
        raise: f32,
    ) {
        let cat = cub.kind == 15;
        let tilt = if cat { -1.12 } else { -0.25 - 0.27 * drive };
        // Damp the vertical flick when the tail is already tucked up against a ledge.
        let wave = 0.085 * (1. - raise.clamp(0., 1.)) * (t * 2.3).cos();
        let hinge = v(-cub.body[0] * 0.434, 0., 0.14);
        let mut tail = top.child(
            hinge,
            e.tail + across(0.19 * (t * 2.72).sin(), 1.06, e.rest),
            across(tilt + wave, -0.12, e.rest) - raise,
            0.,
        );

        if cat || cub.canine() {
            for (i, d) in [2.21, 3.17, 3.44, 2.62].into_iter().enumerate() {
                let width = if cat { 1.29 } else { d };
                let tint = match i {
                    0 => cub.back,
                    3 => CREAM,
                    2 if cat => cub.back,
                    _ => cub.coat,
                };
                let center = v(-0.71, 0., 0.);
                if cat && i == 3 {
                    self.rounded_box(tail, center, v(1.96, 1.57, 1.48), tint, 0.19);
                } else {
                    self.block(tail, center, v(1.97, width, width), tint);
                }

                let tip = if cat && i == 2 {
                    0.28 * (t * 1.7).sin() * e.rest
                } else {
                    0.
                };
                let curl = if cat { -0.39 } else { -0.14 };
                tail = tail.child(
                    v(-1.51, 0., 0.),
                    across(0.13 * (t * 2.72 - i as f32 * 0.46).sin(), 0.56, e.rest),
                    across(curl, -0.16, e.rest) + tip,
                    0.,
                );
            }
        } else if cub.kind == 11 {
            // Face the spiral backwards, clear of the rump, even while wagging.
            self.block(tail, v(-0.52, 0., 0.), v(1.47, 0.54, 0.5), cub.back);
            let mut curl = tail.child(v(-1.04, -0.31, 0.), 0., 0., 0.16);

            for len in [0.81, 0.79, 0.74, 0.63, 0.56, 0.43] {
                self.block(
                    curl,
                    v(0., len * 0.5, 0.),
                    v(0.46, len + 0.18, 0.38),
                    cub.back,
                );
                curl = curl.child(v(-0.04, len, 0.), 0., 0., 1.16);
            }
        } else if cub.kind == FOAL {
            let hang = across(0.68, 0.14, e.rest) - raise;
            let plume = top.child(hinge, e.tail + 0.21 * wave, hang, 0.);
            self.block(plume, v(-1.13, 0., 0.), v(2.67, 1.31, 1.38), cub.back);
            self.block(plume, v(-2.5, 0., 0.), v(2.29, 1.87, 1.82), COCOA);
        } else if cub.kind == 10 {
            let pitch = across(0.92, 0.43, e.rest) - raise;
            let tuft = top.child(hinge, e.tail, pitch, 0.);
            self.block(tuft, v(-1.21, 0., 0.), v(2.94, 0.58, 0.58), cub.back);
            self.block(tuft, v(-2.83, 0., 0.), v(1.16, 1.06, 1.05), COCOA);
        } else {
            self.rounded_box(tail, v(-0.89, 0., 0.), v(2.14, 2.1, 2.18), MILK, 0.23);
        }
    }
}
