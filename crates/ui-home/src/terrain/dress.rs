use super::lighting::LightField;
use std::f64::consts::PI;

const W: usize = 144;
const CELLS: usize = W * W;
const SHADOW_W: usize = W * 2;
const SHADOW_CELLS: usize = SHADOW_W * SHADOW_W;

fn rand(seed: &mut u32) -> f64 {
    *seed = (*seed).wrapping_mul(1664525).wrapping_add(1013904223);
    *seed as f64 / 4294967296.0
}

fn push_quad(
    quads: &mut Vec<[f32; 21]>,
    xyz: [f64; 3],
    code: f64,
    u: [f64; 3],
    v: [f64; 3],
    rgb: [f64; 3],
    sky: [f32; 4],
    sun: [f32; 4],
) {
    quads.push([
        xyz[0] as f32,
        xyz[1] as f32,
        xyz[2] as f32,
        code as f32,
        u[0] as f32,
        u[1] as f32,
        u[2] as f32,
        v[0] as f32,
        v[1] as f32,
        v[2] as f32,
        rgb[0] as f32,
        rgb[1] as f32,
        rgb[2] as f32,
        sky[0],
        sky[1],
        sky[2],
        sky[3],
        sun[0],
        sun[1],
        sun[2],
        sun[3],
    ]);
}

pub(super) fn block(
    field: &LightField,
    quads: &mut Vec<[f32; 21]>,
    x: f64,
    y: f64,
    z: f64,
    w: f64,
    d: f64,
    h: f64,
    color: u32,
    kind: u32,
) {
    let dim = [w, d, h];
    let lo = [x - w / 2.0, y - d / 2.0, z];
    let red = ((color >> 16) & 255) as f64;
    let green = ((color >> 8) & 255) as f64;
    let blue = (color & 255) as f64;
    let (sky, sun) = field.sample(x as f32, y as f32);
    let lower = (sky * 0.72).clamp(0.22, 0.90);
    let upper = (sky * 0.92).clamp(0.28, 0.96);
    let incidence = [0.30, 0., 0.54, 0., 0., 1.];

    for (face, factor) in incidence.into_iter().enumerate() {
        let j = face / 2;
        let mut p = lo;
        if face % 2 == 1 {
            p[j] += dim[j];
        }

        let ua = (j + 1) % 3;
        let va = (j + 2) % 3;
        let mut u = [0.0f64; 3];
        let mut v = [0.0f64; 3];
        u[ua] = dim[ua];
        v[va] = dim[va];

        let (sky, sun) = match face {
            5 => ([sky.clamp(0.30, 0.98); 4], (sun * factor).clamp(0.06, 0.95)),
            4 => ([lower; 4], 0.),
            _ => {
                // Z is U on Y-facing sides and V on X-facing sides.
                let corners = if ua == 2 {
                    [lower, upper, lower, upper]
                } else {
                    [lower, lower, upper, upper]
                };
                (corners, (sun * factor).clamp(0.05, 0.85))
            }
        };
        let code = (kind * 8 + face as u32) as f64;
        push_quad(quads, p, code, u, v, [red, green, blue], sky, [sun; 4]);
    }
}

fn flower(
    field: &LightField,
    quads: &mut Vec<[f32; 21]>,
    x: f64,
    y: f64,
    z: f64,
    petals: u32,
    small: f64,
) {
    let w = small;
    block(
        field,
        quads,
        x,
        y,
        z,
        w * 1.88,
        w * 0.62,
        w * 0.39,
        petals,
        21,
    );
    block(
        field,
        quads,
        x,
        y,
        z + 0.01 * w,
        w * 0.62,
        w * 1.79,
        w * 0.44,
        petals,
        21,
    );
    block(
        field,
        quads,
        x,
        y,
        z + w * 0.36,
        w * 0.71,
        w * 0.71,
        w * 0.43,
        0xffbf31,
        21,
    );
    block(
        field,
        quads,
        x - 0.56 * w,
        y - 0.09 * w,
        z - 0.64 * w,
        0.74 * w,
        0.43 * w,
        0.28 * w,
        0x679034,
        21,
    );
    block(
        field,
        quads,
        x + 0.55 * w,
        y + 0.16 * w,
        z - 0.31 * w,
        0.66 * w,
        0.4 * w,
        0.23 * w,
        0x7da646,
        21,
    );
}

fn sprout(
    seed: &mut u32,
    quads: &mut Vec<[f32; 21]>,
    shade_map: &mut [u8; SHADOW_CELLS],
    x: f64,
    y: f64,
    z: f64,
    species: u32,
    w: f64,
    h: f64,
    brightness: f64,
) {
    if species != 9 && species != 12 {
        for j in -4i32..=4i32 {
            for i in -4i32..=4i32 {
                let u = (x * 2.0 + 0.68).floor() as i32 + i;
                let v = (y * 2.0 + 0.94).floor() as i32 + j;
                if u < 0 || v < 0 || u >= 288 || v >= 288 {
                    continue;
                }

                let ii = i as f64;
                let jj = j as f64;
                let sun = (1.0 - (ii * ii * 0.090 + jj * jj * 0.076)).max(0.0).powi(2);
                let dx = (ii + 1.0) * (ii + 1.0);
                let dy = (jj + 1.0) * (jj + 1.0);
                let contact = (1.0 - (dx + dy) * 0.26).max(0.0);
                let value = (sun * 45.0 + contact * 57.0).floor() as u8;
                let cell = &mut shade_map[(u + v * 288) as usize];
                *cell = (*cell).max(value);
            }
        }
    }

    let theta = PI * (0.21 + rand(seed) * 0.55);
    let phase = x * 0.51 + y * 0.39 + rand(seed) * 0.71;
    for k in 0..2usize {
        let angle = theta + k as f64 * PI * 0.5;
        let a = angle.cos() * w;
        let b = angle.sin() * w;
        let shade = brightness * if k == 0 { 1.0 } else { 0.87 };
        let xyz = [x - 0.5 * a, y - 0.5 * b, z];
        let u = [a, b, 0.0];
        let v = [0.0, 0.0, h];
        let code = (8 * (24 + species)) as f64;
        push_quad(
            quads,
            xyz,
            code,
            u,
            v,
            [phase, shade, h],
            [0.0; 4],
            [0.0; 4],
        );
    }
}

fn water(kinds: &[u8; CELLS], x: f64, y: f64) -> bool {
    let ix = x.floor() as isize;
    let iy = y.floor() as isize;
    if ix < 0 || iy < 0 || ix >= W as isize || iy >= W as isize {
        return false;
    }
    kinds[iy as usize * W + ix as usize] == 1
}

fn next_flower(flowers: &[u32], r: f64) -> u32 {
    flowers[(r * flowers.len() as f64).floor() as usize]
}

fn shore_map(columns: &[u8; CELLS], wet: &[u8; CELLS], shadow: &[u8; SHADOW_CELLS]) -> Vec<u8> {
    let mut dist = [0u8; CELLS];
    for k in 0..CELLS {
        dist[k] = if columns[k] != 0 && wet[k] == 0 {
            0
        } else {
            54
        };
    }

    for step in [1i32, -1] {
        for j in 0..W {
            let y = if step > 0 { j } else { W - 1 - j };
            for i in 0..W {
                let x = if step > 0 { i } else { W - 1 - i };
                let k = y * W + x;
                if dist[k] == 0 {
                    continue;
                }

                let mut d = dist[k];
                if i > 0 {
                    let idx = (k as i32 - step) as usize;
                    d = d.min(dist[idx] + 3);
                }
                if j > 0 {
                    let prev = (k as i32 - (W as i32) * step) as usize;
                    d = d.min(dist[prev] + 3);
                    if i > 0 {
                        let idx = (prev as i32 - step) as usize;
                        d = d.min(dist[idx] + 4);
                    }
                    if i < W - 1 {
                        let idx = (prev as i32 + step) as usize;
                        d = d.min(dist[idx] + 4);
                    }
                }
                dist[k] = d;
            }
        }
    }

    let mut rg = vec![0u8; SHADOW_CELLS * 2];
    for y in 0..SHADOW_W {
        for x in 0..SHADOW_W {
            let id = y * SHADOW_W + x;
            rg[id * 2] = shadow[id];
            let d = dist[(y >> 1) * W + (x >> 1)] as f64;
            let round = (d * (255.0 / 54.0) + 0.5).floor();
            rg[id * 2 + 1] = (255.0 - round) as u8;
        }
    }
    rg
}

pub(super) fn dress(
    field: &LightField,
    seed: u32,
    mode: usize,
    packed: &[u8],
    columns: &[u8; 20736],
    corridor: impl Fn(f32, f32) -> u8,
    scene: usize,
    quads: &mut Vec<[f32; 21]>,
) -> Vec<u8> {
    let mut rng_seed = seed;
    let mut trail_seed = seed ^ 0xb4a1_32e9;
    let mut wet = [0u8; CELLS];
    let mut kinds = [0u8; CELLS];
    let mut top = [0u8; CELLS];

    let mut shade_map = [0u8; SHADOW_CELLS];
    let mut light = [0u8; CELLS];
    for face in packed.as_chunks::<17>().0 {
        let code = face[3];
        if code % 8 != 5 {
            continue;
        }

        let z = face[2];
        let material = code >> 3;
        let fw = face[4] as usize;
        let fh = face[5] as usize;
        let sum = face[10] as usize + face[12] as usize + face[14] as usize + face[16] as usize;
        let brightness = (sum / 4) as u8;

        for y in 0..fh {
            for x in 0..fw {
                let id = face[0] as usize + x + (face[1] as usize + y) * W;
                if material == 1 && z == columns[id] {
                    wet[id] = 1;
                }
                if z == columns[id] {
                    light[id] = brightness;
                }
                if z > top[id] {
                    top[id] = z;
                    kinds[id] = material;
                }
            }
        }
    }

    let wildflower: &[u32] = if mode == 3 {
        &[3, 7, 7, 6]
    } else if mode == 4 {
        &[5, 4, 3]
    } else {
        &[3, 3, 4, 4, 5, 6]
    };

    for i in (2..W).step_by(4) {
        for j in (2..W).step_by(4) {
            let key = i + j * W;
            let kind = kinds[key];
            if kind != 6 && kind != 11 && !(mode == 2 && kind == 12) {
                continue;
            }

            let z = columns[key];
            if corridor(i as f32, j as f32) > 1 {
                // Keep solid props off the path. A separate stream preserves the
                // rest of the seed's foliage when adding low, flexible blades.
                if mode != 1 && kind == 6 && z == top[key] && rand(&mut trail_seed) < 0.22 {
                    let size = 1.6 + rand(&mut trail_seed) * 0.65;
                    sprout(
                        &mut trail_seed,
                        quads,
                        &mut shade_map,
                        i as f64,
                        j as f64,
                        z as f64 - 0.07,
                        0,
                        2.75,
                        size,
                        0.54 + 0.49 * f64::from(field.sample(i as f32, j as f32).0),
                    );
                }
                continue;
            }

            let fi = i as f64;
            let fj = j as f64;
            let meadow = (fi * 0.19 + fj * 0.06).sin()
                + 0.63 * (fj * 0.31).sin()
                + 0.45 * (fi * 0.39 + fj * 0.19).cos();
            let patch = (fi * 0.32 + fj * 0.1).sin() + (fj * 0.27 + fi * 0.05).cos();
            let cover = 0.135 + 0.17 * meadow;
            let chance = if mode == 1 {
                0.025
            } else if mode == 2 {
                0.051
            } else {
                cover
            };
            if rand(&mut rng_seed) > chance {
                continue;
            }

            let x = fi + rand(&mut rng_seed) * 1.32 - 0.66;
            let y = fj + rand(&mut rng_seed) * 1.32 - 0.66;
            let size = 0.84 + rand(&mut rng_seed) * 0.34;
            let sun = 0.60 + 0.45 * (light[key] as f64 / 156.0).min(1.0);
            let id = rand(&mut rng_seed);
            let sprig: u32 = if mode == 2 {
                10
            } else if mode == 1 {
                11
            } else if id < 0.14 + patch.max(0.0) * 0.15 {
                next_flower(wildflower, rand(&mut rng_seed))
            } else if id > 0.85 {
                8
            } else if mode == 4 && id > 0.59 {
                2
            } else if id > 0.57 {
                1
            } else {
                0
            };
            let width = (match sprig {
                8 => 4.6,
                11 => 3.4,
                _ => 3.9,
            }) * size;
            let height = (match sprig {
                8 => 3.56,
                11 => 2.87,
                _ => 3.9,
            }) * size;
            sprout(
                &mut rng_seed,
                quads,
                &mut shade_map,
                x,
                y,
                z as f64 - 0.07,
                sprig,
                width,
                height,
                sun,
            );
        }
    }

    for i in 0..CELLS {
        let x = (i % W) as f64 + 0.5;
        let y = (i / W) as f64 + 0.5;
        let z = columns[i] as f64;
        if kinds[i] != 1 || y < 3.0 || y > 90.0 || x < 4.0 || x > 140.0 {
            continue;
        }
        if scene == 2 {
            continue;
        }
        if corridor(x as f32, y as f32) > 1 {
            continue;
        }

        let bank = !water(&kinds, x + 1.0, y) || !water(&kinds, x - 1.0, y);
        if !bank || rand(&mut rng_seed) > 0.149 {
            continue;
        }

        let inward = if water(&kinds, x + 1.0, y) { 1.0 } else { -1.0 };
        if rand(&mut rng_seed) < 0.29 || mode == 1 || mode == 2 {
            let color = if mode == 1 {
                0xc6deec
            } else if mode == 2 {
                0xce945d
            } else {
                0x8a9180
            };
            let scale = 0.5 + rand(&mut rng_seed) * 0.8;
            block(
                field,
                quads,
                x,
                y,
                z - 0.16,
                1.3 * scale,
                1.6 * scale,
                0.71 * scale,
                color,
                21,
            );
            block(
                field,
                quads,
                x + inward * 0.94,
                y - 0.6,
                z - 0.16,
                0.81,
                0.61,
                0.47,
                color,
                21,
            );
            continue;
        }

        let reed: u32 = if rand(&mut rng_seed) > 0.55 { 9 } else { 1 };
        let size = 3.25 + rand(&mut rng_seed) * 1.31;
        sprout(
            &mut rng_seed,
            quads,
            &mut shade_map,
            x - inward * 0.12,
            y,
            z - 0.06,
            reed,
            size * 0.64,
            size * 1.16,
            0.98,
        );
        if rand(&mut rng_seed) < 0.49
            && water(&kinds, x + 2.0 * inward, y)
            && water(&kinds, x + 3.0 * inward, y)
        {
            let u = x + inward * 2.3;
            block(
                field,
                quads,
                u,
                y,
                z + 0.02,
                2.77,
                1.83,
                0.086,
                0x639639,
                21,
            );
            block(
                field,
                quads,
                u + 0.22,
                y,
                z + 0.027,
                1.69,
                2.84,
                0.082,
                0x6a9f44,
                21,
            );
            if rand(&mut rng_seed) < 0.52 {
                flower(field, quads, u + 0.24, y, z + 0.21, 0xffc1bd, 0.89);
            }
        }
    }

    shore_map(columns, &wet, &shade_map)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terrain::animals::{Animals, WorldBrain};
    use crate::terrain::{Quad, World};

    fn sample(value: u8) -> (Vec<Quad>, Vec<Quad>) {
        let mut face = [value; 17];
        face[..4].copy_from_slice(&[72, 68, 29, 5]);
        let field = LightField::from_faces(&face);
        let mut props = Vec::new();
        block(&field, &mut props, 72., 68., 29., 1., 1., 2., 0xffeedd, 21);

        let mut quads = Vec::new();
        let mut brain = WorldBrain::step_deterministic(0, 0.);
        Animals {
            quads: &mut quads,
            world: World::Spruce,
            time: 0.,
            light: &field,
            brain: &mut brain,
        }
        .pose([0.4, -0.7, 0.4], None);

        (props, quads)
    }

    #[test]
    fn overlapping_sprouts_keep_the_strongest_shadow_in_either_order() {
        let shadows = |positions: &[f64]| {
            let mut seed = 1;
            let mut map = vec![0u8; SHADOW_CELLS];
            let mut quads = Vec::new();
            for &x in positions {
                let cells = map.as_mut_slice().try_into().unwrap();
                sprout(&mut seed, &mut quads, cells, x, 36., 8., 0, 1., 1., 1.);
            }
            map
        };
        let left = shadows(&[42.]);
        let right = shadows(&[43.]);
        let pair = shadows(&[42., 43.]);
        assert!(pair.iter().any(|&v| v > 0));
        assert_eq!(pair, shadows(&[43., 42.]));
        for ((a, b), value) in left.into_iter().zip(right).zip(pair) {
            assert_eq!(value, a.max(b));
        }
    }

    #[test]
    fn light_field_darkens_shaded_props_and_animals() {
        let (shade, animals) = sample(88);
        let (lit, bright) = sample(232);

        for quads in [&shade, &lit] {
            for side in &quads[..4] {
                let top = if side[6] > 0. { 14 } else { 15 };
                assert!(side[13] < side[top]);
                assert_eq!(side[top], side[16]);
            }
        }

        assert!(shade[5][13] < lit[5][13]);
        assert!(shade[5][17] < lit[5][17]);
        assert!(!animals.is_empty());
        assert_eq!(animals.len(), bright.len());
        for (a, b) in animals.iter().zip(bright) {
            assert_eq!(&a[..13], &b[..13]);
            for k in 13..21 {
                assert!(a[k] > 0. && a[k] < b[k]);
            }
        }
    }
}

mod pockets;

use super::{Quad, World, animals::Colony};

// Slots use local horizontal coordinates. A reflected island swaps dimensions
// as well as positions. Sample light only after resolving the final position.
struct Slot<'a> {
    field: &'a LightField,
    out: &'a mut Vec<Quad>,
    base: [f64; 3],
    turn: u8,
}

impl Slot<'_> {
    fn world(&self, [u, d, h]: [f64; 3]) -> [f64; 3] {
        let [x, y, z] = self.base;
        match self.turn {
            1 => [x - d, y + u, z + h],
            2 => [x - u, y - d, z + h],
            3 => [x + d, y - u, z + h],
            4 => [x - d, y - u, z + h],
            _ => [x + u, y + d, z + h],
        }
    }

    fn put(&mut self, p: [f64; 3], size: [f64; 3], color: u32, kind: u32) {
        let [x, y, z] = self.world(p);
        let [mut w, mut d, h] = size;
        if matches!(self.turn, 1 | 3 | 4) {
            std::mem::swap(&mut w, &mut d);
        }
        block(self.field, self.out, x, y, z, w, d, h, color, kind);
    }

    fn lantern(&mut self, x: f64, y: f64, hook: f64, chain: f64) {
        let top = hook - chain;
        self.put([x, y, top], [0.23, 0.23, chain], 0x332b29, 16);
        for z in [top - 2., top - 0.32] {
            self.put([x, y, z], [1.6, 1.6, 0.32], 0x463139, 16);
        }
        self.put([x, y, top - 1.68], [1.18, 1.18, 1.36], 0xffb757, 2);
    }

    fn crate_at(&mut self, x: f64, y: f64, z: f64, s: f64) {
        self.put([x, y, z], [s, s, s], 0xa66334, 7);
        for h in [0.1, s - 0.38] {
            self.put([x, y, z + h], [s + 0.12, s + 0.12, 0.28], 0x593e32, 16);
        }
        self.put(
            [x, y - s * 0.5 - 0.08, z + s * 0.55],
            [0.44, 0.16, 0.54],
            0xf6bc5d,
            16,
        );
    }
}

pub(super) fn furnish(
    world: World,
    field: &LightField,
    out: &mut Vec<Quad>,
    generated: Option<(&Colony, &[f32])>,
) {
    let (seed, mode) = match world {
        World::Island { seed, biome } => (seed, biome as usize),
        _ => (world.index() as u32, world.index()),
    };
    let mut slot = Slot {
        field,
        out,
        base: [0.; 3],
        turn: 0,
    };
    slot.pockets(world, mode, seed, generated);
}

#[cfg(test)]
mod acceptance;
