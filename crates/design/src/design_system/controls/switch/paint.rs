// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
//! M3Switch draws in one local coordinate system, then transforms the whole layer.
//! Only the resting track is laid out. No child boxes snap the moving edges to pixels.
mod capsule;
mod color;
mod effects;

use super::*;
use capsule::Capsule;
use color::Ink;
pub(in crate::design_system::controls) use effects::subtle_stroke;

struct Pose {
    track: Capsule,
    thumb: Capsule,
    rate: f32,
    color: f32,
}

impl Pose {
    fn new(motion: Motion, rtl: bool, bounds: Bounds<Pixels>, scale: f32) -> Self {
        let p = motion.position.position;
        let inside = p.clamp(0., 1.);
        let direction = if rtl { -1. } else { 1. };
        let anchor = if rtl { 1. - inside } else { inside };
        let jelly = motion.jelly.position;
        let sx = 1. + jelly;
        let sy = 1. / (1. + jelly * 0.8);
        let width = f32::from(bounds.size.width);
        let height = f32::from(bounds.size.height);
        let pulled = pull(p);
        let shift = pulled * direction * scale + width * (0.5 - anchor) * jelly;
        let track = Capsule {
            center: bounds.center() + point(px(shift), Pixels::ZERO),
            width,
            height,
            sx,
            sy,
        };

        // Use the actual cap centers even when the scaled track measured e.g. 46 × 28.
        // Beyond either end only the slack is local. The rest already moved the track.
        let over = ((p - inside) * TRAVEL).clamp(-MAX_PULL, MAX_PULL);
        let slack = (over - pulled) * direction * scale;
        let offset = (anchor - 0.5) * (width - height) + slack;
        let diameter = f32::from(switch_thumb(inside, motion.press.position, rtl)[1]) * scale;
        let rate = smooth((motion.speed - STRETCH_START) / (240. - STRETCH_START));
        let stretch = 0.14 * rate;
        let thumb = Capsule {
            center: track.at(offset, 0.),
            width: diameter * (1. + stretch),
            height: diameter / (1. + stretch * 0.6),
            sx,
            sy,
        };

        Self {
            track,
            thumb,
            rate,
            color: smooth((p - 0.22) / 0.56),
        }
    }
}

pub(super) fn face(
    motion: Motion,
    colors: Palette,
    rtl: bool,
    disabled: bool,
    checked: bool,
    thumb_check: bool,
    show_focus: bool,
) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let scale = f32::from(window.rem_size()) / 16.;
            let pose = Pose::new(motion, rtl, bounds, scale);
            let show_icon = thumb_check && motion.icon > 0.;
            let ink = Ink::new(colors, disabled, checked, pose.color, show_icon);

            if show_focus {
                let focus = pose.track.inset(-f32::from(STROKE_FOCUS_OFFSET) * scale);
                focus.paint_track(colors.focus_ring, f32::from(STROKE_FOCUS) * scale, window);
            }

            pose.track.paint_track(ink.track, 0., window);
            if ink.border.a > 0. {
                let stroke = f32::from(SWITCH_OUTLINE_WIDTH) * scale;
                pose.track.paint_track(ink.border, stroke, window);
            }

            effects::thumb(pose.thumb, ink.thumb.into(), pose.rate, scale, window);
            if show_icon {
                effects::check(pose.thumb, ink.icon, motion.icon, scale, window);
            }
        },
    )
    .w(ui_length(SWITCH_TRACK_WIDTH))
    .h(ui_length(SWITCH_TRACK_HEIGHT))
    .flex_none()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: Pixels, b: Pixels) {
        assert!((a - b).abs() < px(0.0001), "{a:?} != {b:?}");
    }

    #[test]
    fn both_caps_stay_concentric_at_fractional_scales() {
        for scale in [0.88, 0.9, 1., 1.1, 1.25, 1.76] {
            let width = (SWITCH_TRACK_WIDTH * scale).round();
            let height = (SWITCH_TRACK_HEIGHT * scale).round();
            let bounds = Bounds::new(point(px(11.), px(14.)), size(width, height));
            for checked in [false, true] {
                for rtl in [false, true] {
                    let mut motion = Motion::new(checked);
                    for held in [0., 0.5, 1.] {
                        motion.press.position = held;
                        let pose = Pose::new(motion, rtl, bounds, scale);
                        let end = if checked ^ rtl {
                            bounds.right() - height * 0.5
                        } else {
                            bounds.left() + height * 0.5
                        };
                        near(pose.thumb.center.x, end);
                        near(pose.thumb.center.y, bounds.center().y);
                        assert_eq!(pose.thumb.width, pose.thumb.height);
                    }
                }
            }
        }
    }

    #[test]
    fn overscroll_is_bounded_and_rtl_mirrors_the_whole_layer() {
        let bounds = Bounds::new(
            point(px(7.), px(13.)),
            size(SWITCH_TRACK_WIDTH, SWITCH_TRACK_HEIGHT),
        );
        for raw in [-100., -0.1, 0., 0.5, 1., 1.1, 100.] {
            let p = drag_progress(raw);
            assert!((p - p.clamp(0., 1.)).abs() < MAX_PULL / TRAVEL);
            let mut motion = Motion::new(false);
            motion.position.position = p;
            motion.jelly.position = 0.11;
            motion.speed = 240.;
            let a = Pose::new(motion, false, bounds, 1.);
            let b = Pose::new(motion, true, bounds, 1.);
            for (l, r) in [(a.track, b.track), (a.thumb, b.thumb)] {
                near(l.center.x + r.center.x, bounds.center().x * 2.);
                near(l.center.y, bounds.center().y);
                assert_eq!(l.width, r.width);
                assert_eq!(l.height, r.height);
            }
            let anchor = p.clamp(0., 1.) * f32::from(bounds.size.width);
            let fixed = a.track.at(anchor - a.track.width * 0.5, 0.);
            near(fixed.x, bounds.left() + px(anchor + pull(p)));
        }
    }
}
