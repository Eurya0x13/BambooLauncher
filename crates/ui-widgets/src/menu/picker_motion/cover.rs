// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// DropdownMorph.kt and MenuEngine.kt. A square icon sinks into the expanding panel.
use super::*;
use crate::design_system::cubic_bezier;

const OPEN: f32 = 0.45;
const CLOSE: f32 = 0.5;
const SHARE: f32 = 0.25;
const EASE_OUT: [f32; 4] = [0., 0., 0.58, 1.];

#[derive(Clone, Copy, Default)]
pub(super) struct Clock {
    opened: f32,
    closing: Option<f32>,
}

fn spring(t: f32, spec: Spring) -> f32 {
    let mut axis = FollowSpring::rest(0.);
    advance_axis(&mut axis, 1., t.max(0.), spec.omega, spec.damping);
    axis.position
}

fn pulse(t: f32, peak: f32, power: f32) -> f32 {
    let x = t / peak;
    x.powf(power) * (power * (1. - x)).exp()
}

fn close_progress(t: f32) -> (f32, f32) {
    let ring = 1. - cubic_bezier((t - 0.4) / 0.1, [0.42, 0., 1., 1.]);
    let progress = spring(t, Spring::new(165_f32.sqrt(), 0.8, 0.005));
    (1. + (progress - 1.) * ring, ring)
}

impl Clock {
    fn progress(self) -> f32 {
        if self.opened >= OPEN {
            1.
        } else {
            spring(self.opened, TRAY)
        }
    }

    pub(super) fn advance(&mut self, dt: f32, closing: bool, snap: bool) -> bool {
        if snap {
            self.opened = OPEN;
            self.closing = closing.then_some(CLOSE);
            return false;
        }
        if let Some(t) = &mut self.closing {
            *t = (*t + dt).min(CLOSE);
        } else {
            self.opened = (self.opened + dt).min(OPEN);
        }
        if closing {
            return *self.closing.get_or_insert(0.) < CLOSE;
        }
        if let Some(t) = self.closing.take() {
            // Find the same extent on the increasing branch of the open spring.
            let extent = (1. - close_progress(t).0).max(0.) * self.progress().min(1.);
            let (mut lo, mut hi) = (0., 0.2);
            for _ in 0..20 {
                let mid = (lo + hi) * 0.5;
                if spring(mid, TRAY) < extent {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            self.opened = hi;
        }
        self.opened < OPEN
    }

    pub(super) fn frame(
        self,
        [ax, ay, side]: [f32; 3],
        [width, height]: [f32; 2],
        scale: f32,
        pull: [f32; 2],
        active: bool,
    ) -> Frame {
        let t = self.opened;
        let p = self.progress();
        let factor = p + (1. - p) * 0.41 * side / width.max(1.);
        let mut w = width * factor;
        let mut h = (width + (height - width) * p) * factor;
        let mut x = ax + (width * 0.5 - ax) * p;
        let dy = height * 0.5 - ay;
        let distance = dy.abs() / scale;
        let dip = (distance / 30.).min(1.) * 23. + 0.124 * distance;
        let mut y = ay + dy * p + dy.signum() * scale * dip * pulse(t, OPEN_PEAK, 3.3);
        let corners = 1. - spring(t - 0.07, CORNER);
        let mut radius = (logical::RADIUS_PICKER_MENU * scale + width * 0.48 * corners) * factor;
        if t >= OPEN {
            y = height * 0.5;
            radius = logical::RADIUS_PICKER_MENU * scale;
        }
        radius = radius.min(h * 0.5);
        let fuse = logical::METRIC_PICKER_FUSE * scale;
        let inset = side * SHARE * 0.5 + fuse + logical::SPACE_S2 * scale;
        let sink = |a: f32, size: f32| {
            let end = a + (size * 0.5 - a) * SHARE;
            if self.closing.is_some() && t >= OPEN {
                end
            } else if width.min(height) <= inset * 2. {
                size * 0.5
            } else {
                end.clamp(inset, size - inset)
            }
        };
        let mut cx = ax + (sink(ax, width) - ax) * p;
        let mut cy = ay + (sink(ay, height) - ay) * p;
        let mut diameter = side * (1. + (SHARE - 1.) * p);
        let mut settled = p.min(1.);
        let mut content = settled;
        let mut glyph = 1. - (settled / SHARE).min(1.);
        let mut blend = cubic_bezier(t / 0.12, EASE_OUT);
        let mut opacity = 1.;
        let mut zoom = factor;
        if let Some(elapsed) = self.closing {
            let (q, ring) = close_progress(elapsed);
            let dy = y - ay;
            let distance = dy.abs() / scale;
            let dip = (0.21 * distance).min(22.) * pulse(elapsed, CLOSE_PEAK, 2.4);
            let lift = (0.25 * distance).min(19.) * pulse(elapsed, LIFT_PEAK, 4.9);
            let shift = dy.signum() * scale * ring;
            let k = 1. + (0.41 * side / w.max(h).max(1.) - 1.) * q;
            x += (ax - x) * q;
            y += (ay - y) * q + shift * dip;
            cx += (ax - cx) * q;
            cy += (ay - cy) * q - shift * lift;
            diameter += (side - diameter) * q;
            radius = (radius + (w * 0.5 - radius) * q) * k;
            h = (h + (w - h) * q) * k;
            w *= k;
            zoom = (w / width).min(h / height);
            opacity = 1. - cubic_bezier((elapsed / CLOSE - 0.6) / 0.3, [0.42, 0., 0.58, 1.]);
            blend = (elapsed / 0.05).min(1.) * opacity;
            settled *= (1. - q).clamp(0., 1.);
            content *= 1. - cubic_bezier(elapsed / 0.1, EASE_OUT);
            glyph = 0.2 + 0.8 * cubic_bezier(elapsed / 0.47, [0.25, 0.1, 0.25, 1.]);
        }
        let [rx, ry] = pull.map(|v| v * settled);
        x += rx * 0.8;
        y += ry * 0.8;
        w += rx.abs() * 0.4 - ry.abs() * 0.16;
        h += ry.abs() * 0.4 - rx.abs() * 0.16;
        let dx = (x - cx).abs();
        let dy = (y - cy).abs();
        let a = inside_gap(dx, dy, w - diameter, h - diameter, diameter * 0.5);
        let b = inside_gap(dx, dy, diameter - w, diameter - h, radius);
        Frame {
            anchor_x: cx - diameter * 0.5,
            anchor_y: cy - diameter * 0.5,
            anchor_width: diameter,
            anchor_height: diameter,
            anchor_radius: diameter * 0.5,
            x: x - w * 0.5,
            y: y - h * 0.5,
            width: w,
            height: h,
            radius: radius.min(w.min(h) * 0.5),
            glyph,
            opacity,
            content,
            content_scale: zoom,
            tint: settled,
            shadow: settled,
            neck: if b >= fuse {
                0.
            } else {
                (fuse * blend).min(a.max(b).abs())
            },
            active,
            done: self.closing == Some(CLOSE),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(clock: Clock) -> Frame {
        clock.frame([201., 19., 38.], [220., 168.], 1., [0., 0.], false)
    }

    #[test]
    fn cover_restores_the_same_icon_at_both_ends() {
        let mut clock = Clock::default();
        let start = sample(clock);
        assert_eq!(start.anchor_x, 182.);
        assert_eq!(start.glyph, 1.);
        assert_eq!(start.content, 0.);
        assert!(!clock.advance(OPEN, false, false));
        let open = sample(clock);
        assert_eq!((open.width, open.height), (220., 168.));
        assert_eq!((open.glyph, open.content), (0., 1.));
        assert!(clock.advance(0., true, false));
        assert!(!clock.advance(CLOSE, true, false));
        let end = sample(clock);
        assert!(end.done);
        assert_eq!(end.opacity, 0.);
        assert_eq!(end.glyph, 1.);
        assert!((end.anchor_x - start.anchor_x).abs() < 0.01);
        assert!((end.anchor_y - start.anchor_y).abs() < 0.01);
    }

    #[test]
    fn reopening_preserves_partial_width_and_reduced_motion_skips_the_clock() {
        let mut clock = Clock::default();
        assert!(clock.advance(0.09, false, false));
        assert!(clock.advance(0., true, false));
        assert!(clock.advance(0.12, true, false));
        let partial = sample(clock);
        assert!(clock.advance(0., false, false));
        assert!((partial.width - sample(clock).width).abs() < 0.01);
        assert!(!clock.advance(0., false, true));
        assert_eq!(sample(clock).content, 1.);
        assert!(!clock.advance(0., true, true));
        assert!(sample(clock).done);
    }
}
