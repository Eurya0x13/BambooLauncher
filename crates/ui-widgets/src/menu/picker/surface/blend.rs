// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// MetaballShaders.kt, MOCHI_BODY_AGSL: smoothstep(-width, width, db - dp).

use super::{Surface, mix_color};
use gpui_kit::{Background, Hsla, Path, Pixels, Point, Window, linear_color_stop, linear_gradient};

#[derive(Clone, Copy)]
pub(super) struct Band {
    cut: f32,
    inset: f32,
    width: f32,
}

impl Band {
    pub(super) fn distance(self, outer: f32, chip: f32, tray: f32) -> f32 {
        // Near the neck the horizontal base gradient has the wrong color at
        // the rim. Carry the distance contours to the actual silhouette there.
        // On the plain edges the base alone handles antialiasing.
        let delta = chip - tray;
        let away = ((delta.abs() - self.width) / self.width).clamp(0., 1.);
        (outer + self.inset * away).max((delta - self.cut) * 0.5)
    }
}

fn levels(chip: Hsla, tray: Hsla) -> u8 {
    // Multiple translucent layers would darken a wallpaper. In that case the
    // continuous two-stop base remains the only paint operation.
    if chip == tray || chip.a < 1. || tray.a < 1. {
        return 0;
    }
    let a = chip.to_rgb();
    let b = tray.to_rgb();
    let contrast = (a.r - b.r)
        .abs()
        .max((a.g - b.g).abs())
        .max((a.b - b.b).abs());
    ((contrast * 255. / 2.).round() as u8).min(8)
}

impl Surface {
    fn width(&self, scale: f32) -> f32 {
        self.fuse.clamp(5. * scale, 10. * scale)
    }

    fn rim_ramp(&self, down: bool, scale: f32) -> (f32, f32) {
        let chip = self.chip.rect;
        let tray = self.tray.rect;
        let (start, end) = if down {
            (chip.bottom(), tray.top())
        } else {
            (tray.bottom(), chip.top())
        };
        let half = self.width(scale) * 0.5;
        let center = (start + end) * 0.5;
        // Beyond the chip, the curved shoulder extends past the tray's rim.
        // Keep the tray color underneath it until the chip contours take over.
        if tray.left() < chip.left() || tray.right() > chip.right() {
            if down {
                let last = (center + half).min(end - half);
                return (last - half, last);
            }
            let first = (center - half).max(start + half);
            return (first, first + half);
        }
        (center - half, center + half)
    }

    pub(super) fn fill(&self, chip: Hsla, tray: Hsla, scale: f32) -> Background {
        if chip == tray {
            return chip.into();
        }
        let down = self.chip.rect.center().y < self.tray.rect.center().y;
        let (from, to) = if down { (chip, tray) } else { (tray, chip) };
        let (first, last) = self.rim_ramp(down, scale);
        let stop = |y| (y - self.hull.rect.top()) / self.hull.rect.size.height;
        linear_gradient(
            180.,
            linear_color_stop(from, stop(first)),
            linear_color_stop(to, stop(last)),
        )
    }

    fn shade(&self, index: u8, count: u8, scale: f32, inset: f32) -> (Surface, f32) {
        let t = f32::from(index) / f32::from(count);
        let cut = (2. * t + 1. / f32::from(count) - 1.) * self.width(scale);
        let mut surface = *self;
        surface.band = Some(Band {
            cut,
            inset,
            width: self.width(scale),
        });
        (surface, t * t * (3. - 2. * t))
    }

    pub(super) fn paint(
        &self,
        path: Path,
        origin: Point<Pixels>,
        chip: Hsla,
        tray: Hsla,
        scale: f32,
        window: &mut Window,
    ) {
        window.paint_path(path, self.fill(chip, tray, scale));
        // GPUI paths support two linear stops. Follow the shader's equal-
        // distance contours around the chip to bend the ramp through the
        // shoulders of the neck, including when pulled sideways.
        let count = levels(chip, tray);
        let inset = 1. / window.scale_factor();
        for index in (0..count).rev() {
            let (surface, weight) = self.shade(index, count, scale, inset);
            let Some(path) = surface.path(origin) else {
                break;
            };
            window.paint_path(path, mix_color(chip, tray, weight));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::menu::picker::surface::Blob;
    use gpui_kit::{Bounds, point, rgb, size};

    fn held(up: bool) -> Surface {
        // 110% multiplayer selector: the 522px trigger and first row overlap
        // by two pixels. Mirror it vertically for the upward opening.
        let blob = |x, y: f32, w, h: f32, r| {
            let y = if up { -y - h } else { y };
            Blob::new(Bounds::new(point(x, y), size(w, h)), r)
        };
        Surface::new(
            blob(12., 13., 522., 42., 21.),
            blob(27., 53., 492., 230., 24.),
            28.,
        )
    }

    #[test]
    fn held_picker_blends_both_sides_and_bends_around_the_shoulder() {
        let chip = Hsla::from(rgb(0x333936));
        let tray = Hsla::from(rgb(0x262b29));
        let count = levels(chip, tray);
        assert!((6..=8).contains(&count));
        for up in [false, true] {
            let s = held(up);
            let sign = if up { -1. } else { 1. };
            let layers = (0..count)
                .map(|index| s.shade(index, count, 1.1, 1.))
                .collect::<Vec<_>>();
            for (band, _) in &layers {
                assert!(band.path(Point::default()).is_some());
            }
            let sample = |x, y| {
                let p = point(x, sign * y);
                layers
                    .iter()
                    .find(|(surface, _)| surface.distance(p) < 0.)
                    .map_or(1., |(_, weight)| *weight)
            };
            let mut previous = 0.;
            for y in 48..=60 {
                let weight = sample(150., y as f32 + 0.5);
                assert!((previous..=previous + 0.25).contains(&weight));
                previous = weight;
            }
            assert_eq!(previous, 1.);
            assert!(sample(30., 54.) < sample(150., 54.) - 0.2);
        }
    }

    #[test]
    fn exposed_tray_edges_keep_the_tray_color_even_on_a_sideways_pull() {
        for up in [false, true] {
            let mut s = held(up);
            for (x, width) in [(12., 126.), (40., 522.), (-40., 522.)] {
                s.chip.rect.origin.x = x;
                s.chip.rect.size.width = width;
                let (first, last) = s.rim_ramp(!up, 1.);
                assert!(first < last);
                if up {
                    assert!(first >= s.tray.rect.bottom() + s.width(1.) * 0.5);
                } else {
                    assert!(last <= s.tray.rect.top() - s.width(1.) * 0.5);
                }
            }
        }
    }

    #[test]
    fn curved_join_has_no_unpainted_strip_inside_the_rim() {
        let s = held(true);
        for density in [1., 1.25, 2.] {
            let (band, _) = s.shade(7, 8, 1., 1. / density);
            let band = band.band.unwrap();
            assert!(band.distance(-0.2, 1., 2.) < 0.);
            assert!(band.distance(0.2, 1., 2.) > 0.);
            assert!(band.distance(-0.2, 1., 40.) > 0.);
        }
    }

    #[test]
    fn equal_and_translucent_surfaces_never_stack_extra_layers() {
        let white = Hsla::from(rgb(0xffffff));
        let gray = Hsla::from(rgb(0xd8e6e0));
        assert_eq!(levels(gray, gray), 0);
        assert_eq!(levels(white.opacity(0.9), gray), 0);
        assert_eq!(levels(white, gray.opacity(0.7)), 0);
        assert_eq!(levels(white, gray), 8);
    }
}
