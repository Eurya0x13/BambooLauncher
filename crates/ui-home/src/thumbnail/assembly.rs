//! One background job for the creation wizard. The original poster supplies the
//! antialiased colors, while the mesh supplies depth, height and material.
use std::{io::Read, sync::Arc};

use flate2::read::GzDecoder;
use gpui_kit::RenderImage;
use image::RgbaImage;

use super::{World, closeup};

const W: usize = 768;
const H: usize = 720;

pub struct Pieces {
    pub stages: [Arc<RenderImage>; 4],
    pub layers: Vec<Layer>,
}

pub struct Layer {
    pub image: Arc<RenderImage>,
    pub bounds: [f32; 4],
    pub phase: f32,
}

struct Face {
    origin: [f32; 3],
    u: [f32; 3],
    v: [f32; 3],
    material: u8,
}

fn faces(world: World) -> (Vec<Face>, f32) {
    let visible = |code: u8| matches!(code & 7, 1 | 2 | 5);
    if let World::Island { seed, biome } = world {
        let field = crate::terrain::generator::field(seed, biome);
        let faces = field
            .faces
            .as_chunks::<17>()
            .0
            .iter()
            .filter(|f| visible(f[3]))
            .map(|f| {
                let axis = usize::from(f[3] & 7) / 2;
                let mut u = [0.; 3];
                let mut v = [0.; 3];
                u[(axis + 1) % 3] = f32::from(f[4]);
                v[(axis + 2) % 3] = f32::from(f[5]);

                Face {
                    origin: [f[0], f[1], f[2]].map(f32::from),
                    u,
                    v,
                    material: f[3] / 8,
                }
            })
            .collect();

        // Match the poster camera in ridge.hh and light.hh. The mesh
        // generator reflects the model itself for mirrored landscapes.
        let mut v = if seed == 0 { 78 } else { seed };
        v ^= v << 13;
        v ^= v >> 17;
        v ^= v << 5;
        let yaw = 0.69 + (v as f32 / u32::MAX as f32 - 0.5) * (6.28 * 0.038);
        return (
            faces,
            if field.anchors[19] == 0. {
                yaw
            } else {
                std::f32::consts::FRAC_PI_2 - yaw
            },
        );
    }

    let mut decoder = GzDecoder::new(world.mesh());
    let mut maps = vec![0; 36 * 36 + 288 * 288];
    decoder
        .read_exact(&mut maps)
        .expect("bundled height and shadow maps");
    let mut bytes = Vec::new();
    decoder
        .read_to_end(&mut bytes)
        .expect("bundled landscape geometry");
    let faces = bytes
        .as_chunks::<84>()
        .0
        .iter()
        .filter_map(|bytes| {
            let q: [f32; 21] = bytemuck::pod_read_unaligned(bytes);
            let code = q[3] as u16;
            (code < 24 * 8 && visible(code as u8)).then(|| Face {
                origin: [q[0], q[1], q[2]],
                u: [q[4], q[5], q[6]],
                v: [q[7], q[8], q[9]],
                material: (code / 8) as u8,
            })
        })
        .collect();

    (faces, 0.64)
}

// A lake can end below the tree line of a mountain. Choose cut heights by
// visible area (roughly 40%, 36%, 24%) and keep each terrace in one piece.
fn terraces(heights: &[u8]) -> [u8; 256] {
    let mut counts = [0usize; 256];
    for &z in heights {
        counts[usize::from(z)] += 1;
    }

    let area = heights.len() - counts[255];
    let mut below = 0;
    counts.map(|count| {
        let midpoint = (below * 2 + count) * 50;
        below += count;
        [12, 25, 40, 52, 64, 76, 84, 92].partition_point(|p| p * area < midpoint) as u8
    })
}

fn group(material: u8, terrace: u8) -> u8 {
    match (terrace, material) {
        (0..6, _) => terrace,
        (_, 2 | 4 | 19 | 20) => 8,
        (_, 3 | 9 | 14 | 22) => terrace.max(7),
        _ => terrace,
    }
}

fn classify(world: World, pixels: &[u8]) -> Vec<u8> {
    let (faces, yaw) = faces(world);
    let (s, c) = yaw.sin_cos();
    let (st, ct) = 0.52f32.sin_cos();
    let project = |[x, y, z]: [f32; 3]| {
        let d = c * x - s * y;
        [s * x + c * y, st * d - ct * z, ct * d + st * z]
    };

    let mut left = W;
    let mut right = 0;
    let mut bottom = 0;
    for (i, p) in pixels.chunks_exact(4).enumerate() {
        if p[3] > 127 {
            left = left.min(i % W);
            right = right.max(i % W);
            bottom = bottom.max(i / W);
        }
    }

    let mut bounds = [f32::MAX, f32::MIN, f32::MIN];
    for face in &faces {
        let [x, y, _] = project(face.origin);
        let u = project(face.u);
        let v = project(face.v);
        bounds[0] = bounds[0].min(x);
        bounds[1] = bounds[1].max(x + u[0] + v[0]);
        bounds[2] = bounds[2].max(y + u[1].max(0.) + v[1].max(0.));
    }

    let scale = (right - left + 1) as f32 / (bounds[1] - bounds[0]);
    let mut groups = vec![u8::MAX; W * H];
    let mut heights = vec![u8::MAX; W * H];
    let mut depth = vec![f32::MIN; W * H];
    for face in faces {
        let [x, y, z] = project(face.origin);
        let x = left as f32 + (x - bounds[0]) * scale;
        let y = bottom as f32 + 1. + (y - bounds[2]) * scale;
        let [a, b, du] = project(face.u);
        let [c, d, dv] = project(face.v);
        let det = (a * d - b * c) * scale;
        if det.abs() < 1e-5 {
            continue;
        }

        let rows = |v: f32| (y + v * scale).clamp(0., H as f32);
        let y0 = rows(b.min(0.) + d.min(0.)) as usize;
        let y1 = rows(b.max(0.) + d.max(0.)).ceil() as usize;
        let x1 = ((x + (a + c) * scale).ceil() as usize).min(W);
        for j in y0..y1 {
            let dy = j as f32 + 0.5 - y;
            for i in x as usize..x1 {
                let dx = i as f32 + 0.5 - x;
                let u = (dx * d - dy * c) / det;
                let v = (dy * a - dx * b) / det;
                if !(0.0..=1.).contains(&u) || !(0.0..=1.).contains(&v) {
                    continue;
                }

                let index = j * W + i;
                let distance = z + du * u + dv * v;
                if distance > depth[index] {
                    depth[index] = distance;
                    let height = face.origin[2] + u * face.u[2] + v * face.v[2];
                    heights[index] = height as u8;
                    groups[index] = face.material;
                }
            }
        }
    }

    let levels = terraces(&heights);
    for (material, z) in groups.iter_mut().zip(heights) {
        if z != u8::MAX {
            *material = group(*material, levels[usize::from(z)]);
        }
    }

    // The poster resolves four samples per pixel. At the silhouette its
    // coverage can extend just past the mesh sample at the pixel center.
    for (i, pixel) in pixels.chunks_exact(4).enumerate() {
        if groups[i] == u8::MAX && pixel[3] != 0 {
            let neighbors = [i.saturating_sub(W), i.saturating_sub(1), i + 1, i + W];
            groups[i] = neighbors
                .iter()
                .filter_map(|&n| groups.get(n).copied())
                .filter(|&g| g != u8::MAX)
                .min()
                .unwrap_or(8);
        }
    }

    groups
}

pub fn prepare(world: World, night: bool) -> Pieces {
    let complete = closeup(world, night);
    let pixels = complete.as_bytes(0).expect("landscape poster");
    let groups = classify(world, pixels);
    let image = |rgba| Arc::new(RenderImage::new(vec![image::Frame::new(rgba)]));
    let mut bounds = [[W, H, 0, 0]; 9];
    let mut ghost = RgbaImage::new(W as u32, H as u32);

    for (i, (p, ghost)) in pixels.chunks_exact(4).zip(ghost.pixels_mut()).enumerate() {
        if p[3] == 0 {
            continue;
        }
        let [x, y] = [i % W, i / W];
        let r = &mut bounds[groups[i] as usize];
        r[0] = r[0].min(x);
        r[1] = r[1].min(y);
        r[2] = r[2].max(x + 1);
        r[3] = r[3].max(y + 1);

        let gray = (u16::from(p[0]) + 3 * u16::from(p[1]) + 2 * u16::from(p[2])) / 6;
        let shade = (gray * 3 / 4 + 57) as u8;
        *ghost = image::Rgba([shade, shade, shade, (u16::from(p[3]) * 42 / 100) as u8]);
    }

    // Draw just one plate at rest. Independent texture filtering at fractional
    // sizes would otherwise leave hairline seams between adjacent pieces.
    let mut terrain = ghost.clone();
    let mut structures = ghost.clone();
    for (i, (ground, building)) in terrain
        .pixels_mut()
        .zip(structures.pixels_mut())
        .enumerate()
    {
        let part = groups[i];
        let color = &pixels[i * 4..][..4];
        if part < 3 {
            ground.0.copy_from_slice(color);
        }
        if part < 6 {
            building.0.copy_from_slice(color);
        }
    }

    let mut layers = Vec::new();
    for (id, [x, y, right, bottom]) in bounds.into_iter().enumerate() {
        if x >= right || y >= bottom {
            continue;
        }
        let w = right - x;
        let h = bottom - y;
        let part = RgbaImage::from_fn(w as u32, h as u32, |col, row| {
            let i = (row as usize + y) * W + x + col as usize;
            if groups[i] as usize == id {
                image::Rgba(pixels[i * 4..][..4].try_into().unwrap())
            } else {
                image::Rgba([0; 4])
            }
        });

        layers.push(Layer {
            bounds: [
                x as f32 / W as f32,
                y as f32 / H as f32,
                w as f32 / W as f32,
                h as f32 / H as f32,
            ],
            phase: (id / 3) as f32 + (id % 3) as f32 * 0.19,
            image: image(part),
        });
    }

    Pieces {
        stages: [image(ghost), image(terrain), image(structures), complete],
        layers,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn assembly_keeps_low_terraces_contiguous_regardless_of_material() {
        let levels = terraces(&(0..100).collect::<Vec<_>>());
        for material in 0..24 {
            for (z, &level) in levels.iter().take(76).enumerate() {
                let step = group(material, level) / 3;
                assert_eq!(step, u8::from(z >= 40));
            }
        }
    }

    #[test]
    fn assembly_layers_reconstruct_each_island_without_missing_or_duplicate_pixels() {
        // Layouts use three bits of the seed (see planScene in layouts.hh).
        let generated = (0..8).map(|layout| World::Island {
            seed: 0x1901_2020 | (layout << 21),
            biome: (layout % 6) as u8,
        });

        for world in World::ALL.into_iter().chain(generated) {
            let pieces = prepare(world, matches!(world, World::Island { .. }));
            let mut result = vec![0; W * H * 4];
            let mut counts = [0usize; 3];

            for layer in pieces.layers {
                let [x, y, w, _] = layer.bounds;
                let x = (x * W as f32).round() as usize;
                let y = (y * H as f32).round() as usize;
                let width = (w * W as f32).round() as usize;
                let pixels = layer.image.as_bytes(0).unwrap();

                for (i, p) in pixels.chunks_exact(4).enumerate() {
                    if p[3] == 0 {
                        continue;
                    }

                    let offset = ((y + i / width) * W + x + i % width) * 4;
                    assert_eq!(result[offset + 3], 0);
                    result[offset..offset + 4].copy_from_slice(p);
                    counts[layer.phase as usize] += 1;
                }
            }

            let total = counts.iter().sum::<usize>();
            assert!(
                counts.iter().all(|n| *n > total / 20),
                "{world:?}: {counts:?}"
            );
            let original = pieces.stages[3].as_bytes(0).unwrap();
            for (a, b) in original.chunks_exact(4).zip(result.chunks_exact(4)) {
                assert!(a == b || a[3] == 0 && b[3] == 0);
            }
        }
    }
}
