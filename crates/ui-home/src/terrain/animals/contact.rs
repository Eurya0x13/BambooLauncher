//! Ground contact is solved in the island frame, before reflecting the rig.

use super::{Habitat, Joint, PI, Path, Step, V3, ease_walk, v};

fn cells(u: f32, range: f32) -> std::ops::RangeInclusive<usize> {
    ((u - range) as usize >> 2)..=((u + range) as usize >> 2).min(35)
}

// One distance clock per body. The two diagonals mirror the same sample, so
// the shoulders, feet and weight transfer stay in phase at every rig scale.
#[derive(Clone, Copy)]
pub(super) struct Patter {
    pub sway: f32,
    pub bob: f32,
    reach: f32,
    lift: f32,
}

impl Patter {
    pub fn new(phase: f32, radius: f32, drive: f32) -> Self {
        let (s, c) = phase.sin_cos();
        let beat = s * s * drive;

        Self {
            sway: s * drive,
            bob: beat * 0.26,
            reach: radius * c * drive,
            lift: beat.copysign(-s),
        }
    }

    pub fn paw(self, diagonal: f32, height: f32) -> [f32; 2] {
        [
            diagonal * self.reach,
            (diagonal * self.lift).max(0.) * height,
        ]
    }
}

pub(super) struct Motion<'a> {
    pub path: &'a Path,
    pub step: Step,
}

impl std::ops::Deref for Motion<'_> {
    type Target = Step;

    fn deref(&self) -> &Step {
        &self.step
    }
}

impl Motion<'_> {
    pub fn patter(&self, hip: f32, scale: f32) -> Patter {
        // Short cycles replace the long-legged 0.65 * hip sweep. At mid-stance
        // the toe travels backwards at ground speed, easing into toe-off.
        let length = 4. * 0.54 * hip;
        let cadence = self.path.stride_length() / (length * scale);
        let phase = self.stride * cadence;
        Patter::new(phase, length / (2. * PI), self.drive * (1. - self.hop))
    }

    pub fn foothold(&self, scale: f32, hip: V3, phase: f32, fold: f32, width: f32) -> V3 {
        // The bear retains a long, flat plant for its broad paws.
        let stride = (hip[2] * 0.65).min(if hip[2] > 5. { 2.45 } else { 2.16 });
        let swing = self.stride + phase;
        let sweep = 2. / PI * swing.cos().asin();
        let dx = self.drive * stride * sweep * (1. - fold);
        let lift = self.drive * (-swing.sin()).max(0.).powf(1.6) * (1.1 + 0.58 * self.climbing);

        self.plant(scale, hip, [dx, lift], fold, width)
    }

    pub fn plant(
        &self,
        scale: f32,
        [x, y, hip]: V3,
        [reach, lift]: [f32; 2],
        fold: f32,
        width: f32,
    ) -> V3 {
        let bear = hip > 5.;
        let dx = reach + x.signum() * fold * hip * 0.53;
        let (s, c) = self.yaw.sin_cos();

        // Sample where the sole lands, including the forward toe extension.
        let (front, side, half) = if !bear {
            (0.23, 0., [(width + 0.58) * 0.5, width * 0.5])
        } else if x > 0. {
            (0., 0.34 * y.signum(), [1.97, width * 0.5])
        } else {
            (0., 0., [2.15, width * 0.5])
        };
        let reach = (x + dx + front) * scale;
        let side = (y + side) * scale;
        let u = self.x + c * reach - s * side;
        let w = self.y + s * reach + c * side;
        let pad = if hip < 3. { 2.05 } else { 4.1 * scale };
        let base = self.platform([u, w], half.map(|n| n * scale), [c, s], pad);

        // A planted leg can extend down to a lower terrace while the others
        // carry the body up. Fold the legs back in during a jump.
        let ground = (base - self.z) / scale;
        let range = (x * self.tilt.sin() - 1.64 / scale).min(0.) * ease_walk(self.climbing * 2.6);
        let plant = (range + fold * 0.36 * hip).max(ground);
        let step = plant + (lift - plant.max(0.) * 0.65).max(0.) * (1. - fold);

        v(x + dx, y, step)
    }

    fn platform(&self, [x, y]: [f32; 2], [hx, hy]: [f32; 2], [c, s]: [f32; 2], reach: f32) -> f32 {
        let a = c.abs();
        let b = s.abs();
        let wx = hx * a + hy * b;
        let wy = hx * b + hy * a;
        let mut top = -100.0f32;

        // Test the four separating axes of the rotated sole and the square
        // tile. A single radius misses the corners on a diagonal approach.
        let sample = |dx: f32, dy: f32, u: f32, w: f32, z: f32| {
            let d = (dx.abs() - wx - u)
                .max(dy.abs() - wy - w)
                .max((dx * c + dy * s).abs() - hx - a * u - b * w)
                .max((dy * c - dx * s).abs() - hy - b * u - a * w);
            // The deck is one voxel above the bank. The full stair envelope
            // would keep both diagonal stance feet hovering past its edge.
            let approach = if self.path.deck.is_some() && z == 29. {
                1.05
            } else {
                reach
            };
            if d <= approach {
                z - 7. * ease_walk(d / approach)
            } else {
                -100.
            }
        };
        if let Some([u, w]) = self.path.deck {
            top = sample(x - u, y - w, 24., 8., 29.);
        }

        for j in cells(y, wy + reach) {
            for i in cells(x, wx + reach) {
                let h = self.path.ground_strip[i + 36 * j] as f32;
                if h > 0. && h > top {
                    let dx = x - (i * 4 + 2) as f32;
                    let dy = y - (j * 4 + 2) as f32;
                    top = top.max(sample(dx, dy, 2., 2., h));
                }
            }
        }
        top
    }

    // The belly can reach a step before the hooves. Lift the torso or
    // head independently of the planted feet, checking the full underside.
    pub fn clearance(
        &self,
        a: &Habitat,
        frame: Joint,
        [x, y, z]: V3,
        [w, d]: [f32; 2],
        look: bool,
    ) -> f32 {
        let mut rise = 0.0f32;
        // Keep spacing strictly below 1.9, even at a multiple such as the 5.7-wide bib.
        let nx = (w / 1.9) as usize + 1;
        let ny = (d / 1.9) as usize + 1;

        for i in 0..=nx {
            let dx = (2. * i as f32 / nx as f32 - 1.) * w;
            for j in 0..=ny {
                let dy = (2. * j as f32 / ny as f32 - 1.) * d;
                let [u, w, h] = frame.point(v(x + dx, y + dy, z));
                let [u, w, _] = a.point(u, w, h);
                let ground = self.support([u, w], 1.2, 4.2, 15., look, 7.);
                rise = rise.max(ground - h + 0.14);
            }
        }
        rise
    }

    pub fn edge_clearance(&self, a: &Habitat, [x, y, z]: V3) -> f32 {
        let [x, y, _] = a.point(x, y, z);
        self.support([x, y], 0.26, 2.1, 15., true, 7.) - z + 0.08
    }

    pub fn look_ahead(&self, x: f32, y: f32) -> f32 {
        // Use a gradual approach to avoid flicking the head between adjacent steps.
        self.support([x, y], 1.35, 7.2, 15., true, 7.)
    }

    fn support(
        &self,
        [x, y]: [f32; 2],
        radius: f32,
        reach: f32,
        water: f32,
        look: bool,
        fall: f32,
    ) -> f32 {
        let range = radius + reach;
        let mut top = -100.0f32;

        // Planks may end between grid lines, so use the exact deck bounds.
        if let Some([u, w]) = self.path.deck {
            let dx = ((x - u).abs() - 24.).max(0.);
            let dy = ((y - w).abs() - 8.).max(0.);
            let d = (dx * dx + dy * dy).sqrt();
            if d <= range {
                top = 29. - 12. * ease_walk((d - radius) / reach);
            }
        }

        for j in cells(y, range) {
            let dy = ((y - (j * 4 + 2) as f32).abs() - 2.).max(0.);
            for i in cells(x, range) {
                let index = i + 36 * j;
                let h = if look {
                    (self.path.heights[index] as f32).min(self.z + 6.)
                } else {
                    self.path.ground_strip[index] as f32
                };

                if h == 0. {
                    continue;
                }
                let z = if h == 15. { water } else { h };
                if z <= top {
                    continue;
                }

                let dx = ((x - (i * 4 + 2) as f32).abs() - 2.).max(0.);
                let d = (dx * dx + dy * dy).sqrt();
                if d <= range {
                    top = top.max(z - fall * ease_walk((d - radius) / reach));
                }
            }
        }
        top
    }

    pub fn sample(&self, t: f32, dx: f32, dy: f32, pad: f32) -> f32 {
        let (s, c) = self.yaw.sin_cos();
        let x = self.x + c * dx - s * dy;
        let y = self.y + s * dx + c * dy;
        let water = 13.62 + 0.19 * (t * 3.74).sin();

        self.support([x, y], pad, 2.32, water, false, 4.22)
            .max(water)
    }
}

#[derive(Default)]
pub(super) struct Shell {
    pub up: f32,
    pub pitch: f32,
    pub roll: f32,
    pub look: f32,
}

impl Shell {
    // Fit a rigid belly across five sections so the turtle pivots at a ledge.
    pub fn new(m: &Motion<'_>, t: f32) -> Self {
        let sample = |x, y| m.sample(t, x, y, 0.28);
        let sides = |x| [sample(x, 2.87), sample(x, -2.87)];
        let front = sides(4.);
        let mid = sides(0.);
        let back = sides(-4.);
        let lateral = front[0] - front[1] + 2. * (mid[0] - mid[1]) + back[0] - back[1];
        let lean = (lateral / 23.).clamp(-0.19, 0.19);
        let offset = lean * 2.87;
        let cross = |x, [l, r]: [f32; 2]| (l - offset).max(sample(x, 0.)).max(r + offset);
        let front = cross(4., front);
        let ahead = cross(2., sides(2.));
        let mid = cross(0., mid);
        let back = cross(-4., back);
        let aft = cross(-2., sides(-2.));

        let z = mid
            .max((front + back) / 2.)
            .max((ahead + aft) / 2.)
            .max((2. * ahead + back) / 3.)
            .max((2. * aft + front) / 3.);
        let low = ((front - z) / 4.).max((ahead - z) / 2.);
        let high = ((z - back) / 4.).min((z - aft) / 2.);
        let gradient = low.max(high.min(0.)).clamp(-0.34, 0.34);
        let center = z
            .max(front - 4. * gradient)
            .max(back + 4. * gradient)
            .max(ahead - 2. * gradient)
            .max(aft + 2. * gradient);

        let up = center + 0.065;
        let ledge = m
            .sample(t, 6.7, 0., 1.65)
            .max(m.sample(t, 5.7, 2.2, 1.3))
            .max(m.sample(t, 5.7, -2.2, 1.3));
        // The neck is lower on a climb and the snout is lower on descent.
        let jaw = up + (3.55 * gradient).min(6.7 * gradient);
        Self {
            up,
            roll: lean.atan() + m.drive * (0.016 + 0.027 * m.swim) * m.stride.sin(),
            pitch: gradient.atan() + m.swim * 0.018 * (t * 2.1).cos(),
            look: ease_walk((ledge - jaw) / 1.6),
        }
    }
}
