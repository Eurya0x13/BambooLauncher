use super::*;

impl Rig<'_> {
    pub(super) fn bamboo_bear(&mut self, a: &Habitat, m: &Motion<'_>, t: f32) -> V3 {
        let focus = a.point(m.lens.x, m.lens.y, m.camera + 9.7);
        if self.quads.is_none() {
            return focus;
        }

        let mut body = a.root.child(v(m.x, m.y, m.z), m.yaw, 0., 0.);
        let mut e = self.express(body, m.hop, m.drive, false, 21.);
        body.pos[2] += e.bounce * 2.6;

        let rest = m.rest * (1. - e.focus);
        let sit = m.sit;
        let nibble = ease_walk((sit - 0.42) / 0.58);
        let posture::Lunch { chew, bite, stare } = posture::Lunch::sample(m, &mut e);
        let sway = m.drive * f32::sin(m.stride);
        let nose = if m.action == 4 {
            0.
        } else {
            rest * (1. - sit) * (0.5 + 0.5 * f32::sin(2.26 * t))
        };
        let bob = 0.17 * f32::abs(sway) - 2.98 * e.rest;
        let mut torso = body.child(
            v(-1.3, 0., across(7.32, 4.42, sit) + bob),
            0.,
            m.tilt + 0.17 * sit,
            -0.05 * sway,
        );
        let mut bib = body.child(
            v(across(2.85, -0.7, sit), 0., 7.36 + 2.76 * m.tilt + bob),
            0.,
            m.tilt - 0.05 + 0.04 * chew,
            -0.05 * sway,
        );

        torso = torso.torso(e, -3.94);
        torso.pos[2] += m.clearance(a, torso, v(-0.26, 0., -3.94), [5.4, 5.4], false);
        let bottom = 0.62 - across(3.84, 2.225, sit);
        let span = across(2.285, 4.75, sit);
        bib = bib.torso(e, bottom);
        bib.pos[2] += m.clearance(a, bib, v(0., 0., bottom), [span, 5.7], false);

        self.rounded_box(torso, v(-0.26, 0., 0.), v(10.8, 10.8, 7.88), MILK, 0.18);
        self.block(torso, v(-5.71, 0., 0.58), v(1.34, 2.22, 1.92), OAT);
        self.rounded_box(
            bib,
            v(0., 0., 0.62),
            v(across(4.57, 9.5, sit), 11.4, across(7.68, 4.45, sit)),
            INK,
            0.13,
        );

        if sit > 0.03 {
            self.block(bib, v(4.14 * sit, 0., -1.), v(1.64, 7.82, 5.06 * sit), OAT);
        }

        let mut seat = a.root.child(v(a.x, a.y, a.z), -0.88, 0., 0.);
        self.illuminate(seat.pos);
        seat.pos[2] += e.bounce * 2.6 * sit;
        let pickup = ease_walk((sit - 0.09) / 0.83);
        let grip = seat.child(
            v(
                8.5 - 1.9 * pickup,
                0.,
                0.65 + pickup * (7.04 + bite * 1.66 + 0.18 * chew),
            ),
            0.06 * f32::sin(t) * pickup,
            0.,
            pickup * (-0.28 + 0.18 * f32::sin(t * 1.27) - 0.23 * stare),
        );

        self.block(grip, v(0., -1., 0.), v(1.1, 16., 1.1), 0x9aca45);

        for i in [-8., -5., -2., 1., 4.] {
            self.block(grip, v(0., i, 0.), v(1.25, 0.41, 1.25), 0x58872d);
        }

        for s in SIDES {
            self.illuminate(seat.pos);
            let tip = grip.child(v(0., -7., 0.), 0.48 * s, 0., 0.57 * s * pickup);

            self.block(
                tip,
                v(0., -1.9, 0.),
                v(1.47, 4., 0.46),
                if s > 0. { 0x478644 } else { 0x78ad34 },
            );

            self.illuminate(body.pos);
            let hy = 3.16 * s;
            let back = m.foothold(
                1.,
                v(-4.04, hy, 5.38),
                if s > 0. { PI } else { 0. },
                0.,
                3.68,
            );
            let foot = v(
                across(back[0], 3.1, sit),
                hy + s * sit,
                across(back[2] + 1.34, 1.86, sit),
            );

            // Avoid folding the thick hind leg flat into a raised paw.
            let pivot = -4.1 + sit * 2.;
            let lift = ((foot[0] - pivot).abs() * 0.61).max(1.16) * (1. - sit);
            let hip = (5.73 - 4. * m.tilt + bob).max(foot[2] + lift);

            self.link(body, v(pivot, hy, hip), foot, 3.61, 3.46, INK);
            self.block(body, foot, v(4.3 + sit * 1.4, 3.68, 2.65 + sit), INK);
            self.block(
                body,
                v(foot[0] + 2.17 + 0.7 * sit, foot[1], foot[2]),
                v(0.41, 1.86, 1.2),
                0x514553,
            );

            let toe = m.foothold(
                1.,
                v(3.32, hy, 5.73),
                if s > 0. { 0. } else { PI },
                0.,
                3.34,
            );
            let reach = ease_walk(sit * 3.24);
            let hand = v(
                across(toe[0], 8.5 - 1.9 * pickup, reach),
                hy + s * 0.34,
                across(
                    toe[2] + 1.59,
                    1.59 + pickup * (6.62 + bite * 1.35 + s * 0.67),
                    reach,
                ),
            );
            let elbow = v(
                across(3.26, 1.24, sit),
                hy + s * 1.06,
                (6.74 + 3. * m.tilt + bob).max(toe[2] + 1.94),
            );

            self.link(body, elbow, hand, 3.44, 3.3, INK);
            #[expect(clippy::approx_constant, reason = "3.14 is a voxel dimension")]
            self.block(body, hand, v(3.94, 3.34, 3.14), INK);

            for k in [-1., 0., 1.] {
                self.block(
                    body,
                    v(hand[0] + 1.94, hand[1] + k * 0.86, hand[2]),
                    v(0.3, 0.45, 0.62),
                    0x786067,
                );
            }
        }

        let nod = e.pitch + 0.09 * chew - 0.14 * bite - 0.27 * nose;
        let mut head = bib.child(
            v(
                across(4.4, 1.65, sit),
                0.,
                across(3.12, 7., sit) - 1.88 * nose,
            ),
            e.yaw * (1. - 0.58 * nibble * (1. - e.focus) * (1. - stare)),
            nod + 0.12 * sit,
            e.roll,
        );

        // The wider cheeks and the moving lower jaw sweep past different
        // tiles when the bear turns at the foot of a terrace.
        let chin = m.clearance(a, head, v(0., 0., -5.1), [5., 6.6], true);
        let snout = m.clearance(a, head, v(5.83, 0., -4.04), [1.04, 2.22], true);
        head.pos[2] += chin.max(snout);
        self.rounded_box(head, [0.; 3], v(10., 13.2, 10.2), MILK, 0.17);
        self.block(head, v(5.35, 0., -2.08), v(2.29, 4.24, 2.64), 0xffefdb);
        self.block(head, v(6.54, 0., -1.54), v(0.77, 1.86, 1.02), INK);

        let mouth = v(6.48, 0., -2.88 + 0.22 * chew - 0.21 * e.yawn);
        self.block(head, mouth, v(0.34, 1.16, 0.29 + 0.75 * e.yawn), 0x61434a);

        for s in SIDES {
            let ear = head.child(
                v(-1.59, s * 4.58, 3.99),
                0.16 * s,
                0.,
                s * (-0.32 + 0.29 * e.ear - 0.52 * e.rest),
            );

            self.rounded_box(ear, v(0., 0., 0.63), v(3.32, 3.91, 3.72), INK, 0.2);
            self.block(ear, v(1.63, 0., 0.84), v(0.27, 1.91, 1.92), 0x76505a);
            let patch = head.child(v(4.95, 3.27 * s, -0.46), 0., 0., s * 0.23);
            self.rounded_box(patch, [0.; 3], v(0.68, 3.68, 4.21), 0x674f55, 0.2);
        }
        self.cute_eyes(
            head,
            5.29,
            3.12,
            -0.55,
            1.88,
            e.eyes(blink(t)),
            e.happy,
            e.rest,
        );

        focus
    }

    pub(super) fn walker(
        &mut self,
        a: &Habitat,
        t: f32,
        kind: usize,
        m: &Motion<'_>,
        scale: f32,
    ) -> V3 {
        let focus = a.point(m.lens.x, m.lens.y, m.camera + scale * 5.74);
        if self.quads.is_none() {
            return focus;
        }

        let cub = Cub::new(kind);
        let [length, width, height] = cub.body;
        let mut floor = a.root.child(v(m.x, m.y, m.z), m.yaw, 0., 0.);
        let mut e = self.express(floor, m.hop, m.drive, false, 13. * scale);
        let hunt = if cub.canine() {
            self.hunt(&mut e, m.lead)
        } else {
            pounce::Hunt::default()
        };
        floor.pos[2] += (e.bounce * 2.9 + hunt.arc * 2.16) * scale;
        let cat = if kind == 15 {
            posture::Cat::pose(m, &mut e)
        } else {
            posture::Cat::default()
        };
        if kind == 3 {
            posture::rabbit(m, &mut e);
        }

        let body = floor.scaled(scale);
        let idle = 0.08 * f32::sin(t * 3.);
        let fold = across(idle, -0.76 * cub.hip, e.rest);
        let gait = if kind == 3 {
            Patter::new(0., 0., 0.)
        } else {
            m.patter(cub.hip, scale)
        };
        // A jump has its own takeoff and landing rhythm on the trail. Fade
        // out the foot cadence while the legs tuck under the belly.
        let air = ease_walk(m.hop * 4.);
        let leap = if kind == 3 {
            0.
        } else {
            m.drive * m.stride.sin() * (1. - m.hop)
        };
        let roll = across(-0.044 * gait.sway, -0.06 * leap, air);
        let mut weight = fold + across(gait.bob, 0.18 * leap.abs(), air) - m.crouch * 0.61;

        weight -= hunt.crouch + 0.61 * cat.seat + 0.24 * cat.stretch;

        // Pitch canines about the shoulder. The bib keeps the same bridge
        // anchor while the belly sits lower between the shorter legs.
        let shoulder = cub.shoulder();
        let lift = if cub.canine() { 2.74 } else { height * 0.29 };
        let center = v(0., 0., cub.hip + lift + weight);
        let spine = |pitch| {
            body.child(center, hunt.sway, pitch, roll)
                .child(v(0., 0., -shoulder), 0., 0., 0.)
                .torso(e, -height * 0.5)
        };

        let mut lean = m.tilt + hunt.pitch + cat.pitch();
        let mut top = spine(lean);
        let bottom = -height * 0.5;
        let half = [length * 0.5 + 0.11, width * 0.5 + 0.06];
        let underside = |frame| m.clearance(a, frame, v(0., 0., bottom), half, false);
        let mut belly = underside(top);

        // On the steep goat trails, pivot on the hind legs before takeoff.
        if kind == 9 && belly > 0. {
            let edge = |side| {
                let point = v(side * length * 0.32, 0., bottom);
                m.clearance(a, top, point, [length * 0.18, width * 0.5], false)
            };
            lean += ((edge(1.) - edge(-1.)) * 0.14).clamp(-0.42, 0.42);
            top = spine(lean);
            belly = underside(top);
        }

        top.pos[2] += belly;
        weight += belly / scale;
        self.cub_body(top, cub);

        if cat.stretch > 0. {
            let arch = top.child(v(-0.44, 0., 1.21 + cat.stretch * 0.84), 0., 0.11, 0.);
            self.block(arch, [0.; 3], v(3.21, 3.74, 1.17), cub.coat);
            self.block(arch, [0.; 3], v(0.53, 3.89, 1.21), cub.back);
        }
        let mut raised = None;

        // Work around the footprint. The sole is level even if the hock pivots.
        for (s, k) in [(-1., -1.), (-1., 1.), (1., 1.), (1., -1.)] {
            let x = k
                * length
                * match kind {
                    3 => 0.36,
                    4 => 0.383,
                    _ => 0.31,
                };
            let y = s * width * 0.31;
            let thickness = match kind {
                3 if k < 0. => 1.9,
                3 | 15 => 1.32,
                _ => 1.5,
            };
            let mut step = gait.paw(s * k, 0.34 * cub.hip + 0.55 * m.climbing);
            if k > 0. {
                step[0] += cat.stretch * 1.69;
            } else {
                step[0] += cat.seat * 0.58;
            }
            let tuck = m.hop + 0.58 * hunt.arc;
            let toe = m.plant(scale, v(x, y, cub.hip), step, tuck, thickness);
            let base = cub.hip + x * lean.sin() + weight;

            if cat.paw > 0. && k > 0. && s < 0. {
                raised = Some((v(x, y, base), v(toe[0] + 0.23, y, toe[2] + 0.325)));
                continue;
            }

            // Leave room for the lower leg's outer corner when it leans.
            let radius = (thickness + 0.08) * 0.5;
            let limit = (toe[0] - x).abs().atan2((base - toe[2] - radius).max(0.24));
            let ankle = toe[2] + (0.02 + radius * limit.sin()).max(0.25);
            let rise = (base - ankle).max(0.24);
            let reach = f32::hypot(rise, toe[0] - x);
            let angle = f32::atan2(toe[0] - x, rise);
            let leg = body.child(v(x, y, base.max(ankle + rise)), 0., angle, 0.);

            self.block(
                body,
                v(toe[0] + 0.23, y, toe[2] + 0.325),
                v(thickness + 0.58, thickness, 0.63),
                cub.paw(),
            );

            if cub.hoof() {
                // Taper the ankle inside the sole. Its trailing edge can
                // scrape the bridge while the flat hoof is already on land.
                self.block(
                    leg,
                    v(0., 0., -reach * 0.79),
                    v(thickness * 0.82, thickness - 0.08, reach * 0.36),
                    cub.paw(),
                );
            }

            let calf = if cub.hoof() { 0.72 } else { 0.96 };
            self.block(
                leg,
                v(0., 0., reach * (calf - 0.24) * -0.5),
                v(thickness, thickness - 0.13, reach * (calf + 0.24)),
                cub.coat,
            );
        }

        if kind == 4 {
            self.fleece(top);
        } else if kind == 3 {
            // Keep the round haunches on the seated body when the paws fold under it.
            for s in SIDES {
                let thigh = top.child(v(-1.53, s * 1.39, -0.21), 0., 0.12, 0.);
                self.block(thigh, [0.; 3], v(2.71, 2.47, 2.92), cub.coat);
                self.block(thigh, [0.; 3], v(2.22, 2.86, 2.29), cub.coat);
            }
        }

        let rest = m.rest * (1. - e.focus) * (1. - cat.seat - cat.stretch);
        let graze = if cub.hoof() { 0.88 } else { 0.57 };
        let eating = matches!(m.action, 1 | 2);
        let reach = (cub.neck() + cub.head[0] * 0.5 + 1.) * scale;
        let (sin, cos) = m.yaw.sin_cos();
        let ledge = |offset| m.look_ahead(m.x + cos * offset, m.y + sin * offset) - m.z;
        let step = ledge(reach);
        let alert = ease_walk((step - 0.08) / 3.8);
        let inspect = if cub.hoof() {
            posture::graze(m, &mut e, alert)
        } else {
            rest * rest
                * (if eating {
                    0.72 + 0.22 * f32::cos(t * 4.6)
                } else {
                    0.47 * pulse(t * 1.6)
                })
                * (1. - alert)
        };
        let survey = rest * (if m.action == 3 { 0.21 } else { 0.06 }) + alert * 0.39;
        // Tuck the head in during a turn against a cliff, rather than lifting
        // the whole animal away from its planted feet.
        let tuck = ease_walk((step - 4.) * 0.5);
        let mut face = top.child(
            v(
                cub.neck() - 0.96 * tuck,
                0.,
                1.91 + 0.35 * alert - inspect * graze * 3.2 - 0.48 * cat.seat,
            ),
            e.yaw,
            survey + e.pitch * (1. - inspect) + e.chew * 0.068
                - graze * inspect
                - 0.65 * (lean - m.tilt - hunt.pitch - cat.pitch()),
            e.roll - 0.36 * m.tilt,
        );

        let [w, d, h] = cub.head;
        let mut chin = m.clearance(a, face, v(0., 0., -h * 0.5), [w * 0.5, d * 0.5], false);
        if kind == 9 {
            chin = chin.max(m.clearance(a, face, v(1.96, 0., -3.73), [1., 0.72], false));
        } else if kind == 15 {
            // Whiskers and cheek tufts sweep past the cleared foot strip on a turn.
            for side in SIDES {
                let tip = face.point(v(w * 0.5 + 0.24, side * 3.64, -1.96));
                let cheek = face.point(v(w * 0.5, side * d * 0.54, -h * 0.49));

                chin = chin
                    .max(m.edge_clearance(a, tip))
                    .max(m.edge_clearance(a, cheek));
            }
        }

        let nose = if kind == FOAL {
            m.clearance(a, face, v(w * 0.5 + 0.84, 0., -2.68), [0.96, 1.21], true)
        } else {
            m.clearance(a, face, v(w * 0.5 + 0.5, 0., -2.), [0.92, 1.5], false)
        };
        face.pos[2] += chin.max(nose);
        self.cub_head(face, cub, e, t);
        if let Some(arm) = raised {
            self.wash_face(body, face, cub, &cat, arm);
        }

        // The tip can reach the next terrace before the rump on a turn.
        let lift = if cub.canine() {
            0.91 * ease_walk(ledge(-6.82 * scale) / 5.)
        } else if kind == FOAL {
            0.68 * ease_walk(ledge(-6.52 * scale) / 4.)
        } else {
            0.
        };
        let raise = lift + lean.max(0.);
        self.cub_tail(top, cub, e, t, m.drive, raise);

        focus
    }

    pub(super) fn chicken(&mut self, a: &Habitat, t: f32, n: f32, m: &Motion<'_>) -> V3 {
        let focus = a.point(m.lens.x, m.lens.y, m.camera + 3.8);
        if self.quads.is_none() {
            return focus;
        }

        let mut root = a.root.child(v(m.x, m.y, m.z), m.yaw, 0., 0.);
        let e = self.express(root, m.hop, m.drive, false, 9.);
        root.pos[2] += e.bounce * 2.3;
        let chick = n != 0.;
        let size = if chick { 0.58 } else { 1. };
        let feet = root.scaled(size);
        let gait = m.patter(1.62, size);
        let plumage = if chick { 0xffd452 } else { MILK };
        let wing = if chick { 0xf5b448 } else { 0xebdfcb };
        let lift = 3.11 + 0.81 * gait.bob - 1.13 * e.rest;
        let mut body = feet
            .child(v(0., 0., lift), 0., m.tilt * 0.46, 0.)
            .torso(e, -1.85);
        let rise = m.clearance(a, body, v(0., 0., -1.85), [2.3, 2.1], false);
        body.pos[2] += rise;

        for s in SIDES {
            let hip = v(0., s * 0.84, 1.62);
            let step = gait.paw(s, 0.62 + 0.58 * m.climbing);
            let toe = m.plant(size, hip, step, m.hop, 0.67);
            let foot = v(toe[0] + 0.23, toe[1], toe[2] + 0.21);

            self.link(
                feet,
                v(0., hip[1], 1.84 + rise / size),
                foot,
                0.47,
                0.41,
                0xf5ac54,
            );
            self.block(feet, foot, v(1.25, 0.67, 0.41), 0xed9344);
            let open = e.flutter * (0.79 + 0.53 * (23. * t).sin());
            let arm = body.child(v(-0.42, s * 1.74, 0.79), 0., -0.24, s * open);
            self.block(arm, v(0., s * 0.12, -0.75), v(3.01, 0.89, 1.8), wing);
            self.block(arm, v(0., s * 0.17, -0.76), v(2.23, 0.96, 2.03), wing);
        }

        self.rounded_box(body, [0.; 3], v(4.6, 4.2, 3.7), plumage, 0.2);
        let tail = body.child(v(-1.78, 0., 0.94), e.tail, -0.69, 0.);
        self.block(tail, v(-0.57, 0., 0.), v(1.73, 2.2, 1.53), plumage);

        let peck = pulse(t * 3.4 + n) * m.rest * (1. - e.focus);
        let neck = body.child(
            v(1.24, 0., 1.33 + 0.15 * gait.sway),
            e.yaw,
            e.pitch - 0.14 * m.drive - 1.21 * peck,
            e.roll,
        );
        let mut head = neck.child(v(0.2, 0., 1.), 0., 0., 0.);
        let chin = m.clearance(a, head, v(0.26, 0., -1.84), [2.12, 2.12], false);
        head.pos[2] += chin;

        self.rounded_box(head, [0.; 3], v(3.64, 4.18, 3.68), plumage, 0.18);
        self.cute_eyes(
            head,
            1.82,
            1.09,
            -0.2,
            0.8,
            e.eyes(blink(t + n)),
            e.happy,
            e.rest,
        );
        self.block(head, v(2.08, 0., -0.44), v(0.84, 1.23, 0.63), 0xffa34b);

        let crown = head.child(v(-0.37, 0., 1.7), 0., 0.15 + 0.22 * e.ear, 0.);
        if chick {
            self.block(crown, v(0., 0., 0.18), v(0.64, 0.53, 0.74), 0xf9bd5c);
        } else {
            self.block(crown, v(0.23, 0., 0.37), v(0.93, 0.72, 1.22), 0xe45448);
            self.block(crown, v(-0.4, 0., 0.24), v(0.71, 0.61, 0.91), 0xd14643);
            self.block(head, v(1.79, 0., -1.14), v(0.56, 0.81, 0.96), 0xe45448);
        }

        focus
    }
}
