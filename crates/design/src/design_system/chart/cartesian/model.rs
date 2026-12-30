// Copyright 2026, mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// Adapted from ChartModel.kt, ChartCartesian.kt and MochiLineChart.kt.
use super::*;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Scale {
    pub min: f64,
    pub max: f64,
    pub ticks: Vec<f64>,
}

impl Scale {
    fn new(mut lo: f64, mut hi: f64, zero: bool, count: usize) -> Self {
        if !lo.is_finite() || !hi.is_finite() || lo > hi {
            (lo, hi) = (0., 1.);
        }
        if zero {
            lo = lo.min(0.);
            hi = hi.max(0.);
        }
        if hi == lo {
            let pad = if hi == 0. {
                1.
            } else {
                (hi.abs() * 0.1).max(f64::MIN_POSITIVE)
            };
            if !zero {
                lo = (lo - pad).max(f64::MIN);
            }
            hi = (hi + pad).min(f64::MAX);
        }
        let raw = (hi - lo) / (count.clamp(2, 64) - 1) as f64;
        let base = 10f64.powf(raw.log10().floor());
        let distance = |step: f64| (raw / (base * step)).ln().abs();
        let step = base
            * [1., 2., 5., 10.]
                .into_iter()
                .min_by(|a, b| distance(*a).total_cmp(&distance(*b)))
                .unwrap();
        let first = (lo / step).floor();
        let span = (hi / step).ceil() - first;
        if !(1.0..=63.0).contains(&span)
            || !(first * step).is_finite()
            || !((first + span) * step).is_finite()
        {
            return Self {
                min: lo,
                max: hi,
                ticks: vec![lo, hi],
            };
        }
        let ticks: Vec<_> = (0..=span as usize)
            .map(|i| (first + i as f64) * step)
            .collect();
        Self {
            min: ticks[0],
            max: ticks[ticks.len() - 1],
            ticks,
        }
    }
}

#[derive(Clone, PartialEq)]
pub(super) struct Frame {
    pub labels: Vec<SharedString>,
    pub rows: Vec<Vec<f64>>,
    pub scale: Scale,
    pub stack: f32,
    pub area: f32,
    pub smooth: f32,
    pub dots: f32,
    pub reveal: f32,
    pub opacity: Vec<f32>,
    pub colors: Vec<Option<Hsla>>,
    pub point_colors: Vec<Vec<Option<Hsla>>>,
    pub outgoing: Option<Box<Frame>>,
}

impl Frame {
    pub fn new(chart: &Cartesian) -> Self {
        let labels: Vec<_> = chart
            .series
            .first()
            .into_iter()
            .flat_map(|s| &s.points)
            .map(|p| p.label.clone())
            .collect();
        let rows: Vec<Vec<_>> = chart
            .series
            .iter()
            .map(|s| {
                (0..labels.len())
                    .map(|i| {
                        s.points
                            .get(i)
                            .map(|p| p.value)
                            .filter(|v| v.is_finite())
                            .unwrap_or(0.)
                    })
                    .collect()
            })
            .collect();
        let stacked = chart.stacked && rows.len() > 1;
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        for i in 0..labels.len() {
            let mut ends = [0., 0.];
            for row in &rows {
                let value = row[i];
                if stacked {
                    let end = &mut ends[usize::from(value > 0.)];
                    *end += value;
                    lo = lo.min(*end);
                    hi = hi.max(*end);
                } else {
                    lo = lo.min(value);
                    hi = hi.max(value);
                }
            }
        }
        Self {
            labels,
            colors: chart.series.iter().map(|s| s.color).collect(),
            point_colors: chart
                .series
                .iter()
                .map(|s| s.points.iter().map(|p| p.color).collect())
                .collect(),
            outgoing: None,
            opacity: vec![1.; rows.len()],
            rows,
            scale: Scale::new(lo, hi, chart.zero || chart.bars, chart.ticks),
            stack: f32::from(stacked),
            area: f32::from(chart.area),
            smooth: f32::from(chart.smooth),
            dots: f32::from(chart.dots),
            reveal: 1.,
        }
    }

    fn entering(&self, bars: bool) -> Self {
        let mut start = self.clone();
        if bars {
            for row in &mut start.rows {
                row.fill(0.);
            }
        } else {
            start.reveal = 0.;
        }
        start
    }

    fn between(&self, next: &Self, p: f32, bars: bool) -> Self {
        if p >= 1. {
            return next.clone();
        }
        let mut result = next.clone();
        let lerp = |a: f64, b: f64| a * (1. - p as f64) + b * p as f64;
        result.scale.min = lerp(self.scale.min, next.scale.min);
        result.scale.max = lerp(self.scale.max, next.scale.max);
        result.stack = mix(self.stack, next.stack, p);
        result.smooth = mix(self.smooth, next.smooth, p);
        result.area = mix(self.area, next.area, p);
        result.dots = mix(self.dots, next.dots, p);
        result.reveal = mix(self.reveal, 1., p);
        for (s, row) in result.rows.iter_mut().enumerate() {
            let alpha = self.opacity.get(s).copied().unwrap_or(0.);
            result.opacity[s] = mix(alpha, 1., (p / 0.65).min(1.));
            for (i, value) in row.iter_mut().enumerate() {
                let initial = if bars { 0. } else { *value };
                *value = lerp(self.rows.get(s).map_or(initial, |old| old[i]), *value);
            }
        }
        result
    }
}

pub(super) struct Transition {
    start: Frame,
    target: Frame,
    clock: Spring,
    bars: bool,
    outgoing: Option<Frame>,
}

impl Transition {
    pub fn new(frame: Frame, bars: bool, now: Instant) -> Self {
        Self {
            start: frame.entering(bars),
            target: frame,
            clock: Spring::rest(0., now).aim(1., now, MOTION_SETTLE),
            bars,
            outgoing: None,
        }
    }

    fn sample(&self, now: Instant) -> Frame {
        self.start
            .between(&self.target, self.clock.position(now), self.bars)
    }

    pub fn advance(&mut self, next: Frame, now: Instant, animate: bool) -> (Frame, bool, bool) {
        let replaced = next.labels != self.target.labels;
        if self.target != next {
            let mut shown = self.sample(now);
            self.outgoing = if animate
                && !shown.labels.is_empty()
                && (replaced || shown.rows.len() > next.rows.len())
            {
                let mut old = shown.clone();
                if !replaced {
                    old.opacity[..next.rows.len()].fill(0.);
                }
                Some(old)
            } else {
                None
            };
            if replaced {
                shown = next.entering(self.bars);
            }
            self.start = shown;
            self.target = next;
            self.clock = Spring::rest(0., now).aim(1., now, MOTION_SETTLE);
        }
        if !animate {
            self.clock = Spring::rest(1., now);
        }
        let mut frame = self.sample(now);
        let alpha = 1. - self.clock.position(now) / 0.42;
        if alpha <= 0. {
            self.outgoing = None;
        } else if let Some(old) = &self.outgoing {
            let mut layer = old.clone();
            for opacity in &mut layer.opacity {
                *opacity *= alpha;
            }
            frame.outgoing = Some(Box::new(layer));
        }
        (frame, replaced, self.clock.moving(now))
    }
}

#[derive(Clone, Copy)]
pub(super) struct Plot {
    pub left: f32,
    pub right: f32,
    pub top: f32,
    pub bottom: f32,
    pub count: usize,
    pub rtl: bool,
}

impl Plot {
    pub fn band(self) -> f32 {
        (self.right - self.left) / self.count.max(1) as f32
    }

    pub fn x(self, i: usize) -> f32 {
        let d = (i as f32 + 0.5) * self.band();
        if self.rtl {
            self.right - d
        } else {
            self.left + d
        }
    }

    pub fn index(self, x: f32) -> Option<usize> {
        if self.count == 0 || self.band() <= 0. {
            return None;
        }
        let d = if self.rtl {
            self.right - x
        } else {
            x - self.left
        };
        Some(((d / self.band()).floor() as usize).min(self.count - 1))
    }

    pub fn y(self, scale: &Scale, value: f64) -> f32 {
        let span = scale.max - scale.min;
        let y = if span.is_finite() {
            (value - scale.min) / span
        } else {
            (value / 2. - scale.min / 2.) / (scale.max / 2. - scale.min / 2.)
        };
        mix(self.bottom, self.top, y.clamp(0., 1.) as f32)
    }

    pub fn stride(self, width: f32) -> usize {
        let need = (width / self.band()).ceil() as usize;
        [1, 2, 3, 4, 5, 7, 10, 14, 15, 20, 25, 30, 50, 100, 200, 500]
            .into_iter()
            .find(|&step| step >= need)
            .unwrap_or(need)
    }
}

// Equal-width categories allow slopes to be expressed per band, including in RTL.
pub(super) fn tangents(ys: &[f32]) -> Vec<f32> {
    let mut slopes = vec![0.; ys.len()];
    if ys.len() < 2 {
        return slopes;
    }
    let last = ys.len() - 1;
    let delta = |i: usize| ys[i + 1] - ys[i];
    slopes[0] = delta(0);
    slopes[last] = delta(last - 1);
    for i in 1..last {
        let (a, b) = (delta(i - 1), delta(i));
        if a * b > 0. {
            slopes[i] = (a + b) * 0.5;
        }
    }
    for i in 0..last {
        let norm = slopes[i].hypot(slopes[i + 1]);
        let limit = 3. * delta(i).abs();
        if norm > limit {
            slopes[i] *= limit / norm;
            slopes[i + 1] *= limit / norm;
        }
    }
    slopes
}
