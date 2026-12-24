//! Camera motion is advanced in elapsed time, independent of the render cadence.
use crate::terrain::{Camera, Shot};
pub use bamboo_design::design_system::spring_progress as rise;
use bamboo_design::design_system::{spring_phase, spring_step};
use std::f32::consts::PI;

pub const MIN_ZOOM: f32 = 0.65;
pub const MAX_ZOOM: f32 = 12.;

fn nearest(angle: f32, next: f32) -> f32 {
    angle + (next - angle + PI).rem_euclid(2. * PI) - PI
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Slot {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Slot {
    pub fn span(self) -> f32 {
        self.width.min(1.12 * self.height).max(1.)
    }

    pub fn center(self) -> [f32; 2] {
        [self.x + self.width * 0.5, self.y + self.height * 0.5]
    }

    pub fn anchor(self, point: [f32; 2]) -> [f32; 2] {
        [point[0] / self.width - 0.5, point[1] / self.height - 0.5]
    }

    pub fn clip(self, [vw, vh]: [f32; 2]) -> Self {
        let x0 = self.x.clamp(0., vw);
        let y0 = self.y.clamp(0., vh);
        let x1 = (self.x + self.width).clamp(x0, vw);
        let y1 = (self.y + self.height).clamp(y0, vh);

        Self {
            x: x0,
            y: y0,
            width: (x1 - x0).max(1.),
            height: (y1 - y0).max(1.),
        }
    }

    pub fn buffer(self, scale: f32) -> [u32; 2] {
        // GPUI snaps the two corners independently. Keep the output grid aligned
        // with the actual destination to avoid a second resample by its atlas.
        let extent = |a: f32, length: f32| ((a + length) * scale).round() - (a * scale).round();
        let w = extent(self.x, self.width).max(1.);
        let h = extent(self.y, self.height).max(1.);
        let shrink = (2_600_000. / (w * h)).sqrt().min(4096. / w.max(h)).min(1.);

        [w, h].map(|extent| (extent * shrink).round().max(1.) as u32)
    }

    /// Fit within half of GPUI's default 1024x1024 atlas so consecutive frames
    /// ping-pong in one texture without per-frame GPU image allocation.
    pub fn buffer_pingpong(self, scale: f32) -> [u32; 2] {
        let extent = |a: f32, length: f32| ((a + length) * scale).round() - (a * scale).round();
        let w = extent(self.x, self.width).max(1.);
        let h = extent(self.y, self.height).max(1.);
        let shrink = (1024. / w).min(512. / h).min(1.);
        let mut out_w = (w * shrink).floor().max(1.) as u32;
        let out_h = (h * shrink).floor().clamp(1., 512.) as u32;

        if out_w >= 64 {
            out_w = (out_w / 64) * 64;
        }

        [out_w.min(1024), out_h]
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Reveal {
    from: f32,
    full: bool,
    elapsed: f32,
}

impl Default for Reveal {
    fn default() -> Self {
        Self {
            from: 0.,
            full: false,
            elapsed: 1.,
        }
    }
}

impl Reveal {
    pub(crate) fn settled(full: bool) -> Self {
        Self {
            from: f32::from(full),
            full,
            elapsed: 1.,
        }
    }

    pub fn change(&mut self, full: bool) {
        if self.full != full {
            self.from = self.amount();
            self.full = full;
            self.elapsed = 0.;
        }
    }

    fn amount(&self) -> f32 {
        if self.full {
            self.from + (1. - self.from) * spring_phase(self.elapsed)
        } else {
            self.from * (1. - spring_phase((self.elapsed - 0.14) / 0.86))
        }
    }

    pub fn moving(&self) -> bool {
        self.elapsed < 1.
    }

    pub fn advance(&mut self, dt: f32, home: Slot, full: Slot) -> (Slot, f32, [f32; 2]) {
        let duration = if self.full { 0.64 } else { 0.77 };
        self.elapsed = (self.elapsed + dt / duration).min(1.);

        if !self.full && !self.moving() {
            return (home, 1., [0.; 2]);
        }

        let t = 1. - self.amount();
        let [x, y] = home.center();
        let [a, b] = full.center();
        let shift = [(x - a) / full.width * t, (y - b) / full.height * t];
        (full, 1. + (home.span() / full.span() - 1.) * t, shift)
    }
}

pub struct Rig {
    current: Camera,
    goal: Camera,
    flight: f32,
    pub shot: Shot,
    pub spin: bool,
    pub frozen: bool,
    velocity: f32,
    look_speed: [f32; 2],
    zoom_speed: f32,
    parallax: [f32; 2],
    manual: bool,
}

impl Default for Rig {
    fn default() -> Self {
        Self {
            current: Shot::Panorama.camera(),
            goal: Shot::Panorama.camera(),
            flight: 1.,
            shot: Shot::Panorama,
            spin: false,
            frozen: false,
            velocity: 0.,
            look_speed: [0.; 2],
            zoom_speed: 0.,
            parallax: [0.; 2],
            manual: false,
        }
    }
}

impl Rig {
    pub fn view(&mut self, shot: Shot) {
        self.view_with(shot, None);
    }

    pub(crate) fn view_with(&mut self, shot: Shot, preset: Option<[f32; 3]>) {
        self.shot = shot;
        self.spin = false;
        self.manual = shot != Shot::Panorama;
        self.goal = shot.camera();
        if let Some([yaw, tilt, zoom]) = preset {
            self.goal.yaw = yaw;
            self.goal.tilt = tilt;
            self.goal.zoom = zoom;
        }
        self.goal.yaw = nearest(self.current.yaw, self.goal.yaw);
        self.velocity = 0.;
        self.flight = 0.;
        self.parallax = [0.; 2];
    }

    /// Start on the subject and drift in, without crossing the whole island first.
    pub(crate) fn arrive(&mut self, shot: Shot, preset: Option<[f32; 3]>) {
        self.view_with(shot, preset);
        self.current = self.goal;
        self.current.zoom *= 0.9;
    }

    pub fn zoom(&self) -> f32 {
        self.goal.zoom
    }

    pub fn moving(&self, full: bool) -> bool {
        let [x, y] = if self.frozen || full || self.manual {
            [0.; 2]
        } else {
            self.parallax
        };
        self.flight < 1.
            || (self.current.yaw - self.goal.yaw - x).abs() > 0.00018
            || (self.current.tilt - self.goal.tilt - y).abs() > 0.00018
            || self.current.zoom != self.goal.zoom
            || self.current.pan != self.goal.pan
            || self.spin && !self.frozen
            || self.velocity.abs() > 0.002
    }

    pub fn look(&mut self, relative: [f32; 2]) {
        if !self.manual && !self.spin && self.flight == 1. {
            self.parallax = [relative[0] * 0.19, relative[1] * 0.086];
        }
    }

    pub fn stop(&mut self) {
        self.spin = false;
        self.velocity = 0.;
        self.parallax = [0.; 2];
        self.look_speed = [0.; 2];
        self.goal.yaw = self.current.yaw;
        self.goal.tilt = self.current.tilt;
    }

    // Return actual angular speed, excluding panning and clamped tilt.
    pub fn drag(&mut self, dx: f32, dy: f32, pan: bool, slot: Slot, dt: f32) -> f32 {
        if pan {
            self.magnify(
                self.goal.zoom,
                [0.; 2],
                [dx / slot.width, dy / slot.height],
                true,
            );
            return 0.;
        }

        self.manual = true;
        self.parallax = [0.; 2];
        self.spin = false;
        let radius = slot.width.min(slot.height * 1.36).max(120.);
        let angle = dx * 3.85 / radius / self.current.zoom.max(1.).powf(0.38);
        self.velocity = (angle / dt.max(0.008)).clamp(-4., 4.);
        self.goal.yaw = self.current.yaw + angle;
        self.goal.tilt = (self.current.tilt + dy * 2. / radius).clamp(0.075, 1.26);
        let speed = angle.hypot(self.goal.tilt - self.current.tilt) / dt.max(0.008);
        self.current.yaw = self.goal.yaw;
        self.current.tilt = self.goal.tilt;
        speed
    }

    pub fn magnify(&mut self, next: f32, anchor: [f32; 2], pan: [f32; 2], direct: bool) {
        let next = next.clamp(MIN_ZOOM, MAX_ZOOM);
        let ratio = next / self.goal.zoom;
        self.manual = true;
        self.parallax = [0.; 2];
        self.goal.zoom = next;

        for k in 0..2 {
            let target = anchor[k] + (self.goal.pan[k] - anchor[k]) * ratio + pan[k];
            let bound = 0.16 + (next - 1.).max(0.) * 0.455;
            self.goal.pan[k] = target.clamp(-bound, bound);
        }
        if direct {
            self.zoom_speed = 0.;
            self.current.pan = self.goal.pan;
            self.current.zoom = self.goal.zoom;
        }
    }

    pub fn advance(
        &mut self,
        dt: f32,
        time: f32,
        full: bool,
        still: bool,
        holding: bool,
    ) -> Camera {
        let locked = still || self.frozen;
        if locked {
            self.velocity = 0.;
        } else if !holding {
            // Integrate only after lift-off. A stationary finger pins the camera.
            let decay = (-5.3 * dt).exp();
            self.goal.yaw += self.velocity * (1. - decay) / 5.3;
            self.velocity *= decay;
            if self.spin {
                self.goal.yaw += 0.24 * dt;
            }
        }

        let done = spring_phase(self.flight);
        let duration = if full { 1.04 } else { 0.73 };
        self.flight = (self.flight + dt / duration).min(1.);
        let flight = if self.flight == 1. || still {
            self.flight = 1.;
            1.
        } else {
            (spring_phase(self.flight) - done) / (1. - done).max(1e-6)
        };
        let mix = |a: f32, b: f32, t: f32| {
            if (a - b).abs() < 0.00004 || t >= 1. {
                b
            } else {
                a + (b - a) * t
            }
        };
        let old = self.current;
        let zoom = if self.flight < 1. || still || done < 1. {
            self.zoom_speed = 0.;
            mix(old.zoom.ln(), self.goal.zoom.ln(), flight).exp()
        } else {
            spring_step(
                old.zoom.ln(),
                &mut self.zoom_speed,
                self.goal.zoom.ln(),
                dt,
                0.34,
            )
            .exp()
            .clamp(MIN_ZOOM, MAX_ZOOM)
        };
        let remaining = self.goal.zoom - old.zoom;
        let t = if remaining.abs() < 0.0001 {
            flight
        } else {
            ((zoom - old.zoom) / remaining).clamp(0., 1.)
        };
        self.current.zoom = if (zoom - self.goal.zoom).abs() < 0.0005 {
            self.goal.zoom
        } else {
            zoom
        };
        self.current.pan = std::array::from_fn(|i| mix(old.pan[i], self.goal.pan[i], t));
        self.current.weights =
            std::array::from_fn(|i| mix(old.weights[i], self.goal.weights[i], flight));
        let parallax = if full || locked || self.manual {
            [0.; 2]
        } else {
            self.parallax
        };
        let look = |a, b, v: &mut f32| spring_step(a, v, b, dt, 0.47);
        self.current.yaw = look(
            old.yaw,
            self.goal.yaw + parallax[0],
            &mut self.look_speed[0],
        );
        self.current.tilt = look(
            old.tilt,
            self.goal.tilt + parallax[1],
            &mut self.look_speed[1],
        );
        let mut view = self.current;

        if !full && !locked && !self.manual && !self.spin {
            view.yaw += (time * 0.48).sin() * 0.026;
        }
        view
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn camera_impulse_only_measures_actual_rotation() {
        let slot = Slot {
            width: 800.,
            height: 600.,
            ..Slot::default()
        };
        let mut rig = Rig::default();

        assert_eq!(rig.drag(65., 65., true, slot, 0.02), 0.);
        assert!(rig.drag(42., 0., false, slot, 0.02) > 2.);
        assert!(rig.drag(0., 40., false, slot, 0.02) > 2.);

        rig.drag(0., 720., false, slot, 0.02);
        assert_eq!(rig.drag(0., 40., false, slot, 0.02), 0.);
    }
}
