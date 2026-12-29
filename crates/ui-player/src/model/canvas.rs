use image::RgbaImage;

use super::eye_rows;

#[derive(Clone, Copy)]
pub(super) struct V(pub(super) f32, pub(super) f32, pub(super) f32);

impl std::ops::Add for V {
    type Output = V;

    fn add(self, b: V) -> V {
        V(self.0 + b.0, self.1 + b.1, self.2 + b.2)
    }
}

impl std::ops::Sub for V {
    type Output = V;

    fn sub(self, b: V) -> V {
        V(self.0 - b.0, self.1 - b.1, self.2 - b.2)
    }
}

impl V {
    fn rotate(self, angles: V) -> V {
        let V(x, y, z) = self;
        let (s, c) = angles.0.sin_cos();
        let (y, z) = (c * y - s * z, s * y + c * z);
        let (s, c) = angles.1.sin_cos();
        let (x, z) = (c * x + s * z, c * z - s * x);
        let (s, c) = angles.2.sin_cos();

        V(c * x - s * y, s * x + c * y, z)
    }
}

#[derive(Clone, Copy)]
struct Lid {
    top: f32,
    edge: f32,
    cheek: u32,
}

// Rotated grid: four distinct positions along either axis, even on shallow slopes.
const OFFSETS: [(f32, f32); 4] = [
    (0.375, 0.125),
    (0.875, 0.375),
    (0.125, 0.625),
    (0.625, 0.875),
];

pub(super) struct EdgePixel {
    x: usize,
    samples: [([u8; 4], f32); 4],
}

impl EdgePixel {
    fn resolve(&self) -> [u8; 4] {
        // Average coverage in premultiplied space, returning straight BGRA to GPUI.
        let mut color = [0u32; 3];
        let mut alpha = 0u32;

        for (pixel, _) in self.samples {
            let a = pixel[3] as u32;
            alpha += a;

            for (sum, c) in color.iter_mut().zip(pixel) {
                *sum += c as u32 * a;
            }
        }

        if alpha == 0 {
            return [0; 4];
        }

        let [b, g, r] = color.map(|c| ((c + alpha / 2) / alpha) as u8);

        [b, g, r, ((alpha + 2) / 4) as u8]
    }
}

struct Face<'a> {
    atlas: &'a RgbaImage,
    a: V,
    du: V,
    dv: V,
    det: f32,
    light: f32,
    uv: [u32; 4],
    overlay: bool,
    mirrored: bool,
    bottom: bool,
    taper: f32,
    lid: Option<Lid>,
}

impl Face<'_> {
    #[inline(always)]
    fn sample<const SHELL_EDGE: bool>(
        &self,
        dx: f32,
        dy: f32,
        dst: &mut [u8; 4],
        depth: &mut f32,
        defer: impl FnOnce(f32, [u8; 4]),
    ) {
        let Self {
            atlas,
            a,
            du,
            dv,
            det,
            light,
            uv: [u, v, w, h],
            overlay,
            mirrored,
            bottom,
            taper,
            lid,
        } = *self;
        let s = (dx * dv.1 - dy * dv.0) / det;
        let t = (dy * du.0 - dx * du.1) / det;
        let end = if SHELL_EDGE { 1. - t * taper } else { 1. };

        if !(0.0..1.0).contains(&t) || !(0.0..end).contains(&s) {
            return;
        }

        let z = a.2 + s * du.2 + t * dv.2;
        if z <= *depth {
            return;
        }

        let dx = (s * w as f32) as u32;
        let tx = if mirrored { w - 1 - dx } else { dx };

        let ty = t * h as f32;
        let row = if bottom { h - 1 - ty as u32 } else { ty as u32 };
        let mut color = atlas.get_pixel(u + tx, v + row).0;

        if let Some(lid) = lid
            && matches!(tx, 1 | 2 | 5 | 6)
            && (lid.top..lid.edge).contains(&ty)
        {
            // Slide the lid down in face UV space, keeping a thin lash at its edge.
            color = atlas.get_pixel(u + tx, lid.cheek).0;

            if ty > lid.edge - 0.21 {
                for c in &mut color[..3] {
                    *c = (*c as f32 * 0.48) as u8;
                }
            }
        }

        let [r, g, b, alpha] = color;
        if overlay && alpha == 0 {
            return;
        }

        let lit = |c: u8| (c as f32 * light) as u8;
        let rgb = [lit(b), lit(g), lit(r)];
        if overlay && alpha < 255 {
            defer(z, [rgb[0], rgb[1], rgb[2], alpha]);
        } else {
            *depth = z;
            *dst = [rgb[0], rgb[1], rgb[2], 255];
        }
    }
}

// Only partially transparent texels need sorting. Opaque texels still use
// the depth buffer directly, even when they belong to the hat or cape.
pub(super) struct Layer {
    index: u32,
    z: f32,
    bgra: [u8; 4],
}

impl Layer {
    fn over(&self, dst: &mut [u8; 4], depth: &mut f32) {
        if self.z <= *depth {
            return;
        }

        *depth = self.z;
        if dst[3] == 0 {
            *dst = self.bgra;
            return;
        }

        // Return straight BGRA for both GPUI and the coverage resolve.
        let src = self.bgra[3] as u32;
        let back = (255 - src) * dst[3] as u32;
        let front = 255 * src;
        let weight = front + back;
        for (channel, color) in dst[..3].iter_mut().zip(self.bgra) {
            let sum = color as u32 * front + *channel as u32 * back;
            *channel = ((sum + weight / 2) / weight) as u8;
        }

        dst[3] = ((weight + 127) / 255) as u8;
    }
}

pub(super) struct Part {
    pub(super) size: [u32; 3],
    pub(super) uv: (u32, u32),
    pub(super) outer: Option<(u32, u32)>,
    pub(super) pivot: V,
    pub(super) offset: V,
    pub(super) rotation: V,
    pub(super) mirror: bool,
}

pub(super) struct Canvas<const SIZE: usize> {
    pub(super) pixels: RgbaImage,
    pub(super) depth: Vec<f32>,
    pub(super) layers: Vec<Layer>,
    pub(super) columns: (usize, usize),
    pub(super) camera: V,
    pub(super) blink: f32,
    pub(super) edges: Vec<EdgePixel>,
    pub(super) rows: Vec<usize>,
}

impl<const SIZE: usize> Canvas<SIZE> {
    pub(super) const SCALE: f32 = 9.5 * SIZE as f32 / 384.;

    pub(super) fn new(blink: f32, camera: V) -> Self {
        Self {
            pixels: RgbaImage::new(SIZE as u32, SIZE as u32),
            depth: vec![f32::NEG_INFINITY; SIZE * SIZE],
            layers: Vec::new(),
            columns: (SIZE, 0),
            edges: Vec::new(),
            rows: Vec::new(),
            blink,
            camera,
        }
    }

    pub(super) fn composite_layers(&mut self) {
        self.layers
            .sort_unstable_by(|a, b| a.index.cmp(&b.index).then_with(|| a.z.total_cmp(&b.z)));

        for layer in self.layers.drain(..) {
            let i = layer.index as usize;
            if self.rows.is_empty() {
                let pixel = &mut self.pixels[((i % SIZE) as u32, (i / SIZE) as u32)];
                layer.over(&mut pixel.0, &mut self.depth[i]);
            } else {
                let (pixel, depth) = &mut self.edges[i / 4].samples[i % 4];
                layer.over(pixel, depth);
            }
        }
    }

    // Collect both sides of each silhouette transition in scanline order.
    pub(super) fn find_edges(&mut self) {
        let covered = |i: usize| self.depth[i] != f32::NEG_INFINITY;
        self.rows.reserve(SIZE + 1);
        self.edges.reserve(SIZE * 4);
        // Keep the empty pixels on each side for coverage samples. Beyond that
        // band no projected face can contribute to a silhouette.
        let first = self.columns.0.saturating_sub(1);
        let last = (self.columns.1 + 1).min(SIZE);

        for y in 0..SIZE {
            self.rows.push(self.edges.len());

            for x in first..last {
                let i = y * SIZE + x;
                let inside = covered(i);

                if (x > 0 && covered(i - 1) != inside)
                    || (x + 1 < SIZE && covered(i + 1) != inside)
                    || (y > 0 && covered(i - SIZE) != inside)
                    || (y + 1 < SIZE && covered(i + SIZE) != inside)
                {
                    self.edges.push(EdgePixel {
                        x,
                        samples: [([0; 4], f32::NEG_INFINITY); 4],
                    });
                }
            }
        }

        self.rows.push(self.edges.len());
    }

    pub(super) fn resolve_edges(&mut self) {
        for (y, row) in self.rows.windows(2).enumerate() {
            for edge in &self.edges[row[0]..row[1]] {
                self.pixels[(edge.x as u32, y as u32)].0 = edge.resolve();
            }
        }
    }

    fn project(&self, p: V) -> V {
        // Orbit about the upright player before tilting the camera.
        let V(x, y, z) = p
            .rotate(V(0., self.camera.1, 0.))
            .rotate(V(self.camera.0, 0., 0.));
        let center = SIZE as f32 / 2.;
        V(center + x * Self::SCALE, center + y * Self::SCALE, z)
    }

    // Invert the projected face basis once, then interpolate texture and depth.
    pub(super) fn face<const SHELL_EDGE: bool>(
        &mut self,
        atlas: &RgbaImage,
        [a, b, c]: [V; 3],
        [u, v, w, h]: [u32; 4],
        overlay: bool,
        mirrored: bool,
        bottom: bool,
        taper: f32,
    ) {
        let du = b - a;
        let dv = c - a;
        let det = du.0 * dv.1 - du.1 * dv.0;

        // Openings in a textured shell reveal the inside of its far face.
        if det.abs() <= 0.001 || (det < 0. && (!overlay || SHELL_EDGE)) {
            return;
        }

        // An unused outer face is only a few texels in the atlas but may
        // cover thousands of samples in both the depth and coverage passes.
        if overlay && !SHELL_EDGE && (v..v + h).all(|y| (u..u + w).all(|x| atlas[(x, y)][3] == 0)) {
            return;
        }

        let d = b + dv;
        let bounds = |a: f32, b: f32, c: f32, d: f32| {
            a.min(b).min(c).min(d).floor() as usize
                ..(a.max(b).max(c).max(d).ceil() as usize).min(SIZE)
        };
        let xs = bounds(a.0, b.0, c.0, d.0);
        if xs.is_empty() {
            return;
        }
        if self.rows.is_empty() {
            self.columns.0 = self.columns.0.min(xs.start);
            self.columns.1 = self.columns.1.max(xs.end);
        }

        // Project scales X/Y to pixels but keeps depth in model units.
        // Compute the unit normal in camera space so all resolutions agree.
        let nx = du.1 * dv.2 - du.2 * dv.1;
        let up = du.0 * dv.2 - du.2 * dv.0;
        let nz = det / Self::SCALE;
        let length = (nx * nx + up * up + nz * nz).sqrt();
        let light = 0.72 + (0.30 * nz.abs() + 0.16 * up * det.signum()) / length;

        let face = Face {
            atlas,
            a,
            du,
            dv,
            det,
            light,
            uv: [u, v, w, h],
            overlay,
            mirrored,
            bottom,
            taper,
            lid: if self.blink > 0. && !overlay && [u, v, w, h] == [8, 8, 8, 8] {
                eye_rows(atlas).map(|(top, bottom)| Lid {
                    top: (top - v) as f32,
                    edge: (top - v) as f32 + (bottom + 1 - top) as f32 * self.blink,
                    cheek: bottom + 1,
                })
            } else {
                None
            },
        };

        for y in bounds(a.1, b.1, c.1, d.1) {
            let dy = y as f32 - a.1;
            if self.rows.is_empty() {
                for x in xs.clone() {
                    face.sample::<SHELL_EDGE>(
                        x as f32 + 0.5 - a.0,
                        dy + 0.5,
                        &mut self.pixels[(x as u32, y as u32)].0,
                        &mut self.depth[y * SIZE + x],
                        |z, bgra| {
                            self.layers.push(Layer {
                                index: (y * SIZE + x) as u32,
                                z,
                                bgra,
                            })
                        },
                    );
                }
            } else {
                // Replay only the sparse edge pixels, keeping independent occlusion per sample.
                for i in self.rows[y]..self.rows[y + 1] {
                    let edge = &mut self.edges[i];
                    if edge.x >= xs.end {
                        break;
                    }

                    if edge.x < xs.start {
                        continue;
                    }

                    for (j, (ox, oy)) in OFFSETS.into_iter().enumerate() {
                        let (dst, depth) = &mut edge.samples[j];
                        face.sample::<SHELL_EDGE>(
                            edge.x as f32 - a.0 + ox,
                            dy + oy,
                            dst,
                            depth,
                            |z, bgra| {
                                self.layers.push(Layer {
                                    index: (i * 4 + j) as u32,
                                    z,
                                    bgra,
                                })
                            },
                        );
                    }
                }
            }
        }
    }

    // Join exposed opaque texels to their matching edges on the base cuboid.
    // Each wall is a trapezoid. The inner edge shrinks along its own axis,
    // which differs between a slim sleeve's width, height and depth.
    fn shell_edges(
        &mut self,
        atlas: &RgbaImage,
        [a, b, c]: [V; 3],
        [inner, right, down]: [V; 3],
        [u, v, w, h]: [u32; 4],
        grow: f32,
        bottom: bool,
    ) {
        let scale = |p: V, k: f32| V(p.0 * k, p.1 * k, p.2 * k);
        let du = scale(b - a, 1. / w as f32);
        let dv = scale(c - a, 1. / h as f32);
        let iu = scale(right - inner, 1. / w as f32);
        let iv = scale(down - inner, 1. / h as f32);
        let horizontal = 2. * grow / (w as f32 + 2. * grow);
        let vertical = 2. * grow / (h as f32 + 2. * grow);
        let row = |y| v + if bottom { h - 1 - y } else { y };

        for y in 0..h {
            for x in 0..w {
                let opaque = |x, y| atlas.get_pixel(u + x, row(y))[3] == 255;
                if !opaque(x, y) {
                    continue;
                }

                let p = a + scale(du, x as f32) + scale(dv, y as f32);
                let q = inner + scale(iu, x as f32) + scale(iv, y as f32);
                for (exposed, wall, taper) in [
                    (x == 0 || !opaque(x - 1, y), [p, p + dv, q], vertical),
                    (
                        x + 1 == w || !opaque(x + 1, y),
                        [p + du + dv, p + du, q + iu + iv],
                        vertical,
                    ),
                    (y == 0 || !opaque(x, y - 1), [p + du, p, q + iu], horizontal),
                    (
                        y + 1 == h || !opaque(x, y + 1),
                        [p + dv, p + du + dv, q + iv],
                        horizontal,
                    ),
                ] {
                    if exposed {
                        self.face::<true>(
                            atlas,
                            wall,
                            [u + x, row(y), 1, 1],
                            true,
                            false,
                            false,
                            taper,
                        );
                    }
                }
            }
        }
    }

    pub(super) fn draw(&mut self, part: &Part, atlas: &RgbaImage, outer: bool) {
        let [w, h, d] = part.size;
        let (u, v) = if outer {
            let Some(uv) = part.outer else { return };
            uv
        } else {
            part.uv
        };

        let grow = if !outer || d == 1 {
            0.
        } else if h == 8 {
            0.5
        } else {
            0.25
        };

        let corners = |grow: f32| {
            let x = w as f32 / 2. + grow;
            let y = h as f32 / 2. + grow;
            let z = d as f32 / 2. + grow;
            [
                V(-x, -y, z),
                V(x, -y, z),
                V(-x, y, z),
                V(x, y, z),
                V(-x, -y, -z),
                V(x, -y, -z),
                V(-x, y, -z),
                V(x, y, -z),
            ]
            .map(|mut p| {
                if part.mirror {
                    p.0 = -p.0;
                }

                self.project(part.pivot + (part.offset + p).rotate(part.rotation))
            })
        };
        let points = corners(grow);
        let inner = (grow > 0.).then(|| corners(0.));

        // First three corners in texture order: top left, top right, bottom left.
        for ([a, b, c], uv) in [
            ([0, 1, 2], [u + d, v + d, w, h]),
            ([5, 4, 7], [u + 2 * d + w, v + d, w, h]),
            ([4, 0, 6], [u, v + d, d, h]),
            ([1, 5, 3], [u + d + w, v + d, d, h]),
            ([4, 5, 0], [u + d, v, w, d]),
            ([2, 3, 6], [u + d + w, v, w, d]),
        ] {
            // The bottom face starts at the front edge but its UVs start at the back.
            let bottom = uv[1] == v && uv[0] == u + d + w;
            if let Some(inner) = inner.as_ref() {
                self.shell_edges(
                    atlas,
                    [points[a], points[b], points[c]],
                    [inner[a], inner[b], inner[c]],
                    uv,
                    grow,
                    bottom,
                );
            }

            let (a, b, c) = (points[a], points[b], points[c]);
            let face = if part.mirror {
                [b, a, b + (c - a)]
            } else {
                [a, b, c]
            };

            self.face::<false>(atlas, face, uv, outer, part.mirror, bottom, 0.);
        }
    }
}
