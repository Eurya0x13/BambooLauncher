// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// MenuEngine.kt, DetachedMorph.kt, DropdownOverlay.kt and MochiElastic.kt.

mod cover;

use crate::design_system::{FollowSpring, tokens::logical};
use std::f32::consts::{E, TAU};
use std::time::{Duration, Instant};

pub(super) struct Frame {
    // Visual bounds only. Pointer tracking continues to use the original chip.
    pub(super) anchor_x: f32,
    pub(super) anchor_y: f32,
    pub(super) anchor_width: f32,
    pub(super) anchor_height: f32,
    pub(super) anchor_radius: f32,
    pub(super) x: f32,
    pub(super) y: f32,
    pub(super) width: f32,
    pub(super) height: f32,
    pub(super) radius: f32,
    pub(super) glyph: f32,
    pub(super) opacity: f32,
    pub(super) content: f32,
    pub(super) content_scale: f32,
    pub(super) tint: f32,
    pub(super) shadow: f32,
    /// Smooth union radius in physical pixels between the chip and the tray.
    pub(super) neck: f32,
    pub(super) active: bool,
    pub(super) done: bool,
}

#[derive(Default)]
struct OverlayStart {
    first: Option<Instant>,
    last: Option<Instant>,
}

impl OverlayStart {
    // awaitFrameSettle, using the reference 60 Hz fallback for GPUI.
    fn ready(&mut self, now: Instant) -> bool {
        let first = *self.first.get_or_insert(now);
        let Some(last) = self.last.replace(now) else {
            return false;
        };
        now > last
            && (now - last <= Duration::from_secs_f64(2. / 60.)
                || now - first >= Duration::from_millis(40))
    }
}

struct RubberBand {
    pointer: Option<(f32, f32)>,
    last: Option<Instant>,
    x: FollowSpring,
    y: FollowSpring,
}

impl RubberBand {
    fn target(pointer: f32, dimension: f32, limit: f32) -> f32 {
        if dimension <= 0. || limit <= 0. {
            return 0.;
        }
        let over = pointer - pointer.clamp(0., dimension);
        let f = (1. - 1. / (over.abs() * 0.55 / dimension + 1.)) * dimension;
        over.signum() * f / (1. + f / limit)
    }

    fn step(
        &mut self,
        now: Instant,
        width: f32,
        height: f32,
        up: bool,
        scale: f32,
        reduced: bool,
    ) -> bool {
        let dt = now.duration_since(self.last.replace(now).unwrap_or(now));
        if reduced {
            self.x = FollowSpring::rest(0.);
            self.y = FollowSpring::rest(0.);
            return false;
        }
        let (x, y) = self.pointer.unwrap_or_default();
        let tx = Self::target(x, width, 72. * scale);
        let mut ty = Self::target(y, height, 72. * scale);
        if (up && ty > 0.) || (!up && ty < 0.) {
            ty *= 0.4;
        }
        let (response, damping) = if tx == 0. && ty == 0. {
            (0.36, 0.7)
        } else {
            (0.24, 0.86)
        };
        self.x.step(tx, dt.as_secs_f32(), response, damping);
        self.y.step(ty, dt.as_secs_f32(), response, damping);
        if (self.x.position - tx).hypot(self.y.position - ty) < 0.3
            && self.x.velocity.hypot(self.y.velocity) < 5.
        {
            self.x = FollowSpring::rest(tx);
            self.y = FollowSpring::rest(ty);
            return false;
        }
        true
    }
}

pub(super) struct Morph {
    cover: Option<cover::Clock>,
    anchor_width: f32,
    anchor_height: f32,
    anchor_center: Option<(f32, f32)>,
    min_top: f32,
    overlay_start: Option<OverlayStart>,
    rubber: RubberBand,
    press: FollowSpring,
    pressed: bool,
    press_time: Option<Instant>,
    last: Option<Instant>,
    closing: bool,
    active: bool,
    tray: FollowSpring,
    corners: FollowSpring,
    effects: FollowSpring,
    opening_dip: FollowSpring,
    closing_dip: FollowSpring,
    lift: FollowSpring,
}

impl Default for Morph {
    fn default() -> Self {
        Self {
            cover: None,
            anchor_width: 0.,
            anchor_height: 0.,
            anchor_center: None,
            min_top: f32::NEG_INFINITY,
            overlay_start: None,
            rubber: RubberBand {
                pointer: None,
                last: None,
                x: FollowSpring::rest(0.),
                y: FollowSpring::rest(0.),
            },
            press: FollowSpring::rest(1.),
            pressed: false,
            press_time: None,
            last: None,
            closing: true,
            active: false,
            tray: FollowSpring::rest(0.),
            corners: FollowSpring::rest(0.),
            effects: FollowSpring::rest(0.),
            opening_dip: FollowSpring::rest(0.),
            closing_dip: FollowSpring::rest(0.),
            lift: FollowSpring::rest(0.),
        }
    }
}

fn smooth(low: f32, high: f32, x: f32) -> f32 {
    let t = ((x - low) / (high - low)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

#[derive(Clone, Copy)]
struct Spring {
    omega: f32,
    damping: f32,
    threshold: f32,
}

impl Spring {
    const fn new(omega: f32, damping: f32, threshold: f32) -> Self {
        Self {
            omega,
            damping,
            threshold,
        }
    }

    // The underdamped spring ends when its displacement envelope reaches the
    // visibility threshold. Passing through the target is not enough.
    fn settled(self, axis: FollowSpring, target: f32) -> bool {
        let delta = axis.position - target;
        let rate = axis.velocity / self.omega + self.damping * delta;
        if self.damping == 1. {
            return delta.abs() <= self.threshold && rate.abs() <= self.threshold;
        }
        delta * delta + rate * rate / (1. - self.damping * self.damping)
            <= self.threshold * self.threshold
    }

    fn advance(self, axis: &mut FollowSpring, target: f32, dt: f32) {
        advance_axis(axis, target, dt, self.omega, self.damping);
        if self.settled(*axis, target) {
            *axis = FollowSpring::rest(target);
        }
    }
}

const TRAY: Spring = Spring::new(20., 0.754, 0.001);
const CORNER: Spring = Spring::new(18., 0.75, 0.003);
const QUICK_SETTLE: Spring = Spring::new(TAU / 0.16, 1., 0.0005);
const PRESS_DOWN: Spring = Spring::new(TAU / 0.22, 0.62, 0.0005);
const PRESS_RELEASE: Spring = Spring::new(TAU / 0.38, 0.62, 0.0005);

const OPEN_PEAK: f32 = 0.098;
const CLOSE_PEAK: f32 = 0.072;
const LIFT_PEAK: f32 = 0.176;

// Compose samples the damped oscillator at the frame timestamp. Integrating the
// impulse in discrete steps loses peak height, especially after the power curve.
fn advance_axis(axis: &mut FollowSpring, end: f32, dt: f32, omega: f32, damping: f32) {
    let decay = omega * damping;
    let phase = omega * (1. - damping * damping).sqrt();
    let (sin_t, cos) = if phase == 0. {
        (dt, 1.)
    } else {
        let (sin, cos) = (phase * dt).sin_cos();
        (sin / phase, cos)
    };
    let factor = (-decay * dt).exp();
    let delta = axis.position - end;
    let v = axis.velocity;
    axis.position = end + factor * (delta * cos + (v + decay * delta) * sin_t);
    axis.velocity = factor * (v * cos - (decay * v + omega * omega * delta) * sin_t);
}

fn kick(axis: &mut FollowSpring, peak: f32, remaining: f32) {
    if remaining == 0. {
        return;
    }
    let speed = E / peak * remaining * (1. - axis.position);
    axis.velocity = axis.velocity.max(speed);
}

// A rounded rectangle's farthest inner corner limits how far its outline can
// bulge when one surface almost contains the other. dx/dy are center distances.
fn inside_gap(dx: f32, dy: f32, dw: f32, dh: f32, radius: f32) -> f32 {
    let x = dx + dw * 0.5 + radius;
    let y = dy + dh * 0.5 + radius;
    radius - x.max(0.).hypot(y.max(0.)) - x.max(y).min(0.)
}

impl Morph {
    pub(super) fn cover_anchor(&mut self) {
        self.cover.get_or_insert_with(Default::default);
    }

    pub(super) fn begin_overlay(&mut self) {
        self.overlay_start = Some(OverlayStart::default());
        self.rubber.last = None;
        self.rubber.x = FollowSpring::rest(0.);
        self.rubber.y = FollowSpring::rest(0.);
    }

    /// All coordinates are relative to the final, unstretched menu's top left.
    pub(super) fn set_view(
        &mut self,
        center_x: f32,
        center_y: f32,
        min_top: f32,
        pointer: Option<(f32, f32)>,
    ) {
        self.anchor_center = Some((center_x, center_y));
        self.min_top = min_top;
        self.rubber.pointer = pointer;
    }

    pub(super) fn set_anchor(&mut self, width: f32, height: f32) {
        self.anchor_width = width;
        self.anchor_height = height;
    }

    // The trigger can render before the popup for a given frame. Sampling it must
    // never move the tray clock past a pending close deadline.
    fn press_at(&self, now: Instant, reduced: bool) -> FollowSpring {
        let Some(start) = self.press_time else {
            return FollowSpring::rest(1.);
        };
        let (target, spring) = if self.pressed {
            (1.06, PRESS_DOWN)
        } else {
            (1., PRESS_RELEASE)
        };
        if reduced {
            return FollowSpring::rest(target);
        }
        let mut axis = self.press;
        let dt = now.saturating_duration_since(start).as_secs_f32();
        spring.advance(&mut axis, target, dt);
        axis
    }

    pub(super) fn press_scale(&self, now: Instant, reduced: bool) -> f32 {
        self.press_at(now, reduced).position
    }

    pub(super) fn set_pressed(&mut self, now: Instant, down: bool, reduced: bool) {
        if self.press_time.is_some_and(|last| now < last) || self.pressed == down {
            return;
        }
        self.press = self.press_at(now, reduced);
        self.pressed = down;
        self.press_time = Some(now);
        if reduced {
            self.press = self.press_at(now, true);
        }
    }

    fn target(&self) -> f32 {
        if self.closing { 0. } else { 1. }
    }

    fn finish(&mut self) {
        self.active = false;
        self.tray = FollowSpring::rest(self.target());
        self.corners = self.tray;
        self.effects = self.tray;
        self.reset_impulses();
    }

    fn reset_impulses(&mut self) {
        self.opening_dip = FollowSpring::rest(0.);
        self.closing_dip = FollowSpring::rest(0.);
        self.lift = FollowSpring::rest(0.);
    }

    fn retarget(&mut self, closing: bool) {
        self.closing = closing;
        let remaining = (self.target() - self.tray.position).abs().min(1.);
        if closing {
            kick(&mut self.closing_dip, CLOSE_PEAK, remaining);
            kick(&mut self.lift, LIFT_PEAK, remaining);
        } else {
            kick(&mut self.opening_dip, OPEN_PEAK, remaining);
        }
    }

    fn step(&mut self, dt: f32) {
        if self.closing {
            let drop = Spring::new(165_f32.sqrt(), 0.8, 0.005);
            drop.advance(&mut self.tray, 0., dt);
            drop.advance(&mut self.corners, 0., dt);
            QUICK_SETTLE.advance(&mut self.effects, 0., dt);
        } else {
            // Start the corner response only after a rendered tray reaches 38%.
            if self.tray.position >= 0.38 || self.corners != FollowSpring::rest(0.) {
                CORNER.advance(&mut self.corners, 1., dt);
            }
            TRAY.advance(&mut self.tray, 1., dt);
            TRAY.advance(&mut self.effects, 1., dt);
        }
        if self.tray == FollowSpring::rest(self.target()) {
            self.reset_impulses();
        } else {
            Spring::new(1. / OPEN_PEAK, 1., 0.01).advance(&mut self.opening_dip, 0., dt);
            Spring::new(1. / CLOSE_PEAK, 1., 0.01).advance(&mut self.closing_dip, 0., dt);
            Spring::new(1. / LIFT_PEAK, 1., 0.01).advance(&mut self.lift, 0., dt);
        }
    }

    pub(super) fn is_closed(&self) -> bool {
        self.closing && !self.active
    }

    /// Called at the input event or delayed close deadline, including changes of
    /// direction that happen between two paints. Repeated samples are idempotent.
    pub(super) fn set_closing(&mut self, now: Instant, closing: bool, reduced: bool) {
        let last = self.last.unwrap_or(now);
        if now < last {
            return;
        }
        self.last = Some(now);
        let waiting = self.overlay_start.is_some();
        if closing || reduced {
            self.overlay_start = None;
        }
        if let Some(clock) = &mut self.cover {
            let dt = if waiting {
                0.
            } else {
                now.duration_since(last).as_secs_f32()
            };
            self.active = clock.advance(dt, closing, reduced || (waiting && closing));
            self.closing = closing;
            return;
        }
        if reduced || (waiting && closing) {
            self.closing = closing;
            self.finish();
            return;
        }

        // Sample the old trajectory before applying the new impulse. Preserve
        // position and velocity even when reversing before the first paint.
        if self.active && self.overlay_start.is_none() && now > last {
            self.step(now.duration_since(last).as_secs_f32());
        }
        if self.closing != closing {
            self.retarget(closing);
        }

        let end = self.target();
        self.active = [self.tray, self.corners, self.effects]
            .iter()
            .any(|axis| *axis != FollowSpring::rest(end));
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn frame(
        &mut self,
        now: Instant,
        closing: bool,
        reduced: bool,
        up: bool,
        width: f32,
        height: f32,
        scale: f32,
    ) -> Frame {
        self.set_closing(now, closing, reduced);
        if self
            .overlay_start
            .as_mut()
            .is_some_and(|start| start.ready(now))
        {
            self.overlay_start = None;
        }
        let p = self.tray.position.max(0.);
        let settled = p.min(1.);
        let effects = self.effects.position.clamp(0., 1.);
        let fade = smooth(0., 0.16, settled - effects) * (1. - smooth(0.14, 0.32, effects));

        // Anchor placement and hit testing use the resting bounds. The outlined
        // chip, its label and the embedded seed share a center-scaled visual rect.
        let scale = scale.max(1e-3);
        let gap = logical::SPACE_S2 * scale;
        let resting_h = if self.anchor_height > 0. {
            self.anchor_height
        } else {
            logical::METRIC_SETTINGS_PICKER * scale
        };
        let resting_w = if self.anchor_width > 0. {
            self.anchor_width
        } else {
            resting_h
        };
        let press = self.press_at(now, reduced);
        let anchor_scale = press.position;
        let anchor_width = resting_w * anchor_scale;
        let anchor_height = resting_h * anchor_scale;
        let anchor_radius = anchor_width.min(anchor_height) * 0.5;
        let default_y = if up {
            height + gap + resting_h * 0.5
        } else {
            -gap - resting_h * 0.5
        };
        let (center_x, center_y) = self
            .anchor_center
            .unwrap_or((width - resting_w * 0.5, default_y));
        let anchor_x = center_x - anchor_width * 0.5;
        let anchor_y = center_y - anchor_height * 0.5;
        if let Some(clock) = self.cover {
            if closing {
                self.rubber.pointer = None;
            }
            let pulling = self.rubber.step(now, width, height, up, scale, reduced);
            let pressing = press != FollowSpring::rest(if self.pressed { 1.06 } else { 1. });
            return clock.frame(
                [center_x, center_y, anchor_width.min(anchor_height)],
                [width, height],
                scale,
                [self.rubber.x.position, self.rubber.y.position],
                self.active || pressing || pulling,
            );
        }
        let seed = (logical::METRIC_PICKER_SEED * scale).min(anchor_radius * 2.);
        let left = anchor_x + seed * 0.5;
        let right = anchor_x + anchor_width - seed * 0.5;
        let start_x = (width * 0.5).clamp(left, right.max(left));
        let toward = if height * 0.5 >= center_y { 1. } else { -1. };
        let start_y = center_y + toward * (anchor_height - seed) * 0.5;
        let to_card = height * 0.5 - start_y;
        let distance = to_card.abs() / scale;
        let open_depth = (distance / 30.).min(1.) * 23. + 0.124 * distance;
        let close_depth = (0.21 * distance).min(22.);
        let open = self.opening_dip.position.clamp(0., 1.).powf(3.3);
        let close = self.closing_dip.position.clamp(0., 1.).powf(2.4);
        let dip = open_depth * open + close_depth * close;

        let start_scale = 0.41 * seed / width.max(1.);
        let factor = p + (1. - p) * start_scale;
        let base_height = width * (1. - p) + height * p;
        let w = width * factor;
        let h = (base_height * factor).max(0.);
        let radius =
            logical::RADIUS_PICKER_MENU * scale + width * 0.48 * (1. - self.corners.position);
        let dy = to_card * (p - 1.) + scale * dip * to_card.signum();

        let x = (start_x - width * 0.5) * (1. - p) + (width - w) * 0.5;
        let y = (height - h) * 0.5 + dy;
        let (y, h) = if self.min_top <= 0.5 && y < self.min_top {
            (self.min_top, (y + h - self.min_top).max(0.))
        } else {
            (y, h)
        };
        let radius = (radius * factor).clamp(0., w.min(h) * 0.5);
        let lift = self.lift.position.clamp(0., 1.).powf(4.9);
        let absorbed = (1. - smooth(0., 0.025, settled)) * (1. - smooth(0., 0.48, lift));
        let opacity = 1. - absorbed;

        if closing {
            self.rubber.pointer = None;
        }
        let pulling = self.rubber.step(now, width, height, up, scale, reduced);
        let pull_x = self.rubber.x.position * settled;
        let pull_y = self.rubber.y.position * settled;
        let x = x + pull_x * 0.6 + pull_x.min(0.) * 0.4 + pull_y.abs() * 0.08;
        let y = y + pull_y * 0.6 + pull_y.min(0.) * 0.4 + pull_x.abs() * 0.08;
        let w = w + pull_x.abs() * 0.4 - pull_y.abs() * 0.16;
        let h = h + pull_y.abs() * 0.4 - pull_x.abs() * 0.16;

        let dx = (x + w * 0.5 - center_x).abs();
        let dy = (y + h * 0.5 - center_y).abs();
        let separation = (dx - (w + anchor_width) * 0.5)
            .max(0.)
            .hypot((dy - (h + anchor_height) * 0.5).max(0.));
        let near = (1. - smooth(0., gap, separation)) * smooth(0.82, 1., settled);
        let opening = smooth(0.02, 0.18, settled) * (1. - smooth(0.52, 0.88, settled));
        let fuse = logical::METRIC_PICKER_FUSE * scale * opening.max(near) * opacity;
        let chip_gap = inside_gap(dx, dy, w - anchor_width, h - anchor_height, anchor_radius);
        let tray_gap = inside_gap(
            dx,
            dy,
            anchor_width - w,
            anchor_height - h,
            radius.min(w.min(h) * 0.5),
        );
        let pressing = press != FollowSpring::rest(if self.pressed { 1.06 } else { 1. });

        Frame {
            anchor_x,
            anchor_y,
            anchor_width,
            anchor_height,
            anchor_radius,
            x: if reduced { 0. } else { x },
            y: if reduced { 0. } else { y },
            width: if reduced { width } else { w },
            height: if reduced { height } else { h },
            radius: if reduced {
                logical::RADIUS_PICKER_MENU * scale
            } else {
                radius
            },
            glyph: 1.,
            opacity,
            content: effects * (1. - fade),
            content_scale: if reduced { 1. } else { factor.clamp(0., 1.2) },
            tint: smooth(0., 0.32, settled),
            shadow: settled * opacity,
            neck: if reduced {
                0.
            } else {
                fuse.min(chip_gap.max(tray_gap).abs())
            },
            active: self.active || pressing || pulling,
            done: self.is_closed(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn sample(morph: &mut Morph, time: Instant, closing: bool, up: bool) -> Frame {
        morph.frame(time, closing, false, up, 232., 172., 1.)
    }

    #[test]
    fn a_fresh_overlay_waits_for_stable_frames_while_the_chip_grows() {
        let mut morph = Morph::default();
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        morph.set_anchor(100., 34.);
        morph.set_view(126., -25., -80., None);
        morph.begin_overlay();
        morph.set_pressed(start, true, false);
        morph.set_closing(start, false, false);
        let first = sample(&mut morph, at(15), false, false);
        let slow = sample(&mut morph, at(52), false, false);
        let stable = sample(&mut morph, at(68), false, false);
        assert_eq!((first.opacity, slow.opacity, stable.opacity), (0., 0., 0.));
        assert!(slow.anchor_width > first.anchor_width);
        assert!(stable.anchor_height > slow.anchor_height);
        assert_eq!(stable.anchor_radius, stable.anchor_height * 0.5);
        assert_eq!(stable.anchor_x + stable.anchor_width * 0.5, 126.);
        assert_eq!(stable.anchor_y + stable.anchor_height * 0.5, -25.);
        assert!(sample(&mut morph, at(84), false, false).opacity > 0.);
    }

    #[test]
    fn close_during_overlay_setup_never_flashes_a_tray() {
        let mut morph = Morph::default();
        let start = Instant::now();
        morph.begin_overlay();
        sample(&mut morph, start, false, false);
        let end = sample(&mut morph, start + Duration::from_millis(12), true, false);
        assert!(end.done);
        assert_eq!((end.content, end.opacity), (0., 0.));
        assert_eq!(morph.opening_dip, FollowSpring::rest(0.));
    }

    #[test]
    fn pressure_reverses_with_velocity_without_advancing_the_close_deadline() {
        let mut morph = Morph::default();
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        morph.set_pressed(start, true, false);
        sample(&mut morph, start, false, false);
        let held = morph.press_at(at(62), false);
        assert!(held.position > 1. && held.velocity > 0.);
        morph.set_pressed(at(62), false, false);
        let released = morph.press_at(at(62), false);
        assert!((held.position - released.position).abs() < 1e-6);
        assert_eq!(held.velocity, released.velocity);
        assert!(morph.press_scale(at(70), false) > held.position);
        let falling = morph.press_at(at(150), false);
        assert!(falling.velocity < 0.);
        morph.set_pressed(at(150), true, false);
        assert_eq!(falling.velocity, morph.press_at(at(150), false).velocity);
        assert!(morph.press_scale(at(310), false) > 1.06);
        morph.set_closing(at(170), true, false);
        assert_eq!(morph.last, Some(at(170)));
        assert!(morph.closing);
    }

    #[test]
    fn top_clamp_preserves_the_bottom_and_rubber_pull_returns_to_rest() {
        let mut morph = Morph::default();
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        morph.set_anchor(90., 34.);
        sample(&mut morph, start, false, true);
        let raw = sample(&mut morph, at(160), false, true);
        assert!(raw.y < 0.);
        morph.set_view(187., 197., 0., None);
        let clamped = sample(&mut morph, at(160), false, true);
        assert_eq!(clamped.y, 0.);
        assert_eq!(clamped.height, raw.y + raw.height);
        sample(&mut morph, at(900), false, true);
        morph.set_view(187., 197., 0., Some((110., 232.)));
        for ms in (916..1900).step_by(16) {
            sample(&mut morph, at(ms), false, true);
        }
        let pulled = sample(&mut morph, at(1900), false, true);
        let pull = RubberBand::target(232., 172., 72.) * 0.4;
        assert!((pulled.y - pull * 0.6).abs() < 0.001);
        assert!((pulled.height - 172. - pull * 0.4).abs() < 0.001);
        assert!(pulled.width < 232. && pulled.height > 172.);
        assert_eq!(pulled.content_scale, 1.);
        morph.set_view(187., 197., 0., None);
        assert!(sample(&mut morph, at(1916), false, true).active);
        for ms in (1932..3000).step_by(16) {
            sample(&mut morph, at(ms), false, true);
        }
        let rest = sample(&mut morph, at(3000), false, true);
        assert!(!rest.active);
        assert_eq!(
            (rest.x, rest.y, rest.width, rest.height),
            (0., 0., 232., 172.)
        );
    }

    #[test]
    fn seed_stays_in_the_chip_and_vertical_motion_mirrors() {
        let now = Instant::now();
        let mut down = Morph::default();
        let mut up = Morph::default();
        for morph in [&mut down, &mut up] {
            morph.set_anchor(90., 34.);
        }
        let start = sample(&mut down, now, false, false);
        assert!(start.active && !start.done);
        assert_eq!(start.opacity, 0.);
        assert!(start.x >= 232. - 90. && start.x + start.width <= 232.);
        assert!(start.y >= -42. && start.y + start.height <= -8.);

        for ms in [0, 45, 110, 200, 400, 900] {
            let time = now + Duration::from_millis(ms);
            let a = sample(&mut down, time, false, false);
            let b = sample(&mut up, time, false, true);
            assert!((a.y + b.y + a.height - 172.).abs() < 0.001);
            assert_eq!(a.width, b.width);
            assert!(a.radius <= a.width.min(a.height) * 0.5);
        }
        let end = sample(&mut down, now + Duration::from_secs(1), false, false);
        assert_eq!((end.x, end.y, end.width, end.height), (0., 0., 232., 172.));
        assert_eq!(end.radius, logical::RADIUS_PICKER_MENU);
        assert_eq!((end.opacity, end.content), (1., 1.));
        assert!(!end.active && !end.done);
    }

    #[test]
    fn five_rows_scale_with_the_tray_then_overshoot_together() {
        // Mochi picker-study frames 40, 41 and 46, in physical pixels.
        let now = Instant::now();
        let mut morph = Morph::default();
        morph.set_anchor(71., 34.);
        let mut pose = |ms| {
            let time = now + Duration::from_millis(ms);
            morph.frame(time, false, false, true, 232., 276., 1.)
        };
        let start = pose(0);
        assert_eq!((start.tint, start.shadow, start.neck), (0., 0., 0.));

        let growing = pose(50);
        assert!((growing.width - 79.).abs() < 1.);
        assert!((growing.height - 83.).abs() < 1.);
        assert!(growing.neck > 0. && growing.tint < 1.);
        assert!(growing.shadow < growing.opacity);
        let halfway = pose(75);
        assert!((halfway.width - 126.).abs() < 1.);
        assert!((halfway.content_scale * 52. - 28.).abs() < 1.);
        assert_eq!(halfway.tint, 1.);

        let rebound = pose(240);
        assert!((rebound.width - 238.).abs() < 1.);
        assert!(rebound.content_scale > 1.);
        assert_eq!(rebound.neck, 0.);
    }

    #[test]
    fn closing_blends_the_last_visible_frames_into_the_chip() {
        let now = Instant::now();
        let mut morph = Morph::default();
        morph.set_anchor(90., 34.);
        morph.frame(now, false, true, false, 232., 172., 1.);
        let start = sample(&mut morph, now, true, false);
        assert_eq!((start.tint, start.shadow, start.neck), (1., 1., 0.));
        let closing = sample(&mut morph, now + Duration::from_millis(220), true, false);
        assert!(closing.tint < 0.5 && closing.shadow < 0.15);
        assert!(closing.neck > 0.);
        assert!(closing.content < 0.01);
    }

    #[test]
    fn interruption_preserves_geometry_and_closing_waits_for_the_spring() {
        let now = Instant::now();
        let mut morph = Morph::default();
        sample(&mut morph, now, false, false);
        let time = now + Duration::from_millis(90);
        let opening = sample(&mut morph, time, false, false);
        let reversing = sample(&mut morph, time, true, false);
        assert_eq!(opening.width, reversing.width);
        assert_eq!(opening.y, reversing.y);
        assert_eq!(opening.content, reversing.content);
        assert!(reversing.active && !reversing.done);

        let retreat = sample(&mut morph, time + Duration::from_millis(120), true, false);
        assert!(retreat.content < retreat.opacity);
        let end = sample(&mut morph, time + Duration::from_secs(1), true, false);
        assert!(end.done && !end.active);
        assert_eq!((end.content, end.opacity), (0., 0.));
    }

    #[test]
    fn a_fast_tap_and_reopen_are_seen_even_between_paints() {
        let mut morph = Morph::default();
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        morph.set_closing(start, false, false);
        morph.set_closing(at(18), true, false);
        assert!(!morph.is_closed());
        assert!(morph.tray.position > 0. && morph.tray.velocity > 0.);
        morph.set_closing(at(42), false, false);
        let first = sample(&mut morph, at(50), false, false);
        assert!(first.active && !first.done && first.content > 0.);

        let previous = morph.tray;
        morph.set_closing(at(18), true, false);
        assert!(!morph.closing);
        assert_eq!(previous, morph.tray);
        assert_eq!(first.width, sample(&mut morph, at(50), false, false).width);
    }

    #[test]
    fn repeated_reversals_preserve_each_axis_and_do_not_dismiss_the_reopened_menu() {
        let mut morph = Morph::default();
        morph.set_anchor(72., 34.);
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        sample(&mut morph, start, false, false);
        let mut closing = false;
        for ms in [74, 155, 188, 309, 321, 362, 438, 500] {
            let time = at(ms);
            let before = sample(&mut morph, time, closing, false);
            let axes = (morph.tray, morph.corners, morph.effects);
            closing = !closing;
            morph.set_closing(time, closing, false);
            let after = sample(&mut morph, time, closing, false);
            assert_eq!(axes, (morph.tray, morph.corners, morph.effects));
            assert_eq!((before.x, before.y), (after.x, after.y));
            assert_eq!((before.width, before.height), (after.width, after.height));
            assert_eq!(
                (before.radius, before.content),
                (after.radius, after.content)
            );
            assert_eq!((before.opacity, before.neck), (after.opacity, after.neck));
            assert!(after.active && !after.done);
        }

        let end = sample(&mut morph, at(1700), false, false);
        assert!(!end.active && !end.done);
        assert_eq!((end.width, end.height, end.content), (232., 172., 1.));
        morph.set_closing(at(1800), true, false);
        assert!(sample(&mut morph, at(2900), true, false).done);
        morph.set_closing(at(2900), false, false);
        assert!(!morph.is_closed());
    }

    #[test]
    fn reopening_in_the_middle_of_a_close_keeps_the_inward_velocity() {
        let mut morph = Morph::default();
        let start = Instant::now();
        morph.set_closing(start, false, true);
        morph.set_closing(start, true, false);
        let time = start + Duration::from_millis(120);
        let closed_partway = sample(&mut morph, time, true, true);
        let speed = morph.tray.velocity;
        assert!(speed < 0.);
        morph.set_closing(time, false, false);
        assert_eq!(morph.tray.velocity, speed);
        let inward = sample(&mut morph, time + Duration::from_millis(1), false, true);
        assert!(inward.width < closed_partway.width);
        let outward = sample(&mut morph, time + Duration::from_millis(120), false, true);
        assert!(outward.width > closed_partway.width);
        assert!(outward.content > closed_partway.content);
        assert!(!outward.done);
    }

    #[test]
    fn reduced_motion_snaps_both_ways_at_the_current_density() {
        let mut morph = Morph::default();
        let now = Instant::now();
        let open = morph.frame(now, false, true, false, 464., 344., 2.);
        assert_eq!(open.radius, logical::RADIUS_PICKER_MENU * 2.);
        assert_eq!(open.width, 464.);
        assert!(!open.active && !open.done);
        let closed = morph.frame(now, true, true, false, 464., 344., 2.);
        assert_eq!(closed.opacity, 0.);
        assert_eq!(
            (closed.width, closed.height, closed.content_scale),
            (464., 344., 1.)
        );
        assert!(!closed.active && closed.done);
    }
}
