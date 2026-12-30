// Copyright 2026, mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// PageControlGeometry.kt and MochiPageControl.kt, in logical units.
use crate::design_system::tokens::*;

#[derive(Clone, Copy)]
pub(super) struct Geometry {
    count: usize,
    position: f32,
    start: f32,
    middle: f32,
}

pub(super) struct Dot {
    pub dx: f32,
    pub width: f32,
    pub height: f32,
    pub amount: f32,
}

pub(super) fn index_at(dx: f32, position: f32, count: usize) -> usize {
    let g = Geometry::new(position, count);
    let offset = dx / f32::from(METRIC_PAGE_PITCH);
    let index = (g.start + (offset + g.middle) + 0.5).floor();
    (index as usize).min(count.saturating_sub(1))
}

impl Geometry {
    pub fn new(position: f32, count: usize) -> Self {
        let position = position.max(0.).min(count.saturating_sub(1) as f32);
        let visible = count.min(PAGE_VISIBLE_DOTS);
        let middle = visible.saturating_sub(1) as f32 * 0.5;
        Self {
            count,
            position,
            start: (position - middle).clamp(0., (count - visible) as f32),
            middle,
        }
    }

    fn scale(self, i: usize, relative: f32) -> f32 {
        if self.count <= PAGE_VISIBLE_DOTS {
            return 1.;
        }
        let right = 2. * self.middle - relative;
        let edge = relative.min(right);
        let end = (i == 0 && relative <= 0.5) || (i == self.count - 1 && right <= 0.5);
        if edge >= 1. || (edge >= 0. && end) {
            1.
        } else if edge >= 0. {
            PAGE_EDGE_SCALE + (1. - PAGE_EDGE_SCALE) * edge
        } else {
            PAGE_EDGE_SCALE * (1. + edge).max(0.)
        }
    }

    pub fn dots(self, rtl: bool) -> impl Iterator<Item = Dot> {
        let first = (self.start as usize).saturating_sub(1);
        let last = self.count.min(first.saturating_add(PAGE_VISIBLE_DOTS + 2));
        let pitch = f32::from(METRIC_PAGE_PITCH) * if rtl { -1. } else { 1. };
        (first..last).filter_map(move |index| {
            let relative = index as f32 - self.start;
            let scale = self.scale(index, relative);
            let amount = (1. - (index as f32 - self.position).abs()).clamp(0., 1.);
            let dot = f32::from(METRIC_PAGE_DOT);
            let extra = f32::from(METRIC_PAGE_ACTIVE) - dot;
            (scale > 0.).then_some(Dot {
                dx: (relative - self.middle) * pitch,
                width: (dot + extra * amount) * scale,
                height: dot * scale,
                amount,
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_control_transfers_width_and_tint_without_moving_short_rows() {
        let dots: Vec<_> = Geometry::new(1.25, 4).dots(false).collect();
        assert_eq!(dots.len(), 4);
        assert_eq!(dots[1].amount, 0.75);
        assert_eq!(dots[2].amount, 0.25);
        assert_eq!(
            dots[1].width + dots[2].width,
            f32::from(METRIC_PAGE_ACTIVE + METRIC_PAGE_DOT)
        );
        assert_eq!(dots[1].dx, -dots[2].dx);
        assert_eq!(index_at(0., 1.25, 4), 2);
    }

    #[test]
    fn page_control_scales_only_virtual_edges_and_mirrors_the_moving_window() {
        let dot = f32::from(METRIC_PAGE_DOT);
        let first = Geometry::new(0., 13);
        assert_eq!(first.dots(false).next().unwrap().height, dot);
        assert_eq!(
            first.dots(false).last().unwrap().height,
            PAGE_EDGE_SCALE * dot
        );
        let middle = Geometry::new(5.5, 13);
        let dots: Vec<_> = middle.dots(false).collect();
        assert_eq!(dots.len(), PAGE_VISIBLE_DOTS + 1);
        assert_eq!(dots[0].height, PAGE_EDGE_SCALE * dot * 0.5);
        for (i, (ltr, rtl)) in dots.iter().zip(middle.dots(true)).enumerate() {
            assert_eq!(ltr.dx, -rtl.dx);
            assert_eq!(index_at(-rtl.dx, 5.5, 13), 2 + i);
        }
        let last = Geometry::new(12., 13);
        assert_eq!(last.dots(false).last().unwrap().height, dot);
    }

    #[test]
    fn page_control_clamps_stale_positions_and_bounds_large_lists() {
        assert_eq!(Geometry::new(f32::NAN, 0).dots(false).count(), 0);
        assert_eq!(index_at(500., 1., 0), 0);
        assert_eq!(index_at(-500., 0., 3), 0);
        assert_eq!(index_at(500., 0., 3), 2);
        assert_eq!(Geometry::new(21., 1).dots(false).next().unwrap().amount, 1.);
        assert_eq!(
            Geometry::new(500_000., 1_000_000).dots(false).count(),
            PAGE_VISIBLE_DOTS
        );
    }
}
