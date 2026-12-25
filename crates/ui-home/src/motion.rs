//! Camera motion is advanced in elapsed time, independent of the render cadence.
use crate::terrain::{Camera, Shot};
pub use bamboo_design::design_system::spring_progress as rise;
use bamboo_design::design_system::{spring_phase, spring_step};
use std::f32::consts::PI;

pub const SCENE_DURATION: std::time::Duration =
    std::time::Duration::from_millis(if cfg!(target_os = "android") {
        460
    } else {
        320
    });

pub(crate) const PREVIEW_GAIN: f32 = if cfg!(target_os = "android") {
    1.
} else {
    0.82
};

pub const MIN_ZOOM: f32 = 0.65;
pub const MAX_ZOOM: f32 = 12.;
const MIN_TILT: f32 = 0.075;
const MAX_TILT: f32 = 1.26;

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
    pub(crate) const HEIGHT_GAIN: f32 = 1.12;

    pub fn span(self) -> f32 {
        self.width.min(Self::HEIGHT_GAIN * self.height).max(1.)
    }

    pub(crate) fn project_into(self, area: Self) -> (Self, f32, [f32; 2]) {
        let [x, y] = self.center();
        let [u, v] = area.center();
        let offset = [(x - u) / area.width, (y - v) / area.height];

        (area, self.span() / area.span(), offset)
    }

    pub fn center(self) -> [f32; 2] {
        [self.x + self.width * 0.5, self.y + self.height * 0.5]
    }

    /// The library centers its island between the window edge and the cards.
    /// The home-sized image can extend past both edges of that space.
    pub(crate) fn left_rail(self) -> Self {
        let center = self.center()[0];
        let half = center.min(self.width * 0.5);

        Self {
            x: center - half,
            width: half * 2.,
            ..self
        }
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

    fn physical_size(self, scale: f32) -> [f32; 2] {
        let extent = |origin: f32, length: f32| {
            if cfg!(target_os = "android") {
                ((origin + length) * scale).round() - (origin * scale).round()
            } else {
                // GPUI snaps explicit lengths before layout, with half pixels toward zero.
                // Translating the same image must never change its number of texels.
                (length * scale - 0.5).ceil()
            }
        };

        [extent(self.x, self.width), extent(self.y, self.height)].map(|n| n.max(1.))
    }

    pub fn buffer(self, scale: f32) -> [u32; 2] {
        let [w, h] = self.physical_size(scale);
        let shrink = (2_600_000. / (w * h)).sqrt().min(4096. / w.max(h)).min(1.);

        [w, h].map(|extent| (extent * shrink).round().max(1.) as u32)
    }

    /// Fit within half of GPUI's default 1024x1024 atlas so consecutive frames
    /// ping-pong in one texture without per-frame GPU image allocation.
    pub fn buffer_pingpong(self, scale: f32) -> [u32; 2] {
        let [w, h] = self.physical_size(scale);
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
        if !cfg!(target_os = "android") {
            return self.from + (f32::from(self.full) - self.from) * spring_phase(self.elapsed);
        }
        if self.full {
            self.from + (1. - self.from) * spring_phase(self.elapsed)
        } else {
            self.from * (1. - spring_phase((self.elapsed - 0.14) / 0.86))
        }
    }

    /// The shelf may return as the last part of the zoom settles into the home slot.
    pub(crate) fn home_visibility(&self) -> f32 {
        let tail = if cfg!(target_os = "android") {
            0.16
        } else {
            0.08
        };
        (1. - self.amount() / tail).clamp(0., 1.)
    }

    pub fn moving(&self) -> bool {
        self.elapsed < 1.
    }

    pub fn advance(&mut self, dt: f32, home: Slot, full: Slot) -> (Slot, f32, [f32; 2]) {
        let duration = if !cfg!(target_os = "android") {
            SCENE_DURATION.as_secs_f32()
        } else if self.full {
            0.64
        } else {
            0.77
        };
        self.elapsed = (self.elapsed + dt / duration).min(1.);

        if !self.full && !self.moving() {
            return (home, 1., [0.; 2]);
        }

        let t = 1. - self.amount();
        let [x, y] = home.center();
        let [a, b] = full.center();
        let mut shift = [(x - a) / full.width * t, (y - b) / full.height * t];
        if !cfg!(target_os = "android") {
            shift[0] -= (x - a) / full.width * 0.6 * t * (1. - t);
        }
        let gain = PREVIEW_GAIN + (home.span() / full.span() - PREVIEW_GAIN) * t;
        (full, gain, shift)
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

    pub(crate) fn constrain_overview(&mut self, slot: Slot, phone: bool) {
        let rail = slot.left_rail();
        let room = [rail.width * 0.5, rail.height * 0.5];
        let span = slot.span();
        // Keep the zoom and pan limits in sync with the tighter phone projection.
        let extent = if phone {
            crate::terrain::PHONE_EXTENT.map(|length| length * span * 0.5)
        } else {
            [0.485 * span, 0.425 * span]
        };
        let limit = (room[0] / extent[0]).min(room[1] / extent[1]).max(1.);

        for camera in [&mut self.goal, &mut self.current] {
            if camera.weights != [0.; 3] {
                continue;
            }

            camera.zoom = camera.zoom.clamp(0.75, limit);
            for (i, size) in [slot.width, slot.height].into_iter().enumerate() {
                let bound = (room[i] - extent[i] * camera.zoom).max(0.) / size;
                camera.pan[i] = camera.pan[i].clamp(-bound, bound);
            }
        }
    }

    pub fn framing_overview(&self) -> bool {
        self.shot == Shot::Panorama && self.goal.zoom == 1. && self.goal.pan == [0.; 2]
    }

    fn camera_duration(full: bool) -> f32 {
        if !cfg!(target_os = "android") {
            SCENE_DURATION.as_secs_f32()
        } else if full {
            1.04
        } else {
            0.73
        }
    }

    /// Use the page clock for camera travel even if the worker skips frames.
    pub(crate) fn camera_step(&self, phase: f32, dt: f32, full: bool) -> f32 {
        if self.flight >= 1. {
            dt
        } else {
            (phase - self.flight).max(0.) * Self::camera_duration(full)
        }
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

    pub(crate) fn can_look(&self) -> bool {
        !self.manual && !self.spin && !self.frozen && self.flight == 1.
    }

    pub fn look(&mut self, relative: [f32; 2]) {
        self.look_angles([relative[0] * 0.19, relative[1] * 0.086]);
    }

    pub(crate) fn look_angles(&mut self, angles: [f32; 2]) {
        if self.can_look() {
            // Repeated pointer presses can make the current lean the new resting pose.
            // Keep the camera above the horizon even after those interruptions.
            let pitch = angles[1].clamp(MIN_TILT - self.goal.tilt, MAX_TILT - self.goal.tilt);
            self.parallax = [angles[0], pitch];
        }
    }

    #[cfg(any(target_os = "android", test))]
    pub(crate) fn clear_look(&mut self) {
        // Drop the sensor's velocity as well. Otherwise the slower return spring
        // can continue in the old direction after a modal or route takes over.
        self.parallax = [0.; 2];
        self.look_speed = [0.; 2];
    }

    pub fn stop(&mut self) {
        let preview = cfg!(target_os = "android") && self.can_look();
        self.spin = false;
        self.velocity = 0.;
        self.parallax = [0.; 2];
        self.look_speed = [0.; 2];
        // Merely touching the phone must not commit a temporary lean to the
        // resting camera. A real drag takes over from the displayed pose below.
        if !preview {
            self.goal.yaw = self.current.yaw;
            self.goal.tilt = self.current.tilt;
        }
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
        self.goal.tilt = (self.current.tilt + dy * 2. / radius).clamp(MIN_TILT, MAX_TILT);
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
            let excess = (next - 1.).max(0.);
            let bound = if !cfg!(target_os = "android") && self.shot == Shot::Panorama && !direct {
                // Bring the overview back to center when zooming out at a different cursor.
                0.455 * excess
            } else {
                0.16 + 0.455 * excess
            };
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
        self.flight = (self.flight + dt / Self::camera_duration(full)).min(1.);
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
                if cfg!(target_os = "android") {
                    0.34
                } else {
                    0.46
                },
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
        let turn = if !cfg!(target_os = "android") && done < 1. {
            SCENE_DURATION.as_secs_f32()
        } else if cfg!(target_os = "android") && parallax != [0.; 2] {
            // The rotation vector already has a low-pass filter.
            0.12
        } else {
            0.47
        };
        let pin = cfg!(target_os = "android") && holding && !full && !locked && self.can_look();
        let look = |a, b, v: &mut f32| {
            if pin {
                a
            } else {
                spring_step(a, v, b, dt, turn)
            }
        };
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

    #[cfg(not(target_os = "android"))]
    #[test]
    fn library_gestures_move_the_overview_within_the_left_rail() {
        let slot = Slot {
            x: -105.6,
            y: 273.57,
            width: 707.2,
            height: 442.86,
        };
        let rail = slot.left_rail();
        assert_eq!(slot.buffer(1.), [707, 443]);
        assert_eq!(rail.x, 0.);
        assert!((rail.width - 496.).abs() < 0.001);

        let mut rig = Rig::default();
        rig.constrain_overview(slot, false);
        assert!(rig.framing_overview());

        rig.look([0.4, -0.3]);
        let preview = rig.advance(0.05, 0., false, false, false);
        assert_ne!(preview.yaw, Shot::Panorama.camera().yaw);

        rig.drag(45., 0., false, slot, 0.02);
        assert_ne!(rig.current.yaw, preview.yaw);
        rig.drag(40., -40., true, slot, 0.02);
        rig.constrain_overview(slot, false);
        assert!(rig.current.pan[0] > 0. && rig.current.pan[1] < 0.);

        for zoom in [0.01, 0.9, 1., 12.] {
            rig.magnify(zoom, [0.; 2], [1., 1.], true);
            rig.constrain_overview(slot, false);
            let camera = rig.current;
            let span = slot.span() * camera.zoom;
            let [x, y] = camera.pan;
            assert_eq!(camera.weights, [0.; 3]);
            assert!(x.abs() * slot.width + 0.485 * span <= rail.width * 0.5 + 0.001);
            assert!(y.abs() * slot.height + 0.425 * span <= rail.height * 0.5 + 0.001);
        }

        assert!(rig.zoom() > 1. && rig.zoom() < 1.1);
    }

    #[test]
    fn passive_input_does_not_change_the_resting_camera_or_keep_velocity_when_blocked() {
        let mut rig = Rig::default();
        let home = rig.current;
        for _ in 0..3 {
            rig.look_angles([0.21, 0.1]);
            let moving = rig.advance(0.03, 0., false, false, false);
            assert!(moving.yaw > home.yaw && moving.tilt > home.tilt);
            rig.clear_look();
            let returning = rig.advance(0.03, 0., false, false, false);
            assert!(returning.yaw < moving.yaw && returning.tilt < moving.tilt);
            assert_eq!(rig.advance(1., 0., false, false, false), home);
        }

        rig.frozen = true;
        rig.look_angles([0.2, 0.1]);
        rig.frozen = false;
        assert_eq!(rig.advance(1., 0., false, false, false), home);
    }

    #[test]
    fn camera_uses_the_route_phase_even_when_frames_are_skipped() {
        for full in [true, false] {
            let mut rig = Rig::default();
            rig.view(Shot::Fox);
            for phase in [0., 0.1, 0.23, 0.68, 0.97, 1.] {
                let dt = rig.camera_step(phase, 0.016, full);
                rig.advance(dt, 0., full, false, false);
                assert!((rig.flight - phase).abs() < 1e-5);
            }
            assert_eq!(rig.current.weights, Shot::Fox.camera().weights);
        }
    }

    #[test]
    fn interrupted_look_and_drag_stay_above_the_horizon() {
        let mut rig = Rig::default();
        let slot = Slot {
            width: 800.,
            height: 600.,
            ..Slot::default()
        };

        for _ in 0..20 {
            rig.look([0., -0.5]);
            let view = rig.advance(1., 0., false, false, false);
            assert!(view.viewer_dir(1.)[2] > 1e-4);
            rig.stop();
        }
        rig.drag(0., -720., false, slot, 0.02);
        for shot in Shot::ALL {
            rig.view(shot);
            for _ in 0..60 {
                let view = rig.advance(0.016, 0., true, false, false);
                assert!(view.viewer_dir(1.)[2] > 1e-4);
            }
        }
    }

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
