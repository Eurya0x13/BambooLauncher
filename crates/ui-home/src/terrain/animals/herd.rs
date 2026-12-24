use super::*;

impl Rig<'_> {
    pub(super) fn bamboo_bear(&mut self, a: &Habitat, m: &Motion<'_>, t: f32) -> V3 {
        let focus = a.point(m.lens.x, m.lens.y, m.camera + 9.7);
        if self.quads.is_none() {
            return focus;
        }

        let mut body = a.root.child(v(m.x, m.y, m.z), m.yaw, 0., 0.);
        let e = self.express(body, m.hop, m.drive, false, 21.);
        body.pos[2] += e.bounce * 2.6;

        let rest = m.rest * (1. - e.focus);
        let sit = m.sit;
        let nibble = ease_walk((sit - 0.42) / 0.58);
        let chew = f32::sin(t * 6.1) * nibble;
        let bite = (0.5 + 0.5 * f32::cos(t * 1.27)) * nibble;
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

        self.block(torso, v(-0.26, 0., 0.), v(10.8, 10.8, 7.88), MILK);
        self.block(torso, v(-5.71, 0., 0.58), v(1.34, 2.22, 1.92), OAT);
        self.block(
            bib,
            v(0., 0., 0.62),
            v(across(4.57, 9.5, sit), 11.4, across(7.68, 4.45, sit)),
            INK,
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
            pickup * (-0.28 + 0.18 * f32::sin(t * 1.27)),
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
                6.74 + 3. * m.tilt + bob,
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
            e.yaw * (1. - 0.58 * nibble * (1. - e.focus)),
            nod + 0.12 * sit,
            e.roll,
        );

        // The snout sweeps beyond the walking corridor as the bear turns.
        head.pos[2] += m.clearance(a, head, v(0., 0., -4.825), [4.9, 6.], true);
        self.block(head, v(0., 0., 0.), v(9.8, 12., 9.65), MILK);
        self.block(head, v(5., 0., -1.74), v(2.4, 4.6, 2.75), 0xf6ead9);
        self.block(head, v(6.31, 0., -0.9), v(0.86, 2.07, 1.2), INK);
        self.block(
            head,
            v(5.98, 0., -3.1 + 0.29 * chew - 0.82 * e.yawn),
            v(0.87, 2.46, 0.57),
            0x4c3137,
        );

        for s in SIDES {
            let ear = head.child(
                v(-1.8, s * 4.7, 4.),
                0.16 * s,
                0.,
                s * (-0.26 + 0.29 * e.ear - 0.52 * e.rest),
            );

            self.block(ear, v(0., 0., 1.), v(2.85, 3.46, 3.6), INK);
            self.block(ear, v(1.48, 0., 1.18), v(0.24, 1.89, 1.76), 0x4a3849);

            let mask = head.child(v(4.98, 3.35 * s, 0.42), 0., 0., s * 0.43);

            self.block(mask, v(0., 0., 0.), v(0.42, 2.78, 3.55), 0x26252e);
            self.block(
                mask,
                v(0.01, 0.25 * s, -0.82),
                v(0.46, 3.12, 1.71),
                0x26252e,
            );

            let h = e.eyes(blink(t));

            self.block(
                mask,
                v(0.27, -0.18 * s, 0.11),
                v(0.23, 1.52, 1.48 * h),
                0x10111a,
            );
            self.block(
                mask,
                v(0.43, -0.45 * s, 0.36),
                v(0.15, 0.58, 0.61 * h),
                0xfffefd,
            );
            self.block(
                mask,
                v(0.39, 0.31 * s, -0.28),
                v(0.13, 0.38, 0.29 * h),
                0x92847e,
            );
        }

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

        let fox = matches!(kind, 1 | 2 | 5 | 16);
        let rabbit = kind == 3;
        let cat = kind == 15;
        let goat = kind == 9;
        let cow = kind == 10;
        let pig = kind == 11;
        let sheep = kind == 4;
        let coat = [
            0, 0xeaf7ff, 0xf6bf6c, 0xf6d6bf, 0xfff2db, 0xf06a22, 0, 0, 0, 0xf0e5cf, 0x693624,
            0xffa39b, 0, 0, 0, 0xd58339, 0x8e939a,
        ][kind];
        let hop = m.hop;
        let drive = m.drive;
        let stride = m.stride;
        let mut floor = a.root.child(v(m.x, m.y, m.z), m.yaw, 0., 0.);
        let e = self.express(floor, hop, drive, false, 13. * scale);
        floor.pos[2] += e.bounce * 2.9 * scale;
        let rest = m.rest * (1. - e.focus);
        let body = floor.scaled(scale);
        let hip = if rabbit {
            2.2
        } else if cat {
            3.3
        } else {
            3.8
        };
        #[expect(clippy::approx_constant, reason = "3.14 is a voxel dimension")]
        let girth = if sheep || cow {
            6.6
        } else if rabbit {
            3.63
        } else if cat {
            3.14
        } else {
            5.
        };
        let long = if sheep || cow {
            10.
        } else if rabbit {
            5.7
        } else {
            8.4
        };
        let hide = if cow || sheep || goat || pig {
            5.5
        } else if rabbit {
            3.4
        } else if cat {
            3.
        } else {
            4.
        };
        let idle = 0.08 * f32::sin(t * 3.);
        let fold = across(idle, -0.73 * hip, e.rest);
        let sway = drive * f32::sin(stride) * (1. - hop);
        let mut weight = fold + 0.18 * f32::abs(sway) - m.crouch * 0.61;
        let center = v(0., 0., hip + hide * 0.46 + weight);
        let mut lean = m.tilt;
        let spine = |pitch| {
            body.child(center, 0., pitch, -0.06 * sway)
                .torso(e, -hide * 0.5)
        };
        let mut top = spine(lean);

        if sheep || cow || pig || goat || fox || e.rest > 0. {
            let bottom = -hide * if cow || pig { 0.5 } else { 0.525 };
            let half = [long * 0.5 + 0.11, girth * 0.5 + 0.06];
            let underside = |frame| m.clearance(a, frame, v(0., 0., bottom), half, false);
            let mut belly = underside(top);

            // On the steep goat trails, pivot on the hind legs before takeoff.
            if goat && belly > 0. {
                let edge = |side| {
                    let point = v(side * long * 0.32, 0., bottom);
                    m.clearance(a, top, point, [long * 0.18, girth * 0.5], false)
                };
                lean += ((edge(1.) - edge(-1.)) * 0.14).clamp(-0.42, 0.42);
                top = spine(lean);
                belly = underside(top);
            }

            top.pos[2] += belly;
            weight += belly / scale;
        }

        self.block(top, v(0., 0., 0.), v(long, girth, hide), coat);

        if !pig && !cow {
            self.block(
                top,
                v(0.56, 0., -hide * 0.36),
                v(long - 0.9, girth + 0.12, hide * 0.33),
                OAT,
            );
        }

        if cow {
            self.block(
                top,
                v(-1.7, 0., 0.1),
                v(2.63, girth + 0.12, hide + 0.12),
                MILK,
            );
            self.block(
                top,
                v(2.22, 0., 1.23),
                v(2.43, girth + 0.15, hide * 0.65),
                MILK,
            );
        }

        if cat {
            for i in [-2., 0., 2.] {
                self.block(top, v(i, 0., 0.68), v(0.74, 3.26, 1.74), 0x874529);
            }
        }

        for s in SIDES {
            for k in SIDES {
                let x = k * long * 0.31;
                let y = s * girth * 0.31;
                let thickness = if rabbit && k < 0. {
                    1.9
                } else if cat {
                    1.
                } else {
                    1.5
                };

                let phase = if s * k > 0. { 0. } else { PI };
                let toe = m.foothold(scale, v(x, y, hip), phase, hop, thickness);
                let base = hip + x * lean.sin() + weight;

                // Leave room for the lower leg's outer corner when it leans.
                let radius = (thickness + 0.08) * 0.5;
                let limit = (toe[0] - x).abs().atan2((base - toe[2] - radius).max(0.24));
                let ankle = toe[2] + (0.02 + radius * limit.sin()).max(0.25);
                let rise = (base - ankle).max(0.24);
                let reach = f32::hypot(rise, toe[0] - x);
                let angle = f32::atan2(toe[0] - x, rise);
                let leg = body.child(v(x, y, base.max(ankle + rise)), 0., angle, 0.);
                let foot = if fox || goat || cow || sheep {
                    INK
                } else {
                    coat
                };
                self.block(
                    leg,
                    v(0., 0., -reach * 0.31),
                    v(thickness, thickness, reach * 0.83),
                    coat,
                );
                self.block(
                    leg,
                    v(0., 0., -reach * 0.79),
                    v(thickness + 0.08, thickness, reach * 0.36),
                    foot,
                );
                self.block(
                    body,
                    v(toe[0] + 0.23, y, toe[2] + 0.325),
                    v(thickness + 0.58, thickness, 0.63),
                    foot,
                );
            }
        }

        let graze = if cow || goat || sheep || pig {
            0.98
        } else {
            0.57
        };
        let eating = m.action == 1 || m.action == 2;
        let reach = (long * 0.48 + 3.82) * scale;
        let u = m.x + f32::cos(m.yaw) * reach;
        let lateral = m.y + f32::sin(m.yaw) * reach;
        let step = m.look_ahead(u, lateral) - m.z;
        let alert = ease_walk((step - 0.08) / 3.8);
        // Extend the neck slightly at full alert beside a high bank.
        let stretch = if sheep {
            0.72 * ease_walk((step - 4.) * 0.5)
        } else {
            0.
        };
        let inspect = rest
            * rest
            * (if eating {
                0.72 + 0.22 * f32::cos(t * 4.6)
            } else {
                0.47 * pulse(t * 1.6)
            })
            * (1. - alert);
        let survey = rest * (if m.action == 3 { 0.21 } else { 0.06 }) + alert * 0.39;
        let mut face = top.child(
            v(long * 0.48, 0., 1.73 + stretch - inspect * graze * 3.2),
            e.yaw,
            survey + e.pitch * (1. - inspect) - graze * inspect - 0.65 * (lean - m.tilt),
            e.roll - 0.36 * m.tilt,
        );
        let color = if sheep { 0x735647 } else { coat };
        let span = if rabbit { 4.4 } else { 5.26 };

        {
            let mut chin = m.clearance(a, face, v(0.4, 0., -2.25), [2.25, span * 0.5], false);
            if goat {
                chin = chin.max(m.clearance(a, face, v(2.28, 0., -3.03), [0.7, 0.66], false));
            }
            let snout = [if fox { 1.35 } else { 0.73 }, 1.34];
            let nose = m.clearance(a, face, v(2.95, 0., -1.84), snout, false);
            face.pos[2] += chin.max(nose);
        }

        self.block(face, v(0.4, 0., 0.), v(4.5, span, 4.5), color);

        if sheep {
            self.block(face, v(-0.23, 0., 1.87), v(4.8, span + 0.5, 1.56), MILK);
        }

        if goat {
            self.block(face, v(2.28, 0., -2.), v(1.4, 1.32, 2.06), OAT);
        }

        let muzzle = if pig || cow { 0xe88580 } else { OAT };

        self.block(
            face,
            v(2.95, 0., -1.),
            v(if fox { 2.7 } else { 1.46 }, 2.67, 1.68),
            muzzle,
        );

        if pig || cow {
            for s in SIDES {
                self.block(
                    face,
                    v(3.73, 0.72 * s, -0.83),
                    v(0.21, 0.52, 0.57),
                    0x703a34,
                );
            }
        } else {
            self.block(
                face,
                v(if fox { 4.26 } else { 3.69 }, 0., -0.51),
                v(0.56, 1.34, 0.83),
                if cat { 0xeaa295 } else { INK },
            );
        }

        for s in SIDES {
            let ear = face.child(
                v(-0.55, s * 1.89, 1.89),
                0.,
                0.1 + 0.72 * e.rest,
                -s * (0.32 - 0.29 * e.ear + 0.35 * e.rest),
            );
            let length = if rabbit {
                5.4
            } else if kind == 2 {
                3.7
            } else if fox || cat {
                2.65
            } else {
                1.14
            };

            self.block(ear, v(0., 0., length * 0.5), v(1.46, 1.36, length), color);
            self.block(
                ear,
                v(0.76, 0., length * 0.56),
                v(0.19, 0.84, length * 0.69),
                if rabbit || pig { 0xe58d8d } else { 0x614339 },
            );

            if goat || cow {
                let horn = face.child(
                    v(-0.74, s * 1.05, 1.67),
                    0.,
                    if goat { 0.49 } else { 0.27 },
                    -s * 0.2,
                );

                self.block(
                    horn,
                    v(0., 0., if goat { 1.74 } else { 1.21 }),
                    v(1.1, 0.96, if goat { 4.2 } else { 2.33 }),
                    if goat { 0x564234 } else { OAT },
                );
            }

            let h = e.eyes(blink(t));

            self.block(face, v(2.7, s * 1.85, 0.36), v(0.36, 1.1, 1.11 * h), INK);
            self.block(face, v(2.9, s * 1.69, 0.53), v(0.17, 0.31, 0.34 * h), MILK);
            self.block(
                face,
                v(2.2, s * span * 0.5, 0.36),
                v(0.94, 0.14, 0.93 * h),
                INK,
            );
        }

        let lift = if cat {
            -1.14
        } else if fox {
            -0.22 - 0.32 * drive - 0.26 * hop + 0.13 * f32::sin(t * 3.)
        } else {
            0.26
        };
        let tail = top.child(
            v(-long * 0.46, 0., 0.5),
            e.tail + across(0.18 * f32::sin(t * 2.65), 1.18, e.rest),
            across(lift, 0.17, e.rest),
            0.,
        );

        if fox || cat {
            let mut tip = tail;

            for (n, width) in [1.76, 2.8, 2.78, 1.92].into_iter().enumerate() {
                let w = if cat { 1.05 } else { width };

                self.block(
                    tip,
                    v(-0.89, 0., 0.),
                    v(2., w, w),
                    if n == 3 { OAT } else { coat },
                );
                tip = tip.child(
                    v(-1.67, 0., 0.),
                    across(0.16 * f32::sin(t * 2.36 - n as f32 * 0.56), 0.59, e.rest),
                    across(-0.28, -0.14, e.rest),
                    0.,
                );
            }
        } else {
            self.block(
                tail,
                v(-0.48, 0., 0.),
                v(2., 1.82, 1.93),
                if pig { coat } else { MILK },
            );
        }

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
        let step = f32::sin(m.stride) * m.drive * (1. - m.hop);
        let size = if n != 0. { 0.62 } else { 1. };
        let body = root
            .child(v(0., 0., 0.17 * f32::abs(step)), 0., m.tilt * 0.46, 0.)
            .scaled(size);

        let feet = body;
        let body = body
            .child(v(0., 0., -1.56 * e.rest), 0., 0., 0.)
            .torso(e, 1.85);
        for s in SIDES {
            let foot = feet.child(v(0., s * 0.87, 2.12), 0., s * step * 0.52, 0.);

            self.block(foot, v(0., 0., -0.94), v(0.54, 0.58, 1.88), 0xffae30);
            self.block(foot, v(0.34, 0., -1.79), v(1.47, 0.65, 0.4), 0xf28417);
            self.block(
                body,
                v(0., s * 1.81, 3.72),
                v(3.74, 0.91, 2.44),
                if n != 0. { 0xef9326 } else { 0xe7dfd2 },
            );
        }

        self.block(
            body,
            v(0., 0., 3.57),
            v(5.1, 3.5, 3.43),
            if n != 0. { 0xffc944 } else { MILK },
        );
        self.block(
            body,
            v(-2.48, 0., 5.),
            v(1.44, 2.69, 2.4),
            if n != 0. { 0xffbe55 } else { MILK },
        );

        let head = body.child(
            v(1.9, 0., 4.65 + 0.25 * step),
            e.yaw,
            e.pitch - 0.18 * m.drive - 1.25 * m.rest * pulse(t * 3.4 + n) * (1. - e.focus),
            e.roll,
        );

        self.block(
            head,
            v(0.28, 0., 1.37),
            v(2.94, 3., 3.),
            if n != 0. { 0xffdc57 } else { MILK },
        );
        self.block(head, v(2.06, 0., 0.97), v(1.15, 2.36, 1.04), 0xf7992e);

        if n == 0. {
            self.block(head, v(0.26, 0., 3.2), v(1.87, 0.66, 1.2), 0xdb3821);
            self.block(head, v(1.82, 0., 0.07), v(0.76, 1.3, 1.32), 0xe12f19);
        }

        for s in SIDES {
            self.block(
                head,
                v(1.78, s * 1.21, 1.95),
                v(0.4, 0.54, 0.61 * e.eyes(blink(t))),
                INK,
            );
        }

        focus
    }
}
