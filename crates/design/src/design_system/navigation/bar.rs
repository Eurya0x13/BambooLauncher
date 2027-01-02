// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// MochiTabBar.kt / drawTabIndicator and MetaballShaders.kt. GPUI traces the zero
// contour of the two fused shapes instead of running the shader over a full layer.
// The drop and head share the cross axis of the vertical sidebar.

use super::super::tokens::{METRIC_TAB_FUSE_RADIUS, RADIUS_CONTROL, ui_length};
use super::MarkerFrame;
use gpui_kit::{
    Bounds, Hsla, IntoElement, PathBuilder, Pixels, Styled as _, Window, canvas, point, px, size,
};

#[derive(Clone, Copy)]
struct Blob {
    center: f32,
    half: f32,
    cross: f32,
    radius: f32,
}

impl Blob {
    fn distance(self, x: f32, y: f32) -> f32 {
        let a = (x - self.center).abs() - self.half + self.radius;
        let b = y.abs() - self.cross + self.radius;
        if a.min(b) <= 0. {
            return a.max(b) - self.radius;
        }
        // Same superellipse as the launcher's G2 controls.
        const N: f32 = 2.713_208_7;
        (a.powf(N) + b.powf(N)).powf(1. / N) - self.radius
    }
}

fn smoothstep(low: f32, high: f32, x: f32) -> f32 {
    let t = ((x - low) / (high - low)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

struct Liquid {
    head: Blob,
    drop: Blob,
    fuse: f32,
}

impl Liquid {
    fn new(head: Blob, step: f32, offset: f32, radius: f32) -> Self {
        let distance = offset.abs();
        let k = 0.66 - 0.21 * smoothstep(0.3, 1.4, distance);
        let drop = Blob {
            center: head.center + step * offset,
            half: step * k * 0.5,
            cross: head.cross * k,
            radius: head.radius * k,
        };
        let gap = ((head.center - drop.center).abs() - head.half - drop.half).max(0.);
        let proximity = 1. - smoothstep(0., step * 1.1, gap);
        let fuse = radius * proximity * smoothstep(0.03, 0.2, distance);
        Self {
            head,
            drop,
            fuse: fuse.min((head.cross - drop.cross) * 0.95),
        }
    }

    fn distance(&self, x: f32, y: f32) -> f32 {
        let a = self.head.distance(x, y);
        let b = self.drop.distance(x, y);
        if self.fuse <= 0. {
            return a.min(b);
        }
        let h = (self.fuse - (a - b).abs()).max(0.) / self.fuse;
        a.min(b) - h * h * self.fuse * 0.25
    }

    fn contour(&self) -> [f32; 2] {
        [
            (self.head.center - self.head.half).min(self.drop.center - self.drop.half),
            (self.head.center + self.head.half).max(self.drop.center + self.drop.half),
        ]
    }

    fn extent(&self, x: f32) -> f32 {
        if (x - self.head.center).abs() <= self.head.half - self.head.radius {
            return self.head.cross;
        }
        let (mut low, mut high) = (0., self.head.cross);
        for _ in 0..10 {
            let middle = (low + high) * 0.5;
            if self.distance(x, middle) <= 0. {
                low = middle;
            } else {
                high = middle;
            }
        }
        low
    }
}

impl MarkerFrame {
    /// Sidebar coordinates are already scaled.
    pub fn sidebar_bar(&self, fill: Hsla) -> impl IntoElement + use<> {
        let frame = *self;
        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| frame.paint_bar(bounds, fill, window),
        )
        .size_full()
    }

    fn paint_bar(self, rect: Bounds<Pixels>, color: Hsla, window: &mut Window) {
        let cross = rect.size.width;
        let step = self.width;
        if step <= 0. || cross <= Pixels::ZERO {
            return;
        }

        let half = step * (1. + self.stretch) * self.lift * 0.5;
        let lift = 1. + (self.lift - 1.) * 0.35;
        let across = f32::from(cross) * 0.5 * lift / (1. + self.stretch * 0.6);
        let center = self.left + step * 0.5;
        let at = |x: f32, y: f32| point(rect.center().x + px(y), rect.top() + px(x));
        let body = size(px(across * 2.), px(half * 2.));
        let head = Bounds::new(at(center - half, -across), body);
        if self.droplet.abs() <= 0.03 {
            self.curve.paint(head, color, window);
            return;
        }

        let radius = f32::from(RADIUS_CONTROL) * (f32::from(window.rem_size()) / 16.).max(1.);
        let profile = Liquid::new(
            Blob {
                center,
                half,
                cross: across,
                radius: radius.min(half).min(across),
            },
            step,
            self.droplet,
            f32::from(ui_length(METRIC_TAB_FUSE_RADIUS).to_pixels(window.rem_size())),
        );
        let [left, right] = profile.contour();
        // Cluster samples near the ends, where the curve turns most quickly.
        let mut path = PathBuilder::fill();
        let outline: [_; 49] = std::array::from_fn(|i| {
            let t = i as f32 / 48.;
            let x = left + (right - left) * t * t * (3. - 2. * t);
            (x, profile.extent(x))
        });
        path.move_to(at(left, -outline[0].1));
        for &(x, y) in &outline[1..] {
            path.line_to(at(x, -y));
        }
        for &(x, y) in outline.iter().rev() {
            path.line_to(at(x, y));
        }
        path.close();
        if let Ok(shape) = path.build() {
            window.paint_path(shape, color);
        } else {
            self.curve.paint(head, color, window);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_trailing_drop_blends_into_the_marker_without_bulging_at_the_seam() {
        let head = Blob {
            center: 0.,
            half: 44.,
            cross: 18.,
            radius: 16.,
        };
        let a = Liquid::new(head, 88., -0.25, 22.);
        let b = Liquid::new(head, 88., 0.25, 22.);
        assert!(a.contour()[0] < -head.half);
        assert!(a.extent(-head.half) > head.cross - head.radius);
        for x in -48..=48 {
            let y = a.extent(x as f32);
            assert_eq!(y, b.extent(-x as f32));
            assert!((0. ..=head.cross).contains(&y));
        }
    }
}
