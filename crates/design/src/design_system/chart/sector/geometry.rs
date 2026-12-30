// Copyright 2026, mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// Adapted from MochiSectorChart.kt for GPUI's clockwise screen coordinates and SVG arcs.
use super::*;
use std::f32::consts::{FRAC_PI_2, PI, TAU};

const ANGLE_EPS: f32 = 1e-4;

pub(super) fn value(v: f64) -> f64 {
    if v.is_finite() && v > 1e-4 { v } else { 0. }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Slice {
    pub index: usize,
    pub start: f32,
    pub sweep: f32,
}

pub(super) fn slices(values: &[f64]) -> Vec<Slice> {
    // Normalize before summing to avoid overflow even for large byte totals.
    let peak = values.iter().copied().map(value).fold(0., f64::max);
    if peak == 0. {
        return Vec::new();
    }
    let sum: f64 = values.iter().map(|&v| value(v) / peak).sum();
    let mut cursor = 0.;
    let mut total = 0.;
    let mut sectors = Vec::with_capacity(values.len());
    for (index, &v) in values.iter().enumerate() {
        if value(v) == 0. {
            continue;
        }
        total += value(v) / peak;
        let end = (total / sum) as f32 * TAU;
        sectors.push(Slice {
            index,
            start: cursor,
            sweep: end - cursor,
        });
        cursor = end;
    }
    sectors
}

#[derive(Clone, Copy)]
pub(super) struct Ring {
    center: Point<Pixels>,
    outer: f32,
    inner: f32,
    scale: f32,
}

impl Ring {
    pub fn new(bounds: Bounds<Pixels>, scale: f32, ratio: f32) -> Self {
        let size = bounds.size.width.min(bounds.size.height);
        let outer = (f32::from(size) * 0.5 - logical::SPACE_S2 * scale).max(0.);
        Self {
            center: bounds.center(),
            outer,
            inner: outer * ratio,
            scale,
        }
    }

    pub fn center_size(self) -> Pixels {
        if self.inner > 8. {
            px((self.inner - logical::SPACE_COMPACT * self.scale).max(0.) * 2.)
        } else {
            px(self.outer * 1.4)
        }
    }

    pub fn midpoint(self, slice: Slice) -> Point<Pixels> {
        at(
            self.center,
            (self.inner + self.outer) * 0.5,
            slice.start + slice.sweep * 0.5 - FRAC_PI_2,
        )
    }

    pub fn hit(self, pos: Point<Pixels>, slices: &[Slice]) -> Option<usize> {
        if self.outer <= 1. {
            return None;
        }
        let d = pos - self.center;
        let (dx, dy) = (f32::from(d.x), f32::from(d.y));
        let slop = logical::SPACE_S5 * self.scale;
        let min = if self.inner > slop {
            self.inner * 0.55
        } else {
            0.
        };
        if !(min..=self.outer + slop * 1.5).contains(&dx.hypot(dy)) {
            return None;
        }
        let angle = (dy.atan2(dx) + FRAC_PI_2).rem_euclid(TAU);
        slices
            .iter()
            .find(|s| s.sweep > ANGLE_EPS && angle >= s.start && angle <= s.start + s.sweep)
            .map(|s| s.index)
    }

    pub fn path(self, slice: Slice, reveal: f32, single: bool, pull: f32) -> Option<PathBuilder> {
        let sweep = slice.sweep.min(TAU * reveal.clamp(0., 1.) - slice.start);
        if sweep <= ANGLE_EPS || self.outer <= 1. {
            return None;
        }
        let a = slice.start - FRAC_PI_2;
        let corner = f32::from(METRIC_CHART_CORNER) * self.scale;
        let inset = f32::from(METRIC_CHART_INSET) * self.scale;
        let center = at(self.center, corner * pull, a + sweep * 0.5);
        let outer = self.outer + inset * pull;
        let inner = self.inner;
        let mut path = PathBuilder::fill();
        if single && sweep >= TAU - 1e-3 {
            arc(&mut path, center, outer, a, TAU, true);
            path.close();
            if inner > 0.5 {
                arc(&mut path, center, inner, a, -TAU, true);
                path.close();
            }
            return Some(path);
        }

        let sweep = sweep.min(TAU - 1e-3);
        let b = a + sweep;
        let half = sweep * 0.5;
        let sin = half.min(FRAC_PI_2).sin();
        let gap = inset.min(outer * sin * 0.45);
        let limit = corner.min((outer * sin - gap) / (1. + sin));
        if inner > 0.5 && gap < inner * sin - 0.25 {
            let thickness = outer - inner;
            if thickness <= 0.5 {
                return None;
            }
            let mut co = limit.min(thickness * 0.48);
            let max_inner = if half >= FRAC_PI_2 {
                inner - gap - 0.2
            } else {
                (inner * sin - gap) / (1. - sin).max(1e-3)
            };
            let mut ci = corner.min(max_inner).min(thickness * 0.48).max(0.);
            // A thin ring may have overlapping tangent points on the radial edge.
            let tangent = |r: f32, c: f32| r * r - (gap + c).powi(2);
            if tangent(outer - co, co) < tangent(inner + ci, ci) {
                co = co.min(ci).min(thickness * 0.45);
                ci = co;
            }
            rim(&mut path, center, outer, a, b, gap, co);
            let radius = inner + ci;
            let delta = ((gap + ci) / radius).clamp(0., 1.).asin();
            let (start, end) = (a + delta, b - delta);
            if ci > 0.1 {
                arc(
                    &mut path,
                    at(center, radius, end),
                    ci,
                    b + FRAC_PI_2,
                    FRAC_PI_2 - delta,
                    false,
                );
            }
            arc(&mut path, center, inner, end, (start - end).min(0.), false);
            if ci > 0.1 {
                arc(
                    &mut path,
                    at(center, radius, start),
                    ci,
                    start + PI,
                    FRAC_PI_2 - delta,
                    false,
                );
            }
        } else {
            // A tiny wedge has no space for an inner arc. Round its tip instead.
            let narrow = half < FRAC_PI_2 - 0.02;
            let apex = if narrow { gap / sin.max(1e-3) } else { gap };
            if apex >= outer - 0.5 {
                return None;
            }
            let co = limit.min((outer - apex) * 0.35);
            rim(&mut path, center, outer, a, b, gap, co);
            if narrow {
                let tangent = ((outer - co).powi(2) - (gap + co).powi(2)).max(0.).sqrt();
                let tip = corner.min((tangent * half.tan() - gap).max(0.) * 0.75);
                let mid = (a + b) * 0.5;
                if tip > 0.2 {
                    let pivot = at(center, (gap + tip) / sin.max(1e-3), mid);
                    arc(&mut path, pivot, tip, b + FRAC_PI_2, PI - sweep, false);
                } else {
                    path.line_to(at(center, apex.min(outer - co), mid));
                }
            } else {
                path.line_to(at(center, gap, b - FRAC_PI_2));
                path.line_to(at(center, gap, a + FRAC_PI_2));
            }
        }
        path.close();
        Some(path)
    }
}

fn at(center: Point<Pixels>, radius: f32, angle: f32) -> Point<Pixels> {
    let (sin, cos) = angle.sin_cos();
    center + point(px(radius * cos), px(radius * sin))
}

fn rim(
    path: &mut PathBuilder,
    center: Point<Pixels>,
    outer: f32,
    a: f32,
    b: f32,
    gap: f32,
    corner: f32,
) {
    let radius = outer - corner;
    let delta = ((gap + corner) / radius).clamp(0., 1.).asin();
    let (start, end) = (a + delta, b - delta);
    if corner > 0.1 {
        arc(
            path,
            at(center, radius, start),
            corner,
            a - FRAC_PI_2,
            FRAC_PI_2 + delta,
            true,
        );
    }
    arc(
        path,
        center,
        outer,
        start,
        (end - start).max(0.),
        corner <= 0.1,
    );
    if corner > 0.1 {
        arc(
            path,
            at(center, radius, end),
            corner,
            end,
            FRAC_PI_2 + delta,
            false,
        );
    }
}

// SVG arcs need distinct endpoints. Split full turns into quarter circles.
fn arc(
    path: &mut PathBuilder,
    center: Point<Pixels>,
    radius: f32,
    start: f32,
    sweep: f32,
    first: bool,
) {
    let origin = at(center, radius, start);
    if first {
        path.move_to(origin);
    } else {
        path.line_to(origin);
    }
    let n = (sweep.abs() / FRAC_PI_2).ceil() as usize;
    for i in 1..=n {
        let end = if i == n && sweep.abs() == TAU {
            origin
        } else {
            at(center, radius, start + sweep * i as f32 / n as f32)
        };
        path.arc_to(
            point(px(radius), px(radius)),
            Pixels::ZERO,
            false,
            sweep > 0.,
            end,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ring(scale: f32, ratio: f32) -> Ring {
        let side = METRIC_CHART_HEIGHT * scale;
        Ring::new(
            Bounds::new(point(px(14.), px(29.)), size(side, side)),
            scale,
            ratio,
        )
    }

    #[test]
    fn finite_angles_and_original_indices_survive_sparse_and_extreme_data() {
        assert!(slices(&[]).is_empty());
        assert!(slices(&[0., -1., 1e-6, f64::NAN, f64::INFINITY]).is_empty());
        let items = slices(&[0., f64::MAX, 0., f64::MAX]);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].sweep, PI);
        assert_eq!(items[1].start + items[1].sweep, TAU);
        for scale in [0.88, 1., 1.5, 2.] {
            let geo = ring(scale, 0.618);
            assert_eq!(geo.hit(geo.center, &items), None);
            assert_eq!(
                geo.hit(at(geo.center, geo.outer, -FRAC_PI_2), &items),
                Some(1)
            );
            assert_eq!(geo.hit(at(geo.center, geo.outer, 0.), &items), Some(1));
            assert_eq!(geo.hit(at(geo.center, geo.outer, PI), &items), Some(3));
            assert_eq!(geo.hit(at(geo.center, geo.outer * 2., PI), &items), None);
            for &item in &items {
                assert_eq!(geo.hit(geo.midpoint(item), &items), Some(item.index));
            }
        }
    }

    #[test]
    fn full_annulus_wedges_and_narrow_arcs_all_build() {
        for ratio in [0., 0.618, 0.92] {
            let geo = ring(1., ratio);
            for data in [[1., 0., 0.], [1., 1., 2.], [0.01, 3., 100.]] {
                let segments = slices(&data);
                let single = segments.len() == 1;
                for &segment in &segments {
                    assert!(geo.path(segment, 0., single, 0.).is_none());
                    let Some(path) = geo.path(segment, 1., single, 1.) else {
                        assert!(segment.sweep <= ANGLE_EPS);
                        continue;
                    };
                    assert!(path.build().is_ok());
                }
            }
        }
    }

    #[test]
    fn reveal_only_paints_through_the_visible_angle() {
        let geo = ring(1., 0.618);
        let segments = slices(&[1., 1.]);
        assert!(geo.path(segments[0], 0.25, false, 0.).is_some());
        assert!(geo.path(segments[1], 0.5, false, 0.).is_none());
        assert!(geo.path(segments[1], 0.75, false, 0.).is_some());
    }
}
