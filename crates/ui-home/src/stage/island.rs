//! Device tilt affects the rendered camera only. Never feed it back into gesture targets.
use std::{
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

const STALE: Duration = Duration::from_millis(400);
const YAW: f32 = 0.38;
const PITCH: f32 = 0.19;

static VISIBILITY: OnceLock<fn(bool)> = OnceLock::new();
static LATEST: Mutex<Option<Pose>> = Mutex::new(None);

pub fn bind_island_motion(visible: fn(bool)) {
    let _ = VISIBILITY.set(visible);
}

#[derive(Clone, Copy)]
struct Pose {
    rotation: i32,
    q: [f32; 4],
    at: Instant,
    since: Instant,
}

pub fn island_pose(rotation: i32, q: [f32; 4]) {
    let valid = (0..=3).contains(&rotation) && (0.99..1.01).contains(&dot(q, q));
    let mut latest = LATEST.lock().unwrap();
    *latest = valid.then(|| {
        let at = Instant::now();
        // Detect a break at the source. A long drag can skip many valid samples.
        let since = latest
            .filter(|p| p.rotation == rotation && at.duration_since(p.at) < STALE)
            .map_or(at, |p| p.since);
        Pose {
            rotation,
            q,
            at,
            since,
        }
    });
}

fn dot(a: [f32; 4], b: [f32; 4]) -> f32 {
    a.into_iter().zip(b).map(|(a, b)| a * b).sum()
}

/// A continuous sensor has no pointer hit test. Only listen while the
/// interactive preview is actually on screen and owns the input surface.
#[derive(Clone, Copy)]
pub(super) struct Input {
    pub accepts_look: bool,
    pub settled: bool,
    pub covered: bool,
    pub manipulating: bool,
}

impl Input {
    pub(super) fn allowed(self) -> bool {
        self.accepts_look && self.settled && !self.covered && !self.manipulating
    }
}

#[derive(Default)]
pub(super) struct Tilt {
    enabled: bool,
    center: Option<Pose>,
    offset: [f32; 2],
}

impl Tilt {
    pub(super) fn enabled(&self) -> bool {
        self.enabled
    }

    pub(super) fn enable(&mut self, enabled: bool) {
        if self.enabled == enabled {
            return;
        }

        self.enabled = enabled;
        self.center = None;
        self.offset = [0.; 2];
        *LATEST.lock().unwrap() = None;
        if let Some(publish) = VISIBILITY.get() {
            publish(enabled);
        }
    }

    pub(super) fn sample(&mut self, dt: f32) -> [f32; 2] {
        if self.enabled {
            let pose = *LATEST.lock().unwrap();
            match pose.filter(|p| p.at.elapsed() < STALE) {
                Some(pose) => self.advance(pose, dt),
                None => {
                    self.center = None;
                    self.follow([0.; 2], dt);
                }
            }
        }
        self.offset
    }

    fn advance(&mut self, pose: Pose, dt: f32) {
        let center = self.center.get_or_insert(pose);
        let cosine = dot(center.q, pose.q);
        if center.rotation != pose.rotation || pose.since != center.since || cosine.abs() < 0.85 {
            *center = pose;
            self.follow([0.; 2], dt);
            return;
        }

        // q and -q describe the same attitude. Take the short arc in device coordinates.
        let q = pose.q.map(|v| v * cosine.signum());
        let [w, x, y, z] = q;
        let [a, b, c, d] = center.q;
        let dx = 2. * (a * x - b * w - c * z + d * y);
        let dy = 2. * (a * y - c * w - d * x + b * z);
        let roll = 2. * (a * z - d * w - b * y + c * x);

        // Android Surface.ROTATION_* describes the display relative to the natural axes.
        let [right, up] = match pose.rotation {
            1 => [dy, -dx],
            2 => [-dx, -dy],
            3 => [-dy, dx],
            _ => [dx, dy],
        };
        // A wrist turn usually mixes yaw and screen roll. Keep the response steep
        // near neutral, then ease into the limit instead of clipping normal turns.
        let response = |v: f32| v.signum() * ((v.abs() - 0.007).max(0.) / 0.235).tanh();
        let target = [YAW * response(up + 0.72 * roll), PITCH * response(right)];

        // Keep a deliberate lean visible. Track resting drift faster near neutral.
        let motion = dx.abs().max(dy.abs()).max(roll.abs());
        let settle_time = 1.5 + 4.5 * ((motion - 0.015) / 0.065).clamp(0., 1.);
        let settle = 1. - (-dt / settle_time).exp();
        let blended = std::array::from_fn(|i| center.q[i] + (q[i] - center.q[i]) * settle);
        let norm = dot(blended, blended).sqrt();
        center.q = blended.map(|v| v / norm);
        self.follow(target, dt);
    }

    pub(super) fn pan(&self, span: f32, width: f32, height: f32) -> [f32; 2] {
        // The phone fit re-centers the rotated bounds. Translate the projection
        // slightly as well, proportional to island size even in a wide viewport.
        [
            self.offset[0] / YAW * 0.032 * span / width.max(1.),
            self.offset[1] / PITCH * 0.019 * span / height.max(1.),
        ]
    }

    fn follow(&mut self, target: [f32; 2], dt: f32) {
        let follow = 1. - (-dt / 0.065).exp();
        for (offset, target) in self.offset.iter_mut().zip(target) {
            *offset += (target - *offset) * follow;
            if offset.abs() < 0.0001 && target == 0. {
                *offset = 0.;
            }
        }
    }
}

impl Drop for Tilt {
    fn drop(&mut self) {
        self.enable(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    static START: OnceLock<Instant> = OnceLock::new();

    fn pose(rotation: i32, x: f32, y: f32) -> Pose {
        Pose {
            rotation,
            q: [(1. - x * x - y * y).sqrt(), x, y, 0.],
            at: Instant::now(),
            since: *START.get_or_init(Instant::now),
        }
    }

    #[test]
    fn landscape_rotations_agree_in_screen_coordinates() {
        let mut offsets = Vec::new();
        for (rotation, x, y) in [
            (0, 0.1, 0.05),
            (1, -0.05, 0.1),
            (2, -0.1, -0.05),
            (3, 0.05, -0.1),
        ] {
            let mut tilt = Tilt::default();
            tilt.advance(pose(rotation, 0., 0.), 0.);
            tilt.advance(pose(rotation, x, y), 0.03);
            offsets.push(tilt.offset);
        }
        assert!(offsets[0][0] > 0. && offsets[0][1] > 0.);
        assert!(offsets.iter().all(|offset| *offset == offsets[0]));
    }

    #[test]
    fn ordinary_wrist_turns_move_the_camera_without_saturating() {
        let turn = |degrees: f32, axis: usize, frames: usize| {
            let mut tilt = Tilt::default();
            for frame in 0..=frames {
                let angle = degrees.to_radians() * (frame as f32 / 9.).min(1.) * 0.5;
                let mut device = pose(1, 0., 0.);
                device.q[0] = angle.cos();
                device.q[axis] = angle.sin();
                tilt.advance(device, 1. / 30.);
            }
            tilt
        };

        let mut previous = [0.; 2];
        for degrees in [5., 10., 15.] {
            let yaw = turn(degrees, 1, 15).offset[0].abs().to_degrees();
            let tilt = turn(degrees, 2, 15).offset[1].to_degrees();
            assert!(yaw > 6. && yaw > previous[0] + 3.);
            assert!(tilt > 3. && tilt > previous[1] + 1.5);
            previous = [yaw, tilt];
        }

        let roll = turn(10., 3, 15);
        assert!(roll.offset[0].to_degrees() > 8.);
        assert!(turn(10., 1, 60).offset[0].abs().to_degrees() > 9.);
        let wide = roll.pan(240., 640., 240.);
        let narrow = roll.pan(240., 320., 240.);
        assert!(wide[0] * 640. > 3.);
        assert_eq!(wide[0] * 640., narrow[0] * 320.);
    }

    #[test]
    fn quiet_motion_and_reversed_quaternion_sign_do_not_shift_the_camera() {
        let mut tilt = Tilt::default();
        tilt.advance(pose(1, 0.4, 0.3), 0.);
        let mut next = pose(1, 0.401, 0.3);
        next.q = next.q.map(|v| -v);
        tilt.advance(next, 0.03);
        assert_eq!(tilt.offset, [0.; 2]);
    }

    #[test]
    fn bounded_motion_settles_and_recalibrates_on_rotation_or_interruption() {
        let mut tilt = Tilt::default();
        tilt.advance(pose(1, 0., 0.), 0.);
        for _ in 0..1000 {
            tilt.advance(pose(1, 0.3, -0.3), 0.03);
            assert!(tilt.offset[0].abs() <= YAW && tilt.offset[1].abs() <= PITCH);
        }
        assert_eq!(tilt.offset, [0.; 2]);

        tilt.advance(pose(1, 0., 0.), 0.03);
        assert_ne!(tilt.offset, [0.; 2]);
        tilt.advance(pose(3, 0.1, 0.), 0.03);
        assert_eq!(tilt.center.unwrap().rotation, 3);
        let mut late = pose(3, 0., 0.);
        late.since = late.at;
        tilt.advance(late, 0.03);
        assert_eq!(tilt.center.unwrap().q, late.q);
        for _ in 0..30 {
            tilt.advance(late, 0.03);
        }
        assert_eq!(tilt.offset, [0.; 2]);
    }

    #[test]
    fn blocked_scenes_drop_input_and_restart_at_the_new_neutral_pose() {
        let open = Input {
            accepts_look: true,
            settled: true,
            covered: false,
            manipulating: false,
        };
        let mut tilt = Tilt::default();
        for blocked in [
            Input {
                accepts_look: false,
                ..open
            },
            Input {
                settled: false,
                ..open
            },
            Input {
                covered: true,
                ..open
            },
            Input {
                manipulating: true,
                ..open
            },
        ] {
            tilt.enable(open.allowed());
            assert!(tilt.enabled());
            island_pose(1, pose(1, 0., 0.).q);
            assert_eq!(tilt.sample(0.03), [0.; 2]);
            island_pose(1, pose(1, 0.2, 0.).q);
            assert_ne!(tilt.sample(0.03), [0.; 2]);

            tilt.enable(blocked.allowed());
            assert!(!tilt.enabled());
            island_pose(1, pose(1, -0.3, 0.).q);
            assert_eq!(tilt.sample(0.03), [0.; 2]);
            assert_eq!(tilt.pan(240., 260., 220.), [0.; 2]);

            tilt.enable(open.allowed());
            assert_eq!(tilt.sample(0.03), [0.; 2]);
            island_pose(1, pose(1, 0.35, 0.).q);
            assert_eq!(tilt.sample(0.03), [0.; 2]);
            tilt.enable(false);
        }

        tilt.enable(true);
        island_pose(1, pose(1, 0., 0.).q);
        assert_eq!(tilt.sample(0.), [0.; 2]);
        island_pose(1, pose(1, 0.1, 0.).q);
        let offset = tilt.sample(0.03);
        assert_ne!(offset, [0.; 2]);

        LATEST.lock().unwrap().as_mut().unwrap().at -= Duration::from_secs(1);
        assert_ne!(tilt.sample(0.03), [0.; 2]);
        assert!(tilt.center.is_none());
        for _ in 0..30 {
            tilt.sample(0.03);
        }
        assert_eq!(tilt.offset, [0.; 2]);
        island_pose(1, pose(1, -0.3, 0.).q);
        assert_eq!(tilt.sample(0.03), [0.; 2]);
        island_pose(1, pose(1, 0., 0.).q);
        assert_ne!(tilt.sample(0.03), [0.; 2]);
        tilt.enable(false);
        assert_eq!(tilt.sample(0.03), [0.; 2]);
        tilt.enable(true);
        island_pose(1, [f32::NAN; 4]);
        assert_eq!(tilt.sample(0.03), [0.; 2]);
    }
}
