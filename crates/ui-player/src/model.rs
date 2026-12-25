//! Orthographic player in skin texels. X points right, Y down, Z toward the viewer.
use super::skin::Model;
use image::RgbaImage;
use std::f32::consts::PI;

#[derive(Clone, Copy)]
struct V(f32, f32, f32);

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

#[derive(Default)]
pub(super) struct Pose {
    pub blink: f32,
    pub turn: f32,
    pub seated: bool,
    pub flourish: Flourish,
    pub yaw: f32,
    pub pitch: f32,
    pub gaze: (f32, f32),
}

// Joint accents for the wardrobe spin. Distances are in skin texels.
#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub(super) struct Flourish {
    lift: f32,
    reach: f32,
    trail: f32,
    nod: f32,
}

impl Flourish {
    pub(super) fn spin(t: f32, amplitude: f32) -> Self {
        let pulse = |start: f32, end: f32| {
            if t <= start || t >= end {
                return 0.;
            }

            amplitude * (PI * (t - start) / (end - start)).sin().powi(2)
        };

        // The head leads the takeoff. The arms open before the apex,
        // while the cape settles a beat after the feet touch down.
        let airborne = ((t - 0.16) / 0.58).clamp(0., 1.);

        Self {
            lift: amplitude * 1.95 * 4. * airborne * (1. - airborne),
            reach: pulse(0.08, 0.81),
            trail: pulse(0.24, 0.94),
            nod: -0.18 * pulse(0., 0.22) + 0.09 * pulse(0.20, 0.62) - 0.16 * pulse(0.69, 1.),
        }
    }
}

// Detect paired single-row and shaded two-row eyes in the base face.
// Coordinates below are atlas rows, inclusive. Never paint over a face accessory.
fn eye_rows(atlas: &RgbaImage) -> Option<(u32, u32)> {
    if atlas.width() < 64 || atlas.height() < 32 {
        return None;
    }

    let pixel = |x: u32, y: u32| atlas.get_pixel(x, y).0;
    let close = |a: [u8; 4], b: [u8; 4]| (0..3).all(|i| a[i].abs_diff(b[i]) < 38);
    let paired = |y| close(pixel(10, y), pixel(13, y)) && close(pixel(9, y), pixel(14, y));
    let sides = [(9, 10), (14, 13)];
    let contrast = |y| {
        paired(y)
            && sides.iter().all(|&(white, pupil)| {
                let outer = pixel(white, y);
                let inner = pixel(pupil, y);
                (0..3).all(|i| outer[i] > inner[i].saturating_add(24))
            })
    };

    for bottom in [14, 13, 12] {
        if !paired(bottom)
            || !sides.iter().all(|&(white, pupil)| {
                let eye = pixel(white, bottom);
                let iris = pixel(pupil, bottom);

                eye[..3].iter().all(|&c| c >= 196)
                    && iris[..3].iter().any(|&c| c < 150)
                    && close(pixel(white, bottom + 1), pixel(pupil, bottom + 1))
                    && !close(iris, pixel(pupil, bottom + 1))
            })
        {
            continue;
        }

        let top = if bottom > 12 && contrast(bottom - 1) {
            bottom - 1
        } else {
            bottom
        };

        let clear = [9, 10, 13, 14].into_iter().all(|x| {
            pixel(x, bottom + 1)[3] == 255
                && (top..=bottom).all(|y| pixel(x, y)[3] == 255 && pixel(x + 32, y)[3] == 0)
        });
        return clear.then_some((top, bottom));
    }

    None
}

pub(super) fn has_eyes(atlas: &RgbaImage) -> bool {
    eye_rows(atlas).is_some()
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

struct EdgePixel {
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
    lid: Option<Lid>,
}

impl Face<'_> {
    #[inline(always)]
    fn sample<const HAT_EDGE: bool>(&self, dx: f32, dy: f32, dst: &mut [u8; 4], depth: &mut f32) {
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
            lid,
        } = *self;
        let s = (dx * dv.1 - dy * dv.0) / det;
        let t = (dy * du.0 - dx * du.1) / det;
        let end = if HAT_EDGE { 1. - t / 9. } else { 1. };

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
        let mut color = atlas.get_pixel(u + tx, v + ty as u32).0;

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

        *depth = z;

        // GPUI uploads BGRA. Base skin faces are always opaque.
        let opacity = if overlay { alpha as f32 / 255. } else { 1. };
        for (out, channel) in dst[..3].iter_mut().zip([b, g, r]) {
            *out = (channel as f32 * light * opacity + *out as f32 * (1. - opacity)) as u8;
        }

        dst[3] = (255. * opacity + dst[3] as f32 * (1. - opacity)) as u8;
    }
}

struct Canvas<const SIZE: usize> {
    pixels: RgbaImage,
    depth: Vec<f32>,
    camera: V,
    blink: f32,
    edges: Vec<EdgePixel>,
    rows: Vec<usize>,
}

impl<const SIZE: usize> Canvas<SIZE> {
    const SCALE: f32 = 9.5 * SIZE as f32 / 384.;

    // Collect both sides of each silhouette transition in scanline order.
    fn find_edges(&mut self) {
        let covered = |i: usize| self.depth[i] != f32::NEG_INFINITY;
        self.rows.reserve(SIZE + 1);
        self.edges.reserve(SIZE * 4);

        for y in 0..SIZE {
            self.rows.push(self.edges.len());

            for x in 0..SIZE {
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

    fn resolve_edges(&mut self) {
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
    fn face<const HAT_EDGE: bool>(
        &mut self,
        atlas: &RgbaImage,
        [a, b, c]: [V; 3],
        [u, v, w, h]: [u32; 4],
        overlay: bool,
        mirrored: bool,
    ) {
        let du = b - a;
        let dv = c - a;
        let det = du.0 * dv.1 - du.1 * dv.0;

        if det <= 0.001 {
            return;
        }

        let d = b + dv;
        let bounds = |a: f32, b: f32, c: f32, d: f32| {
            a.min(b).min(c).min(d).floor() as usize
                ..(a.max(b).max(c).max(d).ceil() as usize).min(SIZE)
        };
        let xs = bounds(a.0, b.0, c.0, d.0);
        let light = 0.72
            + 0.30 * det / (Self::SCALE * Self::SCALE * (w * h) as f32).max(det)
            + 0.16 * (du.0 * dv.2 - du.2 * dv.0) / (Self::SCALE * Self::SCALE * (w * h) as f32);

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
                    face.sample::<HAT_EDGE>(
                        x as f32 + 0.5 - a.0,
                        dy + 0.5,
                        &mut self.pixels[(x as u32, y as u32)].0,
                        &mut self.depth[y * SIZE + x],
                    );
                }
            } else {
                // Replay only the sparse edge pixels, keeping independent occlusion per sample.
                for edge in &mut self.edges[self.rows[y]..self.rows[y + 1]] {
                    if edge.x >= xs.end {
                        break;
                    }

                    if edge.x < xs.start {
                        continue;
                    }

                    for ((dst, depth), (ox, oy)) in edge.samples.iter_mut().zip(OFFSETS) {
                        face.sample::<HAT_EDGE>(edge.x as f32 - a.0 + ox, dy + oy, dst, depth);
                    }
                }
            }
        }
    }

    // The hat is a 9-unit shell around an 8-unit head. Close exposed
    // opaque texel edges down to the matching position on the inner cube.
    // Orthographic projection preserves the 8/9 ratio even after rotation.
    fn hat_edges(
        &mut self,
        atlas: &RgbaImage,
        [a, b, c]: [V; 3],
        [u, v, _, _]: [u32; 4],
        center: V,
    ) {
        let scale = |p: V, k: f32| V(p.0 * k, p.1 * k, p.2 * k);
        let du = scale(b - a, 0.125);
        let dv = scale(c - a, 0.125);

        for y in 0..8 {
            for x in 0..8 {
                let opaque = |x, y| atlas.get_pixel(u + x, v + y)[3] == 255;
                if !opaque(x, y) {
                    continue;
                }

                let p = a + scale(du, x as f32) + scale(dv, y as f32);
                for (exposed, start, end) in [
                    (x == 0 || !opaque(x - 1, y), p, p + dv),
                    (x == 7 || !opaque(x + 1, y), p + du + dv, p + du),
                    (y == 0 || !opaque(x, y - 1), p + du, p),
                    (y == 7 || !opaque(x, y + 1), p + dv, p + du + dv),
                ] {
                    if exposed {
                        let inside = start + scale(center - start, 1. / 9.);
                        self.face::<true>(
                            atlas,
                            [start, end, inside],
                            [u + x, v + y, 1, 1],
                            true,
                            false,
                        );
                    }
                }
            }
        }
    }

    fn draw(&mut self, part: &Part, atlas: &RgbaImage, outer: bool) {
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

        let x = w as f32 / 2. + grow;
        let y = h as f32 / 2. + grow;
        let z = d as f32 / 2. + grow;
        let points = [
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
        });

        // First three corners in texture order: top left, top right, bottom left.
        for ([a, b, c], uv) in [
            ([0, 1, 2], [u + d, v + d, w, h]),
            ([5, 4, 7], [u + 2 * d + w, v + d, w, h]),
            ([4, 0, 6], [u, v + d, d, h]),
            ([1, 5, 3], [u + d + w, v + d, d, h]),
            ([4, 5, 0], [u + d, v, w, d]),
            ([2, 3, 6], [u + d + w, v, w, d]),
        ] {
            let (a, b, c) = (points[a], points[b], points[c]);
            let face = if part.mirror {
                [b, a, b + (c - a)]
            } else {
                [a, b, c]
            };

            if outer && part.size == [8, 8, 8] {
                let center = self.project(part.pivot + part.offset.rotate(part.rotation));
                self.hat_edges(atlas, face, uv, center);
            }

            self.face::<false>(atlas, face, uv, outer, part.mirror);
        }
    }
}
struct Part {
    size: [u32; 3],
    uv: (u32, u32),
    outer: Option<(u32, u32)>,
    pivot: V,
    offset: V,
    rotation: V,
    mirror: bool,
}

pub(super) fn render(
    atlas: &RgbaImage,
    model: Model,
    cape: Option<&RgbaImage>,
    pose: Pose,
) -> RgbaImage {
    render_at::<384>(atlas, model, cape, pose)
}

/// The porch camera looks down. Return the projected contact with the floor or
/// bench, in units of the square image, so the caller never guesses a baseline.
pub fn figure(
    atlas: &RgbaImage,
    model: Model,
    yaw: f32,
    pitch: f32,
    seated: bool,
) -> (RgbaImage, f32) {
    let pose = Pose {
        yaw,
        pitch: -pitch,
        seated,
        gaze: (-0.08, -yaw * 0.35),
        ..Pose::default()
    };

    let contact = if seated { 6. } else { 16. };
    let anchor = 0.5 + contact * pitch.cos() * Canvas::<256>::SCALE / 256.;
    (render_at::<256>(atlas, model, None, pose), anchor)
}

/// The same figure for a scene, where it stands almost as tall as the window.
pub(crate) fn portrait(
    atlas: &RgbaImage,
    model: Model,
    cape: Option<&RgbaImage>,
    pose: Pose,
) -> RgbaImage {
    render_at::<768>(atlas, model, cape, pose)
}

/// Medium-resolution portrait for 1x desktop displays and interactive updates.
pub(crate) fn portrait_medium(
    atlas: &RgbaImage,
    model: Model,
    cape: Option<&RgbaImage>,
    pose: Pose,
) -> RgbaImage {
    render_at::<512>(atlas, model, cape, pose)
}

pub fn thumbnail(atlas: &RgbaImage, model: Model) -> RgbaImage {
    let (yaw, pitch) = super::player::DEFAULT_VIEW;

    render_at::<192>(
        atlas,
        model,
        None,
        Pose {
            yaw,
            pitch,
            ..Pose::default()
        },
    )
}

fn render_at<const SIZE: usize>(
    atlas: &RgbaImage,
    model: Model,
    cape: Option<&RgbaImage>,
    pose: Pose,
) -> RgbaImage {
    let mut canvas = Canvas::<SIZE> {
        pixels: RgbaImage::new(SIZE as u32, SIZE as u32),
        depth: vec![f32::NEG_INFINITY; SIZE * SIZE],
        edges: Vec::new(),
        rows: Vec::new(),
        blink: pose.blink,
        camera: V(pose.pitch, pose.yaw, 0.),
    };
    let legacy = atlas.height() == 32;
    let hat = !legacy || (0..32).any(|y| (32..64).any(|x| atlas.get_pixel(x, y)[3] < 128));
    let arm = if model == Model::Slim { 3 } else { 4 };

    let Flourish {
        lift,
        reach,
        trail,
        nod,
    } = pose.flourish;
    let hip = V(0., 4. - lift, 0.);
    let neck = hip + V(0., -12., 0.);
    let sit = f32::from(pose.seated);
    let mut parts = Vec::with_capacity(6);

    parts.extend([
        Part {
            size: [8, 8, 8],
            uv: (0, 0),
            outer: hat.then_some((32, 0)),
            pivot: neck,
            offset: V(0., -4., 0.),
            rotation: V(pose.gaze.1 + nod, pose.gaze.0, 0.075 * reach),
            mirror: false,
        },
        Part {
            size: [8, 12, 4],
            uv: (16, 16),
            outer: (!legacy).then_some((16, 32)),
            pivot: hip,
            offset: V(0., -6., 0.),
            rotation: V(0., 0., 0.),
            mirror: false,
        },
    ]);

    for side in [-1., 1.] {
        let left = side > 0.;
        let mirror = left && legacy;

        let shoulder = neck + V(side * (4. + arm as f32 / 2.), 2., 0.);

        parts.push(Part {
            size: [arm, 12, 4],
            uv: if left && !legacy { (32, 48) } else { (40, 16) },
            outer: (!legacy).then_some(if left { (48, 48) } else { (40, 32) }),
            pivot: shoulder,
            offset: V(0., 4., 0.),
            rotation: V(
                side * (0.14 * pose.turn + 0.24 * reach) + sit * 0.37,
                0.,
                -side * (0.06 + 0.13 * pose.turn + 0.46 * reach) + 0.12 * reach,
            ),
            mirror,
        });
        parts.push(Part {
            size: [4, 12, 4],
            uv: if left && !legacy { (16, 48) } else { (0, 16) },
            outer: (!legacy).then_some(if left { (0, 48) } else { (0, 32) }),
            pivot: hip + V(side * 2., 0., 0.),
            offset: V(0., 6., 0.),
            rotation: V(
                sit * (PI * 0.5 - 0.11) - side * 0.32 * reach,
                side * sit * 0.10,
                -side * 0.08 * reach,
            ),
            mirror,
        });
    }

    let draw = |canvas: &mut Canvas<SIZE>| {
        for outer in [false, true] {
            for part in &parts {
                canvas.draw(part, atlas, outer);
            }
        }

        if let Some(cape) = cape {
            canvas.draw(
                &Part {
                    size: [10, 16, 1],
                    uv: (0, 0),
                    outer: Some((0, 0)),
                    pivot: neck + V(0., 0., -3.),
                    offset: V(0., 8., 0.),
                    rotation: V(0.16 + 0.17 * pose.turn + 0.38 * trail, PI, 0.10 * trail),
                    mirror: false,
                },
                cape,
                true,
            );
        }
    };
    draw(&mut canvas);
    canvas.find_edges();
    draw(&mut canvas);
    canvas.resolve_edges();

    canvas.pixels
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    fn pose(yaw: f32) -> Pose {
        Pose {
            yaw,
            pitch: 0.,
            ..Pose::default()
        }
    }

    #[test]
    fn front_back_and_hat_use_their_own_texels() {
        let mut atlas = RgbaImage::new(64, 64);
        for y in 8..16 {
            for x in 8..16 {
                atlas.put_pixel(x, y, Rgba([255, 0, 0, 255]));
                atlas.put_pixel(x + 16, y, Rgba([0, 0, 255, 255]));
                atlas.put_pixel(x + 32, y, Rgba([0, 255, 0, 128]));
            }
        }

        let front = render(&atlas, Model::Classic, None, pose(0.));
        let back = render(&atlas, Model::Classic, None, pose(PI));
        let [b, g, r, a] = front.get_pixel(192, 78).0;

        assert!(g > 100 && r > 100 && b == 0 && a == 255);
        let [b, g, r, a] = back.get_pixel(192, 78).0;
        assert!(b > 220 && g == 0 && r == 0 && a == 255);
    }

    #[test]
    fn isolated_top_texels_connect_to_head_without_filling_transparent_neighbors() {
        let mut atlas = RgbaImage::new(64, 64);
        atlas.put_pixel(44, 1, Rgba([255, 0, 0, 255]));

        for pitch in [0., -0.08, -0.25] {
            let frame = render(&atlas, Model::Slim, None, Pose { pitch, ..pose(0.) });
            let first = (0..100).find(|&y| frame[(196, y)][3] >= 128).unwrap();
            assert!(frame[(196, first)][2] > 0);
            assert_eq!(frame[(183, first)][3], 0);
            assert!((first..100).all(|y| frame[(196, y)][3] >= 128));
        }
    }

    #[test]
    fn supersampling_resolves_actual_coverage_and_preserves_texels() {
        let mut canvas = Canvas::<12> {
            pixels: RgbaImage::new(12, 12),
            depth: vec![f32::NEG_INFINITY; 144],
            blink: 0.,
            camera: V(0., 0., 0.),
            edges: Vec::new(),
            rows: Vec::new(),
        };
        let atlas = RgbaImage::from_pixel(1, 1, Rgba([240, 30, 60, 255]));
        let draw = |c: &mut Canvas<12>| {
            c.face::<false>(
                &atlas,
                [V(2.25, 2., 0.), V(8.5, 2., 0.), V(2.25, 10., 0.)],
                [0, 0, 1, 1],
                false,
                false,
            )
        };

        draw(&mut canvas);
        let solid = canvas.pixels[(5, 5)];
        canvas.find_edges();
        assert!(!canvas.edges.is_empty());
        draw(&mut canvas);
        canvas.resolve_edges();
        assert_eq!(canvas.pixels[(5, 5)], solid);
        assert_eq!(canvas.pixels[(1, 5)][3], 0);
        assert_eq!(canvas.pixels[(2, 5)][3], 191);
        assert_eq!(canvas.pixels[(8, 5)][3], 128);
        assert_eq!(&canvas.pixels[(8, 5)].0[..3], &solid.0[..3]);
    }

    #[test]
    fn legacy_arms_are_mirrored() {
        let mut atlas = RgbaImage::new(64, 32);
        for y in 20..32 {
            for x in 44..48 {
                atlas.put_pixel(x, y, Rgba([50 * (x - 43) as u8, 0, 0, 255]));
            }
        }

        let front = render(&atlas, Model::Classic, None, pose(0.));
        assert_ne!(front.get_pixel(120, 165), front.get_pixel(145, 165));

        for x in 120..146 {
            assert_eq!(front.get_pixel(x, 165), front.get_pixel(383 - x, 165));
        }
    }

    #[test]
    fn spin_returns_to_rest_and_fits_the_preview() {
        assert_eq!(Flourish::spin(0., 1.), Flourish::default());
        assert_eq!(Flourish::spin(1., 1.), Flourish::default());
        assert!(Flourish::spin(0.45, 1.).lift > 1.9);
        let atlas = super::super::Skin::builtin(Model::Classic)
            .unwrap()
            .rgba()
            .unwrap();
        let cape = RgbaImage::from_pixel(64, 32, Rgba([0, 128, 64, 255]));

        for i in 0..=24 {
            let t = i as f32 / 24.;
            for pitch in [-0.85, -0.3, 0., 0.3, 0.85] {
                let frame = render_at::<96>(
                    &atlas,
                    Model::Classic,
                    Some(&cape),
                    Pose {
                        yaw: 2. * PI * t * t * (3. - 2. * t),
                        pitch,
                        turn: (PI * t).sin().powi(2),
                        flourish: Flourish::spin(t, 1.),
                        ..Pose::default()
                    },
                );
                assert!(
                    frame
                        .enumerate_pixels()
                        .all(|(x, y, c)| c[3] == 0 || (x > 0 && x < 95 && y > 0 && y < 95)),
                    "clipping at {t} {pitch}"
                );
            }
        }
    }

    #[test]
    fn blinking_is_limited_to_uncovered_eyes() {
        for model in [Model::Slim, Model::Classic] {
            let mut atlas = super::super::Skin::builtin(model).unwrap().rgba().unwrap();
            assert!(has_eyes(&atlas));
            let draw = |yaw, blink| {
                render(
                    &atlas,
                    model,
                    None,
                    Pose {
                        yaw,
                        blink,
                        ..Pose::default()
                    },
                )
            };
            assert_ne!(draw(0., 0.), draw(0., 1.));
            assert_eq!(draw(PI, 0.), draw(PI, 1.));
            atlas.put_pixel(42, 12, Rgba([0, 0, 0, 255]));
            assert!(!has_eyes(&atlas));
        }

        assert!(!has_eyes(&RgbaImage::new(64, 32)));
    }

    #[test]
    fn shaded_eyes_blink_below_bangs_but_not_through_accessories() {
        let mut atlas = RgbaImage::new(64, 64);
        for (outer, inner) in [(9, 10), (14, 13)] {
            atlas.put_pixel(outer + 32, 12, Rgba([20, 20, 20, 255]));
            atlas.put_pixel(outer, 13, Rgba([92, 84, 90, 255]));
            atlas.put_pixel(inner, 13, Rgba([35, 33, 31, 255]));
            atlas.put_pixel(outer, 14, Rgba([220, 213, 212, 255]));
            atlas.put_pixel(inner, 14, Rgba([110, 102, 104, 255]));
            atlas.put_pixel(outer, 15, Rgba([233, 201, 188, 255]));
            atlas.put_pixel(inner, 15, Rgba([245, 221, 209, 255]));
        }

        assert_eq!(eye_rows(&atlas), Some((13, 14)));
        let draw = |blink| {
            render(
                &atlas,
                Model::Slim,
                None,
                Pose {
                    blink,
                    ..Pose::default()
                },
            )
        };
        assert_ne!(draw(0.), draw(1.));

        atlas.put_pixel(42, 13, Rgba([0, 0, 0, 255]));
        assert!(!has_eyes(&atlas));
        atlas.put_pixel(42, 13, Rgba([0; 4]));
        atlas.put_pixel(13, 14, Rgba([255; 4]));
        assert!(!has_eyes(&atlas));
    }

    #[test]
    fn both_models_fit_the_default_view() {
        let (yaw, pitch) = super::super::player::DEFAULT_VIEW;
        for model in [Model::Slim, Model::Classic] {
            let atlas = super::super::Skin::builtin(model).unwrap().rgba().unwrap();
            let frame = render(
                &atlas,
                model,
                None,
                Pose {
                    yaw,
                    pitch,
                    ..Pose::default()
                },
            );
            assert!(frame.pixels().filter(|p| p[3] != 0).count() > 12000);
            assert!(
                frame
                    .enumerate_pixels()
                    .all(|(x, y, p)| p[3] == 0 || (x > 0 && y > 0 && x < 383 && y < 383))
            );
            assert!(frame != render(&atlas, model, None, pose(PI)));
        }
    }

    #[test]
    fn cape_displays_outward_face_behind_torso() {
        let atlas = RgbaImage::new(64, 64);
        let mut cape = RgbaImage::new(64, 32);

        for y in 1..17 {
            for x in 1..11 {
                cape.put_pixel(x, y, Rgba([255, 0, 0, 255]));
            }
        }

        let draw = |angle| render(&atlas, Model::Classic, Some(&cape), pose(angle));
        assert_eq!(draw(0.).get_pixel(192, 192)[2], 0);
        let rear = draw(PI);
        assert!(rear.get_pixel(192, 192)[2] > 200);
    }
}
