//! Short, camera-facing pixel accents share the articulated geometry draw.
use super::{Quad, V3, v};

const LIMIT: usize = 48;

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) enum Kind {
    #[default]
    Dust,
    Splash,
    Heart,
}

#[derive(Clone, Copy, Default)]
struct Pixel {
    start: V3,
    speed: V3,
    age: f32,
    life: f32,
    tint: V3,
    size: f32,
    gravity: f32,
}

pub(super) struct FxPool {
    pixels: [Pixel; LIMIT],
    count: usize,
}

impl Default for FxPool {
    fn default() -> Self {
        Self {
            pixels: [Pixel::default(); LIMIT],
            count: 0,
        }
    }
}

impl FxPool {
    pub fn tick(&mut self, dt: f32) {
        let mut i = 0;
        while i < self.count {
            self.pixels[i].age += dt;
            if self.pixels[i].age >= self.pixels[i].life {
                self.count -= 1;
                self.pixels[i] = self.pixels[self.count];
            } else {
                i += 1;
            }
        }
    }

    pub fn burst(&mut self, kind: Kind, at: V3, snowy: bool) {
        let count = match kind {
            Kind::Dust => 4,
            Kind::Splash => 9,
            Kind::Heart => 3,
        };
        self.spray(kind, at, snowy, count);
    }

    pub fn landing(&mut self, at: V3, snowy: bool) {
        self.spray(Kind::Dust, at, snowy, 3);
    }

    fn spray(&mut self, kind: Kind, at: V3, snowy: bool, count: usize) {
        for index in 0..count {
            if self.count == LIMIT {
                break;
            }

            let n = index as f32;
            let (s, c) = (n * 2.4).sin_cos();
            let mut p = Pixel {
                start: at,
                ..Pixel::default()
            };
            match kind {
                Kind::Heart => {
                    p.start[0] += c * 2.1;
                    p.start[1] += s * 2.1;
                    p.age = -n * 0.13;
                    p.life = 1.08;
                    p.speed = v(c * 2.2, s * 2.2, 8. + 1.5 * n);
                    p.size = 1.13 - n * 0.17;
                    p.tint = if index == 1 {
                        v(255., 208., 57.)
                    } else {
                        v(255., 74., 75.)
                    };
                }
                Kind::Splash => {
                    p.start[0] += 1.8 * c;
                    p.start[1] += 1.8 * s;
                    p.life = 0.5 + n * 0.025;
                    p.speed = v(c * 8., s * 8., p.life * 29.);
                    p.gravity = 29.;
                    p.size = 0.56 + s * 0.14;
                    p.tint = v(167. + 28. * c, 235., 255.);
                }
                Kind::Dust => {
                    p.life = 0.48 + 0.055 * n;
                    p.speed = v(c * 6., s * 6., 4. + n);
                    p.gravity = 5.;
                    p.size = 0.58;
                    p.tint = if snowy {
                        v(203., 234., 255.)
                    } else {
                        v(201., 167., 110.)
                    };
                }
            }
            self.pixels[self.count] = p;
            self.count += 1;
        }
    }

    pub fn emit(&self, quads: &mut Vec<Quad>, right: V3, up: V3) {
        for p in &self.pixels[..self.count] {
            if p.age < 0. {
                continue;
            }

            let w = p.size * (1. - (p.age / p.life).powi(2));
            let mut q = [0.; 21];
            for k in 0..3 {
                q[k + 4] = w * right[k];
                q[k + 7] = w * up[k];
                q[k] = p.start[k] + p.speed[k] * p.age - 0.5 * (q[k + 4] + q[k + 7]);
            }
            q[2] -= p.gravity * p.age * p.age;
            q[3] = 40.;
            q[10..13].copy_from_slice(&p.tint);
            q[13..].fill(1.);
            quads.push(q);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saturated_pool_is_bounded_and_recycles_every_pixel() {
        let mut pool = FxPool::default();
        let mut quads = Vec::new();
        let mut emit = |pool: &FxPool| {
            quads.clear();
            pool.emit(&mut quads, [1., 0., 0.], [0., 0., 1.]);
            quads.len()
        };

        for _ in 0..20 {
            pool.burst(Kind::Splash, [0.; 3], false);
        }
        assert_eq!(emit(&pool), 48);
        pool.tick(1.1);
        assert_eq!(emit(&pool), 0);
        pool.burst(Kind::Dust, [0.; 3], true);
        assert_eq!(emit(&pool), 4);
        assert!(pool.pixels[0].tint[2] > pool.pixels[0].tint[0]);
    }
}
