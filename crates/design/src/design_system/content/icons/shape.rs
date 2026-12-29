// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// MochiMorphIcon.kt: normalize the SVG paths by arc length, match and align contours.
use super::*;
use gpui_kit::{AssetSource as _, Global, assets::AllAssets};
use std::{collections::VecDeque, rc::Rc};
use usvg::tiny_skia_path::{PathSegment, Point as XY};

pub(super) const N: usize = 96;

#[derive(Clone)]
pub(super) struct Contour {
    pub points: [XY; N],
    pub closed: bool,
    pub filled: bool,
    pub width: f32,
}

fn distance(a: XY, b: XY) -> f32 {
    (a.x - b.x).hypot(a.y - b.y)
}

pub(super) fn lerp(a: XY, b: XY, t: f32) -> XY {
    XY::from_xy(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t)
}

impl Contour {
    fn center(&self) -> XY {
        XY::from_xy(
            self.points.iter().map(|p| p.x).sum::<f32>() / N as f32,
            self.points.iter().map(|p| p.y).sum::<f32>() / N as f32,
        )
    }

    fn collapsed(&self) -> Self {
        Self {
            points: [self.center(); N],
            width: 0.,
            ..*self
        }
    }

    fn length(&self) -> f32 {
        self.points.windows(2).map(|p| distance(p[0], p[1])).sum()
    }

    fn align(&self, mut next: Self) -> Self {
        let cost = |shift: usize, reverse: bool| {
            self.points
                .iter()
                .enumerate()
                .map(|(i, a)| {
                    let b = next.points[if reverse { N - 1 - i } else { (i + shift) % N }];
                    (a.x - b.x).powi(2) + (a.y - b.y).powi(2)
                })
                .sum::<f32>()
        };
        if self.closed && next.closed {
            let (_, best) = (0..N)
                .map(|i| (cost(i, false), i))
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .unwrap();
            next.points.rotate_left(best);
        } else if !next.closed && cost(0, true) < cost(0, false) {
            next.points.reverse();
        }
        next
    }

    pub fn blend(&self, b: &Self, t: f32) -> Self {
        Self {
            points: std::array::from_fn(|i| lerp(self.points[i], b.points[i], t)),
            width: (self.width + t * (b.width - self.width)).max(0.),
            filled: self.filled,
            closed: if t < 0.5 { self.closed } else { b.closed },
        }
    }
}

fn sample(poly: &[XY], closed: bool, path: &usvg::Path, scale: f32, out: &mut Vec<Contour>) {
    let mut lengths = vec![0.];
    for pair in poly.windows(2) {
        lengths.push(lengths.last().unwrap() + distance(pair[0], pair[1]));
    }
    let total = *lengths.last().unwrap();
    if total <= 0. {
        return;
    }
    let steps = if closed { N } else { N - 1 };
    let mut j = 1;
    let points = std::array::from_fn(|i| {
        let pos = total * (i as f32 / steps as f32);
        while j + 1 < lengths.len() && lengths[j] < pos {
            j += 1;
        }
        let t = (pos - lengths[j - 1]) / (lengths[j] - lengths[j - 1]).max(f32::EPSILON);
        let p = lerp(poly[j - 1], poly[j], t);
        XY::from_xy(p.x * scale, p.y * scale)
    });
    if path.fill().is_some() {
        out.push(Contour {
            points,
            closed,
            filled: true,
            width: 1.,
        });
    }
    if let Some(stroke) = path.stroke() {
        let m = path.abs_transform();
        let k = (m.sx * m.sy - m.kx * m.ky).abs().sqrt();
        let width = stroke.width().get() * scale * k;
        out.push(Contour {
            points,
            closed,
            filled: false,
            width,
        });
    }
}

fn walk(group: &usvg::Group, scale: f32, out: &mut Vec<Contour>) {
    for node in group.children() {
        if let usvg::Node::Group(group) = node {
            walk(group, scale, out);
        }
        let usvg::Node::Path(path) = node else {
            continue;
        };
        let Some(data) = path.data().clone().transform(path.abs_transform()) else {
            continue;
        };
        let mut poly = Vec::new();
        for segment in data.segments() {
            match segment {
                PathSegment::MoveTo(p) => {
                    sample(&poly, false, path, scale, out);
                    poly.clear();
                    poly.push(p);
                }
                PathSegment::LineTo(p) => poly.push(p),
                PathSegment::QuadTo(q, b) => {
                    let a = *poly.last().unwrap();
                    for i in 1..=24 {
                        let t = i as f32 / 24.;
                        poly.push(lerp(lerp(a, q, t), lerp(q, b, t), t));
                    }
                }
                PathSegment::CubicTo(q, r, b) => {
                    let a = *poly.last().unwrap();
                    for i in 1..=24 {
                        let t = i as f32 / 24.;
                        let mid = lerp(q, r, t);
                        poly.push(lerp(
                            lerp(lerp(a, q, t), mid, t),
                            lerp(mid, lerp(r, b, t), t),
                            t,
                        ));
                    }
                }
                PathSegment::Close => {
                    if let Some(&start) = poly.first() {
                        poly.push(start);
                        sample(&poly, true, path, scale, out);
                        poly.clear();
                        poly.push(start);
                    }
                }
            }
        }
        sample(&poly, false, path, scale, out);
    }
}

fn parse(icon: IconName) -> Option<Vec<Contour>> {
    let bytes = AllAssets.load(&icon.path()).ok()??;
    let tree = usvg::Tree::from_data(&bytes, &usvg::Options::default()).ok()?;
    let mut out = Vec::new();
    let size = tree.size();
    walk(tree.root(), 24. / size.width().max(size.height()), &mut out);
    Some(out)
}

#[derive(Default)]
struct Cache(VecDeque<(IconName, Rc<[Contour]>)>);
impl Global for Cache {}

pub(super) fn shape(icon: IconName, cx: &mut App) -> Rc<[Contour]> {
    let cache = &mut cx.default_global::<Cache>().0;
    let shape = match cache.iter().position(|(key, _)| *key == icon) {
        Some(i) => cache.remove(i).unwrap().1,
        None => parse(icon).unwrap_or_default().into(),
    };
    cache.push_front((icon, shape.clone()));
    cache.truncate(32);
    shape
}

pub(super) type PathPair = (Contour, Contour);

pub(super) fn pair(old: &[PathPair], t: f32, next: &[Contour]) -> (Vec<PathPair>, f32) {
    let from: Vec<_> = old.iter().map(|(a, b)| a.blend(b, t)).collect();
    let mut result = Vec::new();
    let mut used = vec![false; next.len()];
    let mut taken = vec![false; old.len()];
    let mut candidates = Vec::new();
    for (i, a) in from.iter().enumerate() {
        if a.width <= 0. {
            continue;
        }
        for (j, b) in next.iter().enumerate() {
            if a.filled == b.filled {
                let cost =
                    distance(a.center(), b.center()) + (a.length() - b.length()).abs() * 0.25;
                candidates.push((cost, i, j));
            }
        }
    }
    candidates.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (mut dot, mut norm) = (0., 0.);
    for (_, i, j) in candidates {
        if taken[i] || used[j] {
            continue;
        }
        taken[i] = true;
        used[j] = true;
        let a = &from[i];
        let b = a.align(next[j].clone());
        for k in 0..N {
            let x = b.points[k].x - a.points[k].x;
            let y = b.points[k].y - a.points[k].y;
            dot += x * (old[i].1.points[k].x - old[i].0.points[k].x)
                + y * (old[i].1.points[k].y - old[i].0.points[k].y);
            norm += x * x + y * y;
        }
        result.push((a.clone(), b));
    }
    for (a, taken) in from.into_iter().zip(taken) {
        if !taken && a.width > 0. {
            result.push((a.clone(), a.collapsed()));
        }
    }
    for (b, used) in next.iter().zip(used) {
        if !used {
            result.push((b.collapsed(), b.clone()));
        }
    }
    (result, if norm > 0. { dot / norm } else { 0. })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn real_paths_keep_the_extra_stroke_until_the_end() {
        let plus = parse(IconName::Plus).unwrap();
        let check = parse(IconName::Check).unwrap();
        assert_eq!(plus.len(), 2);
        let start: Vec<_> = plus.into_iter().map(|p| (p.clone(), p)).collect();
        let (pairs, _) = pair(&start, 1., &check);
        assert_eq!(pairs.len(), 2);
        assert_eq!(pairs[1].1.width, 0.);
        assert!(pairs[1].0.blend(&pairs[1].1, 0.5).width > 0.);
    }
}
