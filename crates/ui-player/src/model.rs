//! Orthographic player in skin texels. X points right, Y down, Z toward the viewer.
mod canvas;
#[cfg(test)]
mod pixels;
#[cfg(test)]
mod tests;

use super::skin::{Model, has_hat};
use canvas::{Canvas, Part, V};
use image::RgbaImage;
use std::f32::consts::PI;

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

        let hat = has_hat(atlas);
        let clear = [9, 10, 13, 14].into_iter().all(|x| {
            pixel(x, bottom + 1)[3] == 255
                && (top..=bottom)
                    .all(|y| pixel(x, y)[3] == 255 && (!hat || pixel(x + 32, y)[3] == 0))
        });
        return clear.then_some((top, bottom));
    }

    None
}

pub(super) fn has_eyes(atlas: &RgbaImage) -> bool {
    eye_rows(atlas).is_some()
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
    let mut canvas = Canvas::<SIZE>::new(pose.blink, V(pose.pitch, pose.yaw, 0.));
    let legacy = atlas.height() == 32;
    let hat = has_hat(atlas);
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
    canvas.composite_layers();
    canvas.find_edges();
    draw(&mut canvas);
    canvas.composite_layers();
    canvas.resolve_edges();

    canvas.pixels
}
