// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// Adapted from M3Checkbox.kt. The hit target stays fixed while the box and mark move.
use super::*;
use crate::design_system::{FollowSpring, cubic_bezier as easing};

#[derive(Clone, Copy)]
pub(super) struct Check {
    on: bool,
    mixed: bool,
    start: Option<Instant>,
    last: Instant,
    box_scale: FollowSpring,
    ink: FollowSpring,
    bend: FollowSpring,
    zoom: FollowSpring,
    from_trim: f32,
    from_zoom: f32,
    trim: f32,
}

impl Check {
    // Multi-select reveals the boxes and checks the first island in the same frame.
    fn reveal(on: bool, now: Instant) -> Self {
        let mut pose = Self::rest(false, false, now);
        pose.retarget(on, false, now);
        pose
    }

    pub(super) fn rest(on: bool, mixed: bool, now: Instant) -> Self {
        Self {
            on,
            mixed,
            start: None,
            last: now,
            box_scale: FollowSpring::rest(1.),
            ink: FollowSpring::rest(f32::from(on)),
            bend: FollowSpring::rest(f32::from(mixed)),
            zoom: FollowSpring::rest(1.),
            from_trim: f32::from(on),
            from_zoom: 1.,
            trim: f32::from(on),
        }
    }

    fn retarget(&mut self, on: bool, mixed: bool, now: Instant) {
        self.start = Some(now);
        self.last = now;
        self.box_scale = FollowSpring::rest(0.85);
        if on && !self.on {
            self.bend = FollowSpring::rest(f32::from(mixed));
            self.zoom = FollowSpring::rest(0.5);
        }
        self.from_trim = self.trim;
        self.from_zoom = self.zoom.position;
        self.on = on;
        self.mixed = mixed;
    }

    fn sample(&mut self, now: Instant) -> bool {
        let Some(start) = self.start else {
            return false;
        };
        let t = now.saturating_duration_since(start).as_secs_f32();
        if t >= 0.7 {
            *self = Self::rest(self.on, self.mixed, now);
            return false;
        }
        let dt = now.saturating_duration_since(self.last).as_secs_f32();
        self.last = now;
        self.box_scale.step(1., dt, 0.34, 0.55);
        self.ink.step(f32::from(self.on), dt, 0.28, 1.);
        if self.on {
            self.bend.step(f32::from(self.mixed), dt, 0.34, 0.55);
            self.zoom.step(1., dt, 0.34, 0.55);
            let progress = easing(t / 0.25, [0.05, 0.7, 0.1, 1.]);
            self.trim = self.from_trim + (1. - self.from_trim) * progress;
        } else if self.trim > 0. {
            let scale = if t < 0.06 {
                self.from_zoom + (1.06 - self.from_zoom) * easing(t / 0.06, [0.2, 0., 0., 1.])
            } else {
                1.06 - 0.46 * easing((t - 0.06) / 0.15, [0.3, 0., 0.8, 0.15])
            };
            self.zoom = FollowSpring::rest(scale);
            if t >= 0.21 {
                self.trim = 0.;
            }
        }

        !self.ink.settled(f32::from(self.on), 1.)
            || !self.box_scale.settled(1., 1.)
            || (self.on
                && (!self.zoom.settled(1., 1.)
                    || !self.bend.settled(f32::from(self.mixed), 1.)
                    || self.trim < 1.))
            || (!self.on && self.trim > 0.)
    }

    pub(super) fn amount(self) -> f32 {
        self.ink.position.clamp(0., 1.)
    }
}

pub(super) enum Initial {
    Current,
    Reveal,
}

pub(super) fn motion(
    id: ElementId,
    active: bool,
    mixed: bool,
    disabled: bool,
    initial: Initial,
    window: &mut Window,
    cx: &mut App,
) -> Check {
    let now = Instant::now();
    let state = window.with_element_namespace(id, |window| {
        window.use_keyed_state("m3-check", cx, |_, _| {
            Cell::new(match initial {
                Initial::Current => Check::rest(active, mixed, now),
                Initial::Reveal => Check::reveal(active, now),
            })
        })
    });
    let cell = state.read(cx);
    let mut next = cell.get();
    if disabled || cx.reduce_motion() || !window.is_window_active() {
        next = Check::rest(active, mixed, now);
    } else {
        let moving = next.sample(now);
        if (active, mixed) != (next.on, next.mixed) {
            next.retarget(active, mixed, now);
            window.request_animation_frame();
        } else if moving {
            window.request_animation_frame();
        } else if next.start.is_some() {
            next = Check::rest(active, mixed, now);
        }
    }
    cell.set(next);
    next
}

// Trim by arc length. When the check becomes a dash the bend moves towards the center.
fn points(trim: f32, mixed: f32) -> [[f32; 2]; 3] {
    let start = [0.25, 0.5];
    let bend = [0.5 - 0.1 * (1. - mixed), 0.5 + 0.15 * (1. - mixed)];
    let tip = [0.75, 0.3 + 0.2 * mixed];
    let length = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
    let lerp =
        |a: [f32; 2], b: [f32; 2], t: f32| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
    let first = length(start, bend);
    let second = length(bend, tip);
    let distance = trim * (first + second);
    if distance <= first {
        let end = lerp(start, bend, distance / first);
        [start, end, end]
    } else {
        [start, bend, lerp(bend, tip, (distance - first) / second)]
    }
}

fn glyph(pose: Check, color: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let width = f32::from(bounds.size.width);
            let scale = pose.zoom.position.max(0.);
            let stroke = ui_length(CHECKBOX_STROKE).to_pixels(window.rem_size());
            let dpi = window.scale_factor();
            let stroke = (f32::from(stroke) * dpi).floor().max(1.) * scale / dpi;
            let [start, bend, tip] = points(pose.trim, pose.bend.position).map(|[x, y]| {
                let coord = |n: f32| px(width * (0.5 + (n - 0.5) * scale));
                bounds.origin + point(coord(x), coord(y))
            });
            // GPUI uses flat line caps. Extend each endpoint by half a stroke for square caps.
            let cap = |p: gpui_kit::Point<Pixels>, q: gpui_kit::Point<Pixels>| {
                let delta = p - q;
                let len = f32::from(delta.x).hypot(f32::from(delta.y));
                p + delta * (stroke * 0.5 / len.max(0.0001))
            };
            let mut path = PathBuilder::stroke(px(stroke));
            path.move_to(cap(start, bend));
            if bend != tip {
                path.line_to(bend);
            }
            path.line_to(cap(tip, if bend == tip { start } else { bend }));
            if let Ok(shape) = path.build() {
                window.paint_path(shape, color);
            }
        },
    )
    .absolute()
    .inset_0()
}

pub(super) fn indicator(pose: Check, disabled: bool, focused: bool, colors: Palette) -> Div {
    let t = pose.amount();
    let (fill, edge, ink) = if disabled {
        let edge = colors.text.opacity(0.38);
        (edge, edge, colors.surface)
    } else {
        let edge = if t == 0. {
            colors.secondary_label
        } else {
            colors
                .surface
                .blend(colors.secondary_label)
                .blend(colors.accent.opacity(t))
        };
        (colors.accent, edge, colors.on_accent)
    };
    let scale = pose.box_scale.position.min(1.);
    let curve = Curve::Uniform(CHECKBOX_RADIUS * scale);
    let stroke = CHECKBOX_STROKE * scale;
    let face = div()
        .absolute()
        .inset(ui_length(CHECKBOX_SIZE * ((1. - scale) / 2.)))
        .bg(fill.opacity(t))
        .g2(curve)
        .when(t < 1., |el| {
            el.child(
                div()
                    .absolute()
                    .inset_0()
                    .border(ui_length(stroke))
                    .border_color(edge)
                    .g2_stroke(curve, stroke),
            )
        });

    div()
        .relative()
        .flex_none()
        .size(ui_length(CHECKBOX_SIZE))
        .child(face)
        .when(pose.trim > 0. && t > 0., |el| {
            el.child(glyph(pose, ink.opacity(t)))
        })
        .when(focused, |mark| {
            let curve = Curve::Uniform(CHECKBOX_RADIUS).focus_ring();
            mark.child(focus_outline(colors.focus_ring).g2_stroke(curve, STROKE_FOCUS))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trim_is_measured_along_the_whole_mark() {
        let [start, bend, end] = points(0.3, 0.);
        assert_eq!(start, [0.25, 0.5]);
        assert!((end[0] - 0.4).abs() < 0.0001);
        assert!((bend[1] - 0.65).abs() < 0.0001);
        let [start, middle, end] = points(1., 1.);
        assert_eq!([start, middle, end], [[0.25, 0.5], [0.5, 0.5], [0.75, 0.5]]);
    }

    #[test]
    fn first_checked_badge_animates_even_when_created_after_the_hold() {
        let now = Instant::now();
        let mut badge = Check::reveal(true, now);
        assert_eq!(badge.trim, 0.);
        assert_eq!(badge.amount(), 0.);
        assert!(badge.sample(now + Duration::from_millis(45)));
        assert!(badge.trim > 0. && badge.trim < 1.);
        assert!(badge.amount() > 0. && badge.amount() < 1.);
        assert!(!badge.sample(now + Duration::from_millis(750)));
        assert_eq!(badge.trim, 1.);
        let mut empty = Check::reveal(false, now);
        assert!(empty.sample(now + Duration::from_millis(40)));
        assert_eq!(empty.trim, 0.);
    }

    #[test]
    fn interrupting_a_partial_check_finishes_the_dash_and_then_clears_it() {
        let now = Instant::now();
        let at = |ms: u64| now + Duration::from_millis(ms);
        let mut pose = Check::rest(false, false, now);
        assert!(!pose.sample(now));
        pose.retarget(true, false, now);
        assert_eq!(pose.box_scale.position, 0.85);
        assert_eq!(pose.zoom.position, 0.5);
        assert!(pose.sample(at(40)));
        assert!(pose.trim > 0. && pose.trim < 1.);
        let trim = pose.trim;
        pose.retarget(true, true, at(40));
        assert_eq!(pose.trim, trim);
        for frame in 1..=26 {
            pose.sample(at(40 + 16 * frame));
        }
        assert_eq!(pose.trim, 1.);
        assert!((pose.bend.position - 1.).abs() < 0.03);
        pose.retarget(false, false, at(460));
        pose.sample(at(520));
        assert!((pose.zoom.position - 1.06).abs() < 0.001);
        pose.sample(at(671));
        assert_eq!(pose.trim, 0.);
        assert!(!pose.sample(at(1200)));
        assert_eq!(pose.amount(), 0.);
    }
}
