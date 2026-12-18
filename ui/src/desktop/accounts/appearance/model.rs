//! Orthographic player in skin texels. X points right, Y down, Z toward the viewer.
use super::skin::Model;
use image::RgbaImage;
use std::f32::consts::PI;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Action {
    Idle,
    Walk,
    Run,
    Wave,
    Jump,
    Sneak,
}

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

// Blend joint parameters before evaluating pivots so attachments stay connected.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Motion {
    stride: f32,
    jump: f32,
    bend: f32,
    wave: f32,
    breathe: f32,
    flutter: f32,
}

impl Motion {
    pub(super) fn sample(action: Action, t: f32) -> Self {
        use Action::*;
        let phase = t * if action == Run { 10. } else { 5. };
        let stride = phase.sin()
            * match action {
                Walk => 0.56,
                Run => 1.0,
                _ => 0.,
            };
        let jump = if action == Jump {
            let p = (t % 1.5).min(1.);
            4. * p * (1. - p)
        } else {
            0.
        };
        let bend: f32 = if action == Sneak {
            0.56 + 0.035 * (t * 2.).sin()
        } else {
            0.
        };

        let wave = if action == Wave {
            2.36 + 0.28 * (t * 7.).sin()
        } else {
            0.
        };
        let breathe = (t * 2.).sin();
        // Keep the cape raised between strides, with a slight delay behind the legs.
        let flutter = match action {
            Walk => 0.38,
            Run => 0.82,
            _ => 0.,
        } * (0.87 - 0.13 * (2. * phase - 0.7).cos());
        Self {
            stride,
            jump,
            bend,
            wave,
            breathe,
            flutter,
        }
    }

    pub(super) fn blend(self, to: Self, progress: f32) -> Self {
        if progress >= 1. {
            return to;
        }
        let t = progress * progress * (3. - 2. * progress);
        let mix = |a: f32, b: f32| a + (b - a) * t;
        Self {
            stride: mix(self.stride, to.stride),
            jump: mix(self.jump, to.jump),
            bend: mix(self.bend, to.bend),
            wave: mix(self.wave, to.wave),
            breathe: mix(self.breathe, to.breathe),
            flutter: mix(self.flutter, to.flutter),
        }
    }
}

pub(super) struct Pose {
    pub yaw: f32,
    pub pitch: f32,
    pub motion: Motion,
    pub gaze: (f32, f32),
}

const SIZE: usize = 384;
struct Canvas {
    pixels: RgbaImage,
    depth: Vec<f32>,
    camera: V,
}

impl Canvas {
    fn project(&self, p: V) -> V {
        // Orbit about the upright player before tilting the camera.
        let V(x, y, z) = p
            .rotate(V(0., self.camera.1, 0.))
            .rotate(V(self.camera.0, 0., 0.));
        V(192. + x * 9.5, 192. + y * 9.5, z)
    }

    // Invert the projected face basis once, then interpolate texture and depth.
    fn face(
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
            + 0.30 * det / (9.5 * 9.5 * (w * h) as f32).max(det)
            + 0.16 * (du.0 * dv.2 - du.2 * dv.0) / (9.5 * 9.5 * (w * h) as f32);
        for y in bounds(a.1, b.1, c.1, d.1) {
            let dy = y as f32 + 0.5 - a.1;
            for x in xs.clone() {
                let dx = x as f32 + 0.5 - a.0;
                let s = (dx * dv.1 - dy * dv.0) / det;
                let t = (dy * du.0 - dx * du.1) / det;
                if !(0.0..1.0).contains(&s) || !(0.0..1.0).contains(&t) {
                    continue;
                }
                let depth = &mut self.depth[y * SIZE + x];
                let z = a.2 + s * du.2 + t * dv.2;
                if z <= *depth {
                    continue;
                }
                let dx = (s * w as f32) as u32;
                let tx = if mirrored { w - 1 - dx } else { dx };
                let [r, g, b, alpha] = atlas.get_pixel(u + tx, v + (t * h as f32) as u32).0;
                if overlay && alpha == 0 {
                    continue;
                }
                *depth = z;
                let dst = &mut self.pixels.get_pixel_mut(x as u32, y as u32).0;
                // GPUI uploads BGRA. Base skin faces are always opaque.
                let opacity = if overlay { alpha as f32 / 255. } else { 1. };
                for (out, channel) in dst[..3].iter_mut().zip([b, g, r]) {
                    *out = (channel as f32 * light * opacity + *out as f32 * (1. - opacity)) as u8;
                }
                dst[3] = (255. * opacity + dst[3] as f32 * (1. - opacity)) as u8;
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
            self.face(atlas, face, uv, outer, part.mirror);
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
    let mut canvas = Canvas {
        pixels: RgbaImage::new(SIZE as u32, SIZE as u32),
        depth: vec![f32::NEG_INFINITY; SIZE * SIZE],
        camera: V(pose.pitch, pose.yaw, 0.),
    };
    let legacy = atlas.height() == 32;
    let hat = !legacy || (0..32).any(|y| (32..64).any(|x| atlas.get_pixel(x, y)[3] < 128));
    let arm = if model == Model::Slim { 3 } else { 4 };
    let Motion {
        stride,
        jump,
        bend,
        wave,
        breathe,
        flutter,
    } = pose.motion;
    let hip = V(
        0.,
        4. + 12. * (1. - (bend * 0.25).cos()) - jump * 2.4 + 2. * stride.sin().abs(),
        -bend * 3.,
    );
    let torso = V(-bend, 0., 0.);
    let neck = hip + V(0., -12., 0.).rotate(torso);
    let mut parts = Vec::with_capacity(6);
    parts.extend([
        Part {
            size: [8, 8, 8],
            uv: (0, 0),
            outer: hat.then_some((32, 0)),
            pivot: neck,
            offset: V(0., -4., 0.),
            rotation: V(pose.gaze.1 + 0.025 * breathe, pose.gaze.0, 0.),
            mirror: false,
        },
        Part {
            size: [8, 12, 4],
            uv: (16, 16),
            outer: (!legacy).then_some((16, 32)),
            pivot: hip,
            offset: V(0., -6., 0.),
            rotation: torso,
            mirror: false,
        },
    ]);
    for side in [-1., 1.] {
        let left = side > 0.;
        let mirror = left && legacy;

        let shoulder = neck + V(side * (4. + arm as f32 / 2.), 2., 0.).rotate(torso);
        parts.push(Part {
            size: [arm, 12, 4],
            uv: if left && !legacy { (32, 48) } else { (40, 16) },
            outer: (!legacy).then_some(if left { (48, 48) } else { (40, 32) }),
            pivot: shoulder,
            offset: V(0., 4., 0.),
            rotation: V(
                -side * stride + 0.035 * breathe - bend * 0.6,
                0.,
                -side * (0.09 + 0.035 * breathe + jump * 1.1) + if left { 0. } else { wave },
            ),
            mirror,
        });
        parts.push(Part {
            size: [4, 12, 4],
            uv: if left && !legacy { (16, 48) } else { (0, 16) },
            outer: (!legacy).then_some(if left { (0, 48) } else { (0, 32) }),
            pivot: hip + V(side * 2., 0., 0.),
            offset: V(0., 6., 0.),
            rotation: V(side * (stride + jump * 0.4) + bend * 0.25, 0., 0.),
            mirror,
        });
    }
    for outer in [false, true] {
        for part in &parts {
            canvas.draw(part, atlas, outer);
        }
    }
    if let Some(cape) = cape {
        let tilt = 0.16 + flutter + 0.045 * breathe + bend + jump * 0.6;
        canvas.draw(
            &Part {
                size: [10, 16, 1],
                uv: (0, 0),
                outer: Some((0, 0)),
                pivot: neck + V(0., 0., -3.).rotate(torso),
                offset: V(0., 8., 0.),
                rotation: V(tilt, PI, 0.),
                mirror: false,
            },
            cape,
            true,
        );
    }
    canvas.pixels
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    fn pose(yaw: f32, action: Action) -> Pose {
        Pose {
            yaw,
            pitch: 0.,
            motion: Motion::sample(action, 0.24),
            gaze: (0., 0.),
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
        let front = render(&atlas, Model::Classic, None, pose(0., Action::Idle));
        let back = render(&atlas, Model::Classic, None, pose(PI, Action::Idle));
        let [b, g, r, a] = front.get_pixel(192, 78).0;
        assert!(g > 100 && r > 100 && b == 0 && a == 255);
        let [b, g, r, a] = back.get_pixel(192, 78).0;
        assert!(b > 220 && g == 0 && r == 0 && a == 255);
    }

    #[test]
    fn legacy_arms_are_mirrored() {
        let mut atlas = RgbaImage::new(64, 32);
        for y in 20..32 {
            for x in 44..48 {
                atlas.put_pixel(x, y, Rgba([50 * (x - 43) as u8, 0, 0, 255]));
            }
        }
        let front = render(&atlas, Model::Classic, None, pose(0., Action::Idle));
        assert_ne!(front.get_pixel(120, 165), front.get_pixel(145, 165));
        for x in 120..146 {
            assert_eq!(front.get_pixel(x, 165), front.get_pixel(383 - x, 165));
        }
    }

    #[test]
    fn both_models_support_all_actions() {
        for model in [Model::Slim, Model::Classic] {
            let atlas = super::super::Skin::builtin(model).unwrap().rgba().unwrap();
            let idle = render(&atlas, model, None, pose(-0.48, Action::Idle));
            for action in [
                Action::Walk,
                Action::Run,
                Action::Wave,
                Action::Jump,
                Action::Sneak,
            ] {
                let frame = render(&atlas, model, None, pose(-0.48, action));
                assert!(frame != idle);
                assert!(frame.pixels().filter(|p| p[3] != 0).count() > 12000);
                assert!(frame.rows().next().unwrap().all(|p| p[3] == 0));
            }
        }
    }

    #[test]
    fn interrupted_motion_starts_from_the_visible_pose() {
        let idle = Motion::sample(Action::Idle, 0.);
        let wave = Motion::sample(Action::Wave, 0.2);
        let partial = idle.blend(wave, 0.5);
        assert!(partial.wave > 0. && partial.wave < wave.wave);
        let run = Motion::sample(Action::Run, 0.1);
        assert_eq!(partial.blend(run, 0.), partial);
        assert_eq!(partial.blend(run, 1.), run);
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
        let draw = |angle, action| render(&atlas, Model::Classic, Some(&cape), pose(angle, action));
        assert_eq!(draw(0., Action::Idle).get_pixel(192, 192)[2], 0);
        let rear = draw(PI, Action::Idle);
        assert!(rear.get_pixel(192, 192)[2] > 200);
        let red = |frame: &RgbaImage| frame.pixels().filter(|p| p[2] > 100).count();
        assert!(red(&draw(PI, Action::Run)) < red(&rear));
    }
}
