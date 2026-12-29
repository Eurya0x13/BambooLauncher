// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// Adapted from MochiFlyInText.kt and FlyTexture.desktop.kt.

const COLS: usize = 6;
const ROWS: usize = 5;
const DELAY: f32 = 0.045;
const DAMPING: f32 = 0.45;
const CURL: f32 = 1.25;
const NEAR: f32 = -0.45;
const DROP: f32 = 0.45;
const SQUASH: f32 = 0.5;
const FOCAL_LINES: f32 = 4.5;

pub(super) const POINTS: usize = (ROWS + 1) * (COLS + 1);
pub(super) const INDICES: usize = ROWS * COLS * 6;

#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub(super) struct Vertex {
    pub clip: [f32; 4],
    pub sample: [f32; 4],
    pub tint: [f32; 4],
}

fn smooth(x: f32) -> f32 {
    let t = x.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

fn omega(index: f32) -> f32 {
    14.1 / (1. + 0.06 * index.min(8.))
}

pub fn duration(count: usize) -> f32 {
    let last = count as f32;
    last * DELAY + (1. / 0.003_f32).ln() / (omega(last) * DAMPING)
}

fn spring(time: f32, index: f32) -> (f32, f32) {
    let t = (time - index * DELAY).max(0.);
    let w = omega(index);
    let root = (1. - DAMPING * DAMPING).sqrt();
    let (sin, cos) = (t * w * root).sin_cos();
    let decay = (-DAMPING * w * t).exp();
    (
        decay * (cos + DAMPING * sin / root),
        (decay * w * sin / root).abs(),
    )
}

pub(super) fn indices(count: usize) -> Vec<u32> {
    let mut result = Vec::with_capacity(count * INDICES);
    for glyph in 0..count {
        for row in 0..ROWS {
            for col in 0..COLS {
                let a = (glyph * POINTS + row * (COLS + 1) + col) as u32;
                let b = a + COLS as u32 + 1;
                result.extend([a, b, b + 1, a, b + 1, a + 1]);
            }
        }
    }
    result
}

pub(super) struct Ribbon {
    pub extent: [u32; 2],
    pub height: f32,
    pub padding: f32,
    pub edges: Vec<f32>,
}

impl Ribbon {
    pub fn write(&self, time: f32, color: [f32; 4], vertices: &mut [Vertex]) {
        let [w, h] = self.extent.map(|v| v as f32);
        let pad = self.padding;
        let focal = FOCAL_LINES * self.height;
        // The demo knows the entire line upfront. Track the part of the line
        // already revealed, just as the trailing edge of a growing stream moves.
        let cursor = ((time - 0.12) / (DELAY + 0.006)).clamp(0., (self.edges.len() - 1) as f32);
        let i = (cursor as usize).min(self.edges.len() - 2);
        let cx = pad + self.edges[i] + (self.edges[i + 1] - self.edges[i]) * (cursor - i as f32);
        for (i, pair) in self.edges.windows(2).enumerate() {
            let (_, velocity) = spring(time, i as f32 + 0.5);
            let motion = smooth(velocity / 12.);

            let mix = motion.min(smooth(7. / 12.));
            let [left, right] = [pair[0] + pad, pair[1] + pad];
            for col in 0..=COLS {
                let u = col as f32 / COLS as f32;
                let x = left + (right - left) * u;
                let (q, _) = spring(time, i as f32 + u);
                let alpha = (1. - smooth((q.abs() - 0.5) / 0.35)) * (1. - 0.45 * motion);
                let over = q.min(0.);
                let theta = CURL * q;
                let mid = (left + right) * 0.5;
                let dx = mid + (x - mid) * (1. - SQUASH * over * 0.5) - cx;
                for row in 0..=ROWS {
                    let y = self.height * row as f32 / ROWS as f32;
                    let rise = (self.height - y) * (1. + SQUASH * over);
                    let (arc, z) = if theta.abs() < 0.001 {
                        (rise, 0.)
                    } else {
                        let radius = self.height / theta;
                        let (sin, cos) = (rise / radius).sin_cos();
                        (radius * sin, radius * (cos - 1.))
                    };
                    let dy = self.height * (0.5 + DROP * q) - arc;
                    // Let the rasterizer divide by W and interpolate UV in perspective.
                    let depth = (1. + z / focal + NEAR * q).max(0.25);
                    let clip_x = (2. * cx / w - 1.) * depth + 2. * dx / w;
                    let clip_y = -2. * dy / h;
                    vertices[i * POINTS + row * (COLS + 1) + col] = Vertex {
                        clip: [clip_x, clip_y, 0., depth],
                        sample: [x / w, (pad + y) / h, mix, alpha],
                        tint: color,
                    };
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytemuck::Zeroable;

    fn ribbon() -> Ribbon {
        Ribbon {
            extent: [420, 160],
            height: 40.,
            padding: 60.,
            edges: (0..=10).map(|i| i as f32 * 30.).collect(),
        }
    }

    #[test]
    fn projection_is_reversible_and_settles_flat() {
        let mesh = ribbon();
        let mut vertices = vec![Vertex::zeroed(); 10 * POINTS];
        mesh.write(0., [1.; 4], &mut vertices);
        assert!(vertices.iter().all(|v| v.sample[3] == 0.));
        mesh.write(0.12, [1.; 4], &mut vertices);
        let peak = vertices.clone();
        assert!(peak[0].clip[3] < peak[ROWS * (COLS + 1)].clip[3]);
        mesh.write(duration(10), [1.; 4], &mut vertices);
        for v in &vertices {
            let [x, y, _, w] = v.clip;
            assert!((x / w - (v.sample[0] * 2. - 1.)).abs() < 0.004);
            assert!((y / w - (1. - v.sample[1] * 2.)).abs() < 0.004);
        }
        mesh.write(0.12, [1.; 4], &mut vertices);
        for (actual, expected) in vertices.iter().zip(&peak) {
            assert_eq!(actual.clip, expected.clip);
            assert_eq!(actual.sample, expected.sample);
        }
    }

    #[test]
    fn visible_mesh_stays_inside_the_target_throughout_the_wave() {
        let mesh = ribbon();
        let mut vertices = vec![Vertex::zeroed(); 10 * POINTS];
        let triangles = indices(10);
        assert_eq!(triangles.len(), 10 * INDICES);
        assert!(triangles.iter().all(|&i| (i as usize) < vertices.len()));
        for frame in 0..=240 {
            mesh.write(frame as f32 / 120., [1.; 4], &mut vertices);
            for v in vertices.iter().filter(|v| v.sample[3] > 0.01) {
                let [x, y, _, w] = v.clip;
                assert!(
                    w > 0. && x.abs() <= w && y.abs() <= w,
                    "{frame} {:?}",
                    v.clip
                );
            }
        }
    }
}
