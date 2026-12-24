//! The same baked sky and sunlight feed the static props and the moving rigs.
//! One sample per four world units, independent of the GPU shadow textures.

use super::Quad;

const SIDE: usize = 36;
const COUNT: usize = SIDE * SIDE;
const UNIT: f32 = u16::MAX as f32;

// UNORM16 keeps both channels in 5,184 bytes. All interpolation is in f32.
pub(crate) struct LightField {
    cells: [[u16; 2]; COUNT],
}

impl LightField {
    pub(crate) fn from_faces(faces: &[u8]) -> Self {
        Self::bake(faces.as_chunks::<17>().0.iter().filter_map(|f| {
            if f[3] & 7 != 5 {
                return None;
            }

            let mean = |i: usize| {
                let sum = [i, i + 2, i + 4, i + 6].map(|j| u16::from(f[j]));
                f32::from(sum.into_iter().sum::<u16>()) / 1020.
            };
            Some((f[0] as usize, f[1] as usize, [mean(9), mean(10)]))
        }))
    }

    pub(crate) fn from_quads(quads: &[Quad]) -> Self {
        Self::bake(quads.iter().filter_map(|q| {
            if q[3] as u32 % 8 != 5 || (q[3] * 4.) as u32 & 1 != 0 {
                return None;
            }

            let mean = |i: usize| q[i..i + 4].iter().sum::<f32>() * 0.25;
            Some((q[0] as usize, q[1] as usize, [mean(13), mean(17)]))
        }))
    }

    fn bake(faces: impl Iterator<Item = (usize, usize, [f32; 2])>) -> Self {
        let mut cells = [[0u16; 2]; COUNT];
        let mut counts = [0u16; COUNT];
        let mut missing = COUNT;

        for (x, y, pair) in faces {
            let index = (x / 4).min(SIDE - 1) + (y / 4).min(SIDE - 1) * SIDE;
            let count = &mut counts[index];
            missing -= usize::from(*count == 0);
            *count = count.saturating_add(1);
            let weight = 1. / f32::from(*count);

            for (channel, value) in cells[index].iter_mut().zip(pair) {
                let prev = f32::from(*channel);
                *channel = (prev + (value * UNIT - prev) * weight + 0.5) as u16;
            }
        }

        if missing == COUNT {
            cells.fill([u16::MAX; 2]);
        } else if missing > 0 {
            // Propagate in rings. A genuinely dark face is still a valid source.
            counts.iter_mut().for_each(|n| *n = u16::from(*n != 0));
            let mut ring = 1;
            while missing > 0 {
                for i in 0..COUNT {
                    if counts[i] != 0 {
                        continue;
                    }

                    let mut sum = [0u32; 2];
                    let mut n = 0;
                    let mut add = |j| {
                        if counts[j] > 0 && counts[j] <= ring {
                            let [a, b] = cells[j];
                            sum[0] += u32::from(a);
                            sum[1] += u32::from(b);
                            n += 1;
                        }
                    };
                    if i >= SIDE {
                        add(i - SIDE);
                    }
                    if i + SIDE < COUNT {
                        add(i + SIDE);
                    }
                    if i % SIDE > 0 {
                        add(i - 1);
                    }
                    if i % SIDE < SIDE - 1 {
                        add(i + 1);
                    }

                    if n > 0 {
                        cells[i] = sum.map(|x| (x / n) as u16);
                        counts[i] = ring + 1;
                        missing -= 1;
                    }
                }
                ring += 1;
            }
        }

        Self { cells }
    }

    pub(crate) fn sample(&self, x: f32, y: f32) -> (f32, f32) {
        // Coordinates are centered on the cells, including at shorelines.
        let axis = |p: f32| {
            let t = (p * 0.25 - 0.5).clamp(0., (SIDE - 1) as f32);
            let i = (t as usize).min(SIDE - 2);
            (i, t - i as f32)
        };
        let (x, u) = axis(x);
        let (y, v) = axis(y);
        let i = y * SIDE + x;
        let lerp = |a: f32, b: f32, t: f32| a + t * (b - a);
        let row = |j: usize, k: usize| {
            lerp(
                f32::from(self.cells[j][k]),
                f32::from(self.cells[j + 1][k]),
                u,
            )
        };
        let sample = |k| lerp(row(i, k), row(i + SIDE, k), v) / UNIT;

        (sample(0), sample(1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_mesh_encodings_agree_on_top_faces_and_fill_holes() {
        assert!(std::mem::size_of::<LightField>() < 10_000);
        let mut raw = Vec::new();
        let mut quads = Vec::new();
        for (x, y, code, sky) in [
            (1, 1, 5, 0),
            (1, 1, 1, 255),
            (5, 1, 13, 255),
            (1, 5, 5, 255),
            (5, 5, 5, 0),
            (5, 5, 5, 255),
        ] {
            let mut f = [0u8; 17];
            f[..4].copy_from_slice(&[x, y, 0, code]);
            let mut q = [0.; 21];
            q[..4].copy_from_slice(&[x as f32, y as f32, 0., code as f32 + 0.5]);
            for k in 0..4 {
                f[9 + k * 2] = sky;
                f[10 + k * 2] = 85 * k as u8;
                q[13 + k] = sky as f32 / 255.;
                q[17 + k] = k as f32 / 3.;
            }
            raw.extend(f);
            quads.push(q);
        }

        let f = LightField::from_faces(&raw);
        let q = LightField::from_quads(&quads);
        assert_eq!(f.cells, q.cells);
        assert_eq!(f.sample(-100., -2.).0, 0.);
        assert_eq!(q.sample(6., 2.).0, 1.);
        let (s, l) = f.sample(4., 4.);
        assert!((s - 0.625).abs() < 0.00002 && (l - 0.5).abs() < 0.00002);
        assert_eq!(f.sample(144., 144.), q.sample(175., 312.));
        assert!(f.sample(144., 144.).0 > 0.45);
        assert_eq!(LightField::from_faces(&[]).sample(0., 0.), (1., 1.));
    }
}
