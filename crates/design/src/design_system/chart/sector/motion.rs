// Copyright 2026, mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// Adapted from ChartModel.kt and MochiSectorChart.kt. A retarget starts at the visible values.
use super::*;
use crate::design_system::Spring;

#[derive(Clone, Default)]
pub(super) struct Snapshot {
    pub labels: Vec<SharedString>,
    pub values: Vec<f64>,
    pub colors: Vec<Hsla>,
}

pub(super) struct Layer {
    pub sectors: Vec<Slice>,
    pub colors: Vec<Hsla>,
    pub reveal: f32,
    pub opacity: f32,
    pub pulls: Vec<f32>,
    pub dim: f32,
}

impl Layer {
    pub fn paint(&self, ring: Ring, window: &mut Window) {
        if self.opacity <= 0.003 || self.reveal <= 0.001 {
            return;
        }
        for &slice in &self.sectors {
            let pull = self.pulls.get(slice.index).copied().unwrap_or_default();
            let alpha = self.opacity * (1. - self.dim * (1. - pull));
            if alpha <= 0.003 {
                continue;
            }
            if let Some(path) = ring.path(slice, self.reveal, self.sectors.len() == 1, pull)
                && let Ok(path) = path.build()
            {
                window.paint_path(path, self.colors[slice.index].opacity(alpha));
            }
        }
    }
}

pub(super) struct Transition {
    pub target: Snapshot,
    from: Vec<f64>,
    progress: Spring,
    reveal: Spring,
    ratio: Spring,
    outgoing: Option<Layer>,
    pulls: Vec<Spring>,
    dim: Spring,
}

impl Transition {
    pub fn new(now: Instant, ratio: f32) -> Self {
        Self {
            target: Snapshot::default(),
            from: Vec::new(),
            progress: Spring::rest(1., now),
            reveal: Spring::rest(0., now),
            ratio: Spring::rest(ratio, now),
            outgoing: None,
            pulls: Vec::new(),
            dim: Spring::rest(0., now),
        }
    }

    fn values(&self, now: Instant) -> Vec<f64> {
        let t = f64::from(self.progress.position(now).clamp(0., 1.));
        self.from
            .iter()
            .zip(&self.target.values)
            .map(|(&a, &b)| if t >= 1. { b } else { a + (b - a) * t })
            .collect()
    }

    fn current(&self, now: Instant) -> Layer {
        Layer {
            sectors: slices(&self.values(now)),
            colors: self.target.colors.clone(),
            reveal: self.reveal.position(now).clamp(0., 1.),
            opacity: 1.,
            pulls: self
                .pulls
                .iter()
                .map(|s| s.position(now).clamp(0., 1.))
                .collect(),
            dim: self.dim.position(now).clamp(0., 1.),
        }
    }

    pub fn update(&mut self, next: Snapshot, ratio: f32, now: Instant, animate: bool) {
        // Interpolating all values from zero would show their final ratios immediately.
        // Use the same angular reveal as a category change when a ring first gains data.
        let has_values = |data: &Snapshot| data.values.iter().any(|&v| v > 0.);
        let changed =
            self.target.labels != next.labels || has_values(&self.target) != has_values(&next);
        if !animate {
            self.outgoing = None;
            self.progress = Spring::rest(1., now);
            self.reveal = Spring::rest(1., now);
            self.ratio = Spring::rest(ratio, now);
            self.from = next.values.clone();
        } else {
            self.ratio = self.ratio.aim(ratio, now, MOTION_PAGE);
            if changed {
                self.outgoing = (!self.target.values.is_empty()).then(|| self.current(now));
                self.from = next.values.clone();
                self.progress = Spring::rest(0., now).aim(1., now, MOTION_PAGE);
                self.reveal = self.progress;
            } else if self.target.values != next.values {
                self.from = self.values(now);
                self.progress = Spring::rest(0., now).aim(1., now, MOTION_PAGE);
            }
        }
        if changed {
            self.pulls = vec![Spring::rest(0., now); next.values.len()];
            self.dim = Spring::rest(0., now);
        }
        self.target = next;
    }

    pub fn frame(
        &mut self,
        now: Instant,
        selected: Option<usize>,
        dim_alpha: f32,
        animate: bool,
    ) -> (f32, Option<Layer>, Layer, bool) {
        let goal = if selected.is_some() {
            1. - dim_alpha
        } else {
            0.
        };
        let fade = if selected.is_some() {
            MOTION_FADE_IN
        } else {
            MOTION_FADE_OUT
        };
        let motion = if selected.is_some() {
            MOTION_FAST
        } else {
            MOTION_SETTLE
        };
        self.dim = if animate {
            self.dim.aim(goal, now, fade)
        } else {
            Spring::rest(goal, now)
        };
        let mut moving = self.dim.moving(now)
            || self.ratio.moving(now)
            || self.progress.moving(now)
            || self.reveal.moving(now);
        for (i, pull) in self.pulls.iter_mut().enumerate() {
            let goal = f32::from(selected == Some(i));
            *pull = if animate {
                pull.aim(goal, now, motion)
            } else {
                Spring::rest(goal, now)
            };
            moving |= pull.moving(now);
        }

        let fade = (1. - self.reveal.position(now) / 0.42).max(0.);
        if fade <= 0.003 {
            self.outgoing = None;
        }
        let old = self.outgoing.as_ref().map(|old| Layer {
            sectors: old.sectors.clone(),
            colors: old.colors.clone(),
            pulls: old.pulls.clone(),
            reveal: old.reveal,
            dim: old.dim,
            opacity: fade,
        });
        (self.ratio.position(now), old, self.current(now), moving)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot(key: &'static str, first: f64) -> Snapshot {
        Snapshot {
            labels: vec![key.into(), "B".into()],
            values: vec![first, 3.],
            colors: vec![Hsla::default(); 2],
        }
    }

    #[test]
    fn retarget_keeps_the_visible_values_and_reveal() {
        let now = Instant::now();
        let mut t = Transition::new(now, 0.618);
        t.update(snapshot("A", 1.), 0.618, now, true);
        let change = now + MOTION_PAGE / 5;
        let first = t.current(change);
        assert!(first.reveal > 0. && first.reveal < 1.);
        t.update(snapshot("A", 6.), 0.618, change, true);
        assert_eq!(t.current(change).reveal, first.reveal);
        let interrupt = change + MOTION_PAGE / 5;
        let value = t.values(interrupt)[0];
        assert!(value > 1. && value < 6.);
        t.update(snapshot("A", 8.), 0.618, interrupt, true);
        assert_eq!(t.values(interrupt)[0], value);
        t.update(snapshot("C", 1.), 0.618, interrupt, true);
        let (_, old, next, moving) = t.frame(interrupt, None, 0.3, true);
        assert!(old.is_some() && moving);
        assert_eq!(next.reveal, 0.);
    }

    #[test]
    fn empty_ring_gains_data_without_a_full_circle_flash() {
        let now = Instant::now();
        let mut t = Transition::new(now, 0.618);
        let mut empty = snapshot("A", 0.);
        empty.values.fill(0.);
        t.update(empty, 0.618, now, false);
        t.update(snapshot("A", 1.), 0.618, now, true);
        assert_eq!(t.current(now).reveal, 0.);
        assert_eq!(t.current(now + MOTION_PAGE).reveal, 1.);
    }

    #[test]
    fn reduced_motion_and_release_settle_each_slice() {
        let now = Instant::now();
        let mut t = Transition::new(now, 0.618);
        t.update(snapshot("A", 1.), 0.618, now, false);
        let (_, _, frame, moving) = t.frame(now, Some(1), 0.3, false);
        assert!(!moving);
        assert_eq!(frame.reveal, 1.);
        assert_eq!(frame.pulls, [0., 1.]);
        assert_eq!(frame.dim, 0.7);
        t.frame(now, None, 0.3, true);
        let (_, _, end, moving) = t.frame(now + MOTION_SETTLE, None, 0.3, true);
        assert!(!moving);
        assert_eq!(end.pulls, [0., 0.]);
        assert_eq!(end.dim, 0.);
    }
}
