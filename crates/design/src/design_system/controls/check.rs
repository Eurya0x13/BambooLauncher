// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// Adapted from M3Checkbox.kt. The hit target stays fixed while the box and mark move.
use super::*;
use crate::design_system::MotionPreset;
use crate::design_system::{cubic_bezier as easing, motion::response::Spring};

#[cfg(any(test, target_os = "android"))]
pub(super) fn confirm(
    event: &gpui_kit::ClickEvent,
    current: Option<bool>,
    next: bool,
    launcher: bool,
) -> bool {
    use gpui_kit::ClickEvent;
    current != Some(next)
        && match event {
            ClickEvent::Touch(tap) => !tap.long_press,
            ClickEvent::Keyboard(_) => launcher,
            ClickEvent::Mouse(_) => false,
        }
}

#[derive(Clone, Copy)]
pub(super) struct Check {
    on: bool,
    mixed: bool,
    start: Option<Instant>,
    box_scale: Spring,
    ink: Spring,
    visibility: Spring,
    bend: Spring,
    zoom: Spring,
    from_trim: f32,
    from_zoom: f32,
    trim: f32,
}

impl Check {
    // Multi-select reveals the boxes and checks the first island in the same frame.
    fn reveal(on: bool, now: Instant) -> Self {
        let mut pose = Self::rest(false, false);
        pose.retarget(on, false, now);
        pose
    }

    fn rest(on: bool, mixed: bool) -> Self {
        Self {
            on,
            mixed,
            start: None,
            box_scale: Spring::rest(1.),
            ink: Spring::rest(f32::from(on)),
            visibility: Spring::rest(f32::from(on)),
            bend: Spring::rest(f32::from(mixed)),
            zoom: Spring::rest(1.),
            from_trim: f32::from(on),
            from_zoom: 1.,
            trim: f32::from(on),
        }
    }

    fn retarget(&mut self, on: bool, mixed: bool, now: Instant) {
        self.start = Some(now);
        self.box_scale = Spring::rest(0.85);
        if on && !self.on {
            self.bend = Spring::rest(f32::from(mixed));
            self.zoom = Spring::rest(0.5);
        }
        self.from_trim = self.trim;
        self.from_zoom = self.zoom.frame.position;
        self.on = on;
        self.mixed = mixed;
        // Start each new target from its last painted position and velocity.
        self.sample(now);
    }

    fn sample(&mut self, now: Instant) -> bool {
        let Some(start) = self.start else {
            return false;
        };
        let t = now.saturating_duration_since(start).as_secs_f32();
        let target = f32::from(self.on);
        self.box_scale.advance_with(now, 1., MotionPreset::Bounce);
        self.ink.advance_with(now, target, MotionPreset::Settle);
        let response = if self.on { 0.32 } else { 0.2 };
        self.visibility.advance(now, target, response, 1., 0.001);
        if self.on {
            self.bend
                .advance_with(now, f32::from(self.mixed), MotionPreset::Bounce);
            self.zoom.advance_with(now, 1., MotionPreset::Bounce);
            let progress = easing(t / 0.25, [0.05, 0.7, 0.1, 1.]);
            self.trim = self.from_trim + (1. - self.from_trim) * progress;
        } else if self.trim > 0. {
            let scale = if t < 0.06 {
                self.from_zoom + (1.06 - self.from_zoom) * easing(t / 0.06, [0.2, 0., 0., 1.])
            } else {
                1.06 - 0.46 * easing((t - 0.06) / 0.15, [0.3, 0., 0.8, 0.15])
            };
            self.zoom = Spring::rest(scale);
            if t >= 0.21 {
                self.trim = 0.;
            }
        }

        let moving = self.ink.running()
            || self.visibility.running()
            || self.box_scale.running()
            || (self.on && (self.zoom.running() || self.bend.running()))
            || self.trim != target;
        if !moving {
            *self = Self::rest(self.on, self.mixed);
        }
        moving
    }

    pub(super) fn amount(self) -> f32 {
        self.ink.frame.position.clamp(0., 1.)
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
                Initial::Current => Check::rest(active, mixed),
                Initial::Reveal => Check::reveal(active, now),
            })
        })
    });
    let cell = state.read(cx);
    let mut next = cell.get();
    if disabled || cx.reduce_motion() || !window.is_window_active() {
        next = Check::rest(active, mixed);
    } else if (active, mixed) != (next.on, next.mixed) {
        next.retarget(active, mixed, now);
        window.request_animation_frame();
    } else if next.sample(now) {
        window.request_animation_frame();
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
            let p = pose.visibility.frame.position.clamp(0., 1.);
            let scale = pose.zoom.frame.position.max(0.) * (0.96 + 0.04 * p);
            let stroke = ui_length(CHECKBOX_STROKE).to_pixels(window.rem_size());
            let dpi = window.scale_factor();
            let stroke = (f32::from(stroke) * dpi).floor().max(1.) * scale / dpi;
            let [start, bend, tip] = points(pose.trim, pose.bend.frame.position).map(|[x, y]| {
                let coord = |n: f32| px(width * (0.5 + (n - 0.5) * scale));
                bounds.origin + point(coord(x), coord(y))
            });
            // GPUI uses flat line caps. Extend each endpoint by half a stroke for square caps.
            let cap = |p: gpui_kit::Point<Pixels>, q: gpui_kit::Point<Pixels>| {
                let delta = p - q;
                let len = f32::from(delta.x).hypot(f32::from(delta.y));
                p + delta * (stroke * 0.5 / len.max(0.0001))
            };
            let unit = width / f32::from(CHECKBOX_SIZE);
            switch::subtle_stroke(stroke, p, unit, dpi, |width, opacity| {
                let mut path = PathBuilder::stroke(px(width));
                path.move_to(cap(start, bend));
                if bend != tip {
                    path.line_to(bend);
                }
                path.line_to(cap(tip, if bend == tip { start } else { bend }));
                if let Ok(shape) = path.build() {
                    window.paint_path(shape, color.opacity(opacity));
                }
            });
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
    let scale = pose.box_scale.frame.position.min(1.);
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
        .when(
            pose.trim > 0. && pose.visibility.frame.position > 0.,
            |el| el.child(glyph(pose, ink)),
        )
        .when(focused, |mark| {
            let curve = Curve::Uniform(CHECKBOX_RADIUS).focus_ring();
            mark.child(focus_outline(colors.focus_ring).g2_stroke(curve, STROKE_FOCUS))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn confirm_a_changed_checkbox_on_tap_or_launcher_keyboard_activation() {
        let tap = |long_press| {
            gpui_kit::ClickEvent::Touch(gpui_kit::TouchClickEvent {
                position: Default::default(),
                tap_count: 1,
                long_press,
            })
        };
        for launcher in [false, true] {
            assert!(confirm(&tap(false), Some(false), true, launcher));
            assert!(confirm(&tap(false), Some(true), false, launcher));
            assert!(confirm(&tap(false), None, false, launcher));
            assert!(!confirm(&tap(false), Some(true), true, launcher));
            assert!(!confirm(&tap(true), Some(false), true, launcher));
            let key = gpui_kit::ClickEvent::Keyboard(Default::default());
            assert_eq!(confirm(&key, Some(false), true, launcher), launcher);
            assert!(!confirm(&key, Some(true), true, launcher));
        }
    }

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
        let mut pose = Check::rest(false, false);
        assert!(!pose.sample(now));
        pose.retarget(true, false, now);
        assert_eq!(pose.box_scale.frame.position, 0.85);
        assert_eq!(pose.zoom.frame.position, 0.5);
        assert!(pose.sample(at(40)));
        assert!(pose.trim > 0. && pose.trim < 1.);
        let trim = pose.trim;
        pose.retarget(true, true, at(40));
        assert_eq!(pose.trim, trim);
        for frame in 1..=26 {
            pose.sample(at(40 + 16 * frame));
        }
        assert_eq!(pose.trim, 1.);
        assert!((pose.bend.frame.position - 1.).abs() < 0.03);
        pose.retarget(false, false, at(460));
        pose.sample(at(520));
        assert!((pose.zoom.frame.position - 1.06).abs() < 0.001);
        pose.sample(at(671));
        assert_eq!(pose.trim, 0.);
        assert!(!pose.sample(at(1200)));
        assert_eq!(pose.amount(), 0.);
    }

    #[test]
    fn missing_frames_does_not_slow_the_box_mark_or_color() {
        let now = Instant::now();
        let mut regular = Check::reveal(true, now);
        let mut sparse = regular;
        for i in 1..=10 {
            regular.sample(now + Duration::from_millis(i * 16));
        }
        sparse.sample(now + Duration::from_millis(160));
        assert_eq!(regular.box_scale.frame, sparse.box_scale.frame);
        assert_eq!(regular.zoom.frame, sparse.zoom.frame);
        assert_eq!(regular.amount(), sparse.amount());
        assert_eq!(regular.visibility.frame, sparse.visibility.frame);
        assert!(sparse.zoom.frame.position > 1.);
        assert!(sparse.visibility.frame.position < sparse.amount());
        assert!(!sparse.sample(now + Duration::from_secs(1)));
        assert!(sparse.start.is_none());
    }

    #[test]
    fn reversing_mid_stroke_inherits_velocity_and_does_not_run_a_stale_frame() {
        let now = Instant::now();
        let at = |ms| now + Duration::from_millis(ms);
        let mut pose = Check::reveal(true, now);
        pose.sample(at(48));
        let painted = pose;
        pose.retarget(false, false, at(80));
        assert_eq!(pose.ink.frame, painted.ink.frame);
        assert_eq!(pose.visibility.frame, painted.visibility.frame);
        assert_eq!(pose.trim, painted.trim);
        pose.sample(at(96));
        assert!(pose.amount() > painted.amount());
        let exit = pose;
        pose.retarget(true, true, at(112));
        assert_eq!(pose.ink.frame, exit.ink.frame);
        assert_eq!(pose.trim, exit.trim);
        assert_eq!(pose.bend.frame.position, 1.);
        pose.retarget(true, false, at(128));
        pose.sample(at(176));
        let bend = pose.bend.frame;
        assert!(bend.velocity < 0.);
        pose.retarget(true, true, at(208));
        assert_eq!(pose.bend.frame, bend);
        assert!(!pose.sample(at(1400)));
        assert_eq!(pose.bend.frame.position, 1.);
        assert_eq!(pose.trim, 1.);
    }
}
