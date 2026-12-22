//! The launcher diorama. Rendering is independent of GPUI and never opens a surface.
mod animals;
mod gpu;

use animals::Pose;
pub use gpu::Renderer;

type V3 = [f32; 3];
type Quad = [f32; 21];

fn v(x: f32, y: f32, z: f32) -> V3 {
    [x, y, z]
}

fn with([x, y, z]: V3, w: f32) -> [f32; 4] {
    [x, y, z, w]
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum World {
    #[default]
    Spruce,
    Frost,
    Mesa,
    Sakura,
    Autumn,
}

impl World {
    pub const ALL: [Self; 5] = [
        Self::Spruce,
        Self::Frost,
        Self::Mesa,
        Self::Sakura,
        Self::Autumn,
    ];

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn key(self) -> &'static str {
        ["spruce", "frost", "mesa", "sakura", "autumn"][self.index()]
    }

    pub fn for_instance(key: Option<&str>, folder: Option<&std::path::Path>) -> Self {
        if let Some(scene) = Self::ALL.into_iter().find(|w| Some(w.key()) == key) {
            return scene;
        }

        // Old records have no artwork preference. Use the persistent folder instead
        // of the display name or transient item index. Renames and sorting must not
        // shuffle the library or force a write to each old record.
        let Some(name) = folder.and_then(std::path::Path::file_name) else {
            return Self::default();
        };
        let slot = name
            .as_encoded_bytes()
            .iter()
            .fold(0u32, |n, &b| n.wrapping_mul(31).wrapping_add(u32::from(b)));
        Self::ALL[slot as usize % Self::ALL.len()]
    }

    pub fn step(self, delta: isize) -> Self {
        let i = (self.index() as isize + delta).rem_euclid(Self::ALL.len() as isize);
        Self::ALL[i as usize]
    }

    fn bridge(self) -> f32 {
        [72., 62., 58., 63., 72.][self.index()]
    }

    fn elevation(self) -> f32 {
        [82., 86., 77., 68., 74.][self.index()]
    }

    fn river(self, y: f32) -> f32 {
        let phase = self.index() as f32 * 0.9;
        70. + 14. * (y * 0.055 + phase).sin() + 9. * (y * 0.093 + phase).cos()
    }

    pub fn mesh(self) -> &'static [u8] {
        match self {
            Self::Spruce => include_bytes!("../../assets/spruce.mesh.gz"),
            Self::Frost => include_bytes!("../../assets/frost.mesh.gz"),
            Self::Mesa => include_bytes!("../../assets/mesa.mesh.gz"),
            Self::Sakura => include_bytes!("../../assets/sakura.mesh.gz"),
            Self::Autumn => include_bytes!("../../assets/autumn.mesh.gz"),
        }
    }

    pub fn still(self, night: bool, small: bool) -> &'static [u8] {
        macro_rules! plate {
            ($world:literal) => {
                match (night, small) {
                    (false, false) => {
                        include_bytes!(concat!("../../assets/", $world, "-light.webp"))
                    }
                    (true, false) => include_bytes!(concat!("../../assets/", $world, "-dark.webp")),
                    (false, true) => {
                        include_bytes!(concat!("../../assets/", $world, "-light-small.webp"))
                    }
                    (true, true) => {
                        include_bytes!(concat!("../../assets/", $world, "-dark-small.webp"))
                    }
                }
            };
        }
        match self {
            Self::Spruce => plate!("spruce"),
            Self::Frost => plate!("frost"),
            Self::Mesa => plate!("mesa"),
            Self::Sakura => plate!("sakura"),
            Self::Autumn => plate!("autumn"),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shot {
    #[default]
    Panorama,
    Fox,
    Pond,
    Cabin,
}

impl Shot {
    pub const ALL: [Self; 4] = [Self::Panorama, Self::Fox, Self::Pond, Self::Cabin];

    pub fn camera(self) -> Camera {
        let i = self as usize;
        Camera {
            yaw: [0.64, 1.09, 1.11, 1.03][i],
            tilt: [0.52, 0.39, 0.63, 0.4][i],
            zoom: [1., 4.2735, 5.58, 3.78][i],
            weights: std::array::from_fn(|k| f32::from(k + 1 == i)),
            pan: [0.; 2],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub yaw: f32,
    pub tilt: f32,
    pub zoom: f32,
    pub pan: [f32; 2],
    pub weights: [f32; 3],
}

#[derive(Clone, Copy, Debug)]
pub struct Request {
    pub size: [u32; 2],
    pub logical: [f32; 2],
    pub world: World,
    pub camera: Camera,
    pub time: f32,
    pub night: f32,
    pub enter: f32,
    pub gain: f32,
    pub offset: [f32; 2],
}

#[derive(Clone, Copy, Debug)]
pub struct Projection {
    params: [[f32; 4]; 14],
    composition: [f32; 12],
    targets: [[f32; 2]; 8],
}

impl Request {
    /// Hold the sample grid still while the camera moves. Taper oversampling
    /// between the compact home diorama and the immersive view.
    fn samples(&self) -> [u32; 2] {
        let [w, h] = self.logical;
        let [out_w, out_h] = self.size;
        let density = (out_w as f32 / w).max(out_h as f32 / h);
        let target = (1.75 * (350_000. / (w * h)).sqrt()).clamp(1.25, 1.75);
        let budget = if cfg!(target_os = "android") {
            2_600_000.
        } else {
            8_400_000.
        };
        let ratio = (budget / (w * h)).sqrt().min(4096. / w.max(h)).min(target);

        if ratio <= density * 1.01 {
            return self.size;
        }

        [w, h].map(|x| (x * ratio).round().max(1.) as u32)
    }

    fn project(&self, pose: Pose, heights: &[u8]) -> Projection {
        let cam = self.camera;
        let [width, height] = self.logical;
        let phase = 1. - self.enter;
        let (sa, ca) = (cam.yaw + 0.62 * phase).sin_cos();
        let (st, ct) = (cam.tilt + 0.09 * phase).sin_cos();
        let right = v(sa, ca, 0.);
        let up = v(-ca * st, sa * st, ct);
        let look = v(ca * ct, -sa * ct, st);
        let mut top = 84.0_f32;

        for (i, &z) in heights.iter().enumerate() {
            let x = (i % 36 * 4) as f32 - 70.;
            let y = (i / 36 * 4) as f32 - 70.;
            top = top.max((f32::from(z) - 40.) * ct + x * up[0] + y * up[1]);
        }

        let bottom = 40. * ct + 72. * (up[0].abs() + up[1].abs());
        let lift = (bottom - top) * 0.5;
        let fit = (89. / (top + lift).max(bottom - lift)).min(1.);
        let [fox, pond, cabin] = cam.weights;
        let close = fox + pond + cabin;
        let altitude = self.world.elevation();
        let gate = self.world == World::Sakura;
        let house = v(109., 99., altitude + if gate { 18. } else { 12. });
        let [x, y, z] = pose.duck;
        let pond_center = v(x, y, z + 2.);
        let focus = std::array::from_fn(|k| {
            [72., 72., 40.][k] * (1. - close)
                + pose.fox[k] * fox
                + pond_center[k] * pond
                + house[k] * cabin
        });

        let span = width.min(1.12 * height) * self.gain;
        let base = span * 1.005 * (fit + (1. - fit) * close * 0.65);
        let scale = base * cam.zoom * (1. - 0.17 * phase) / 213.;
        let [dx, dy] = std::array::from_fn(|i| self.offset[i] + cam.pan[i] * self.gain);
        let height_shift = lift * (1. - close);
        let pixel = |p: V3| {
            let dot = |axis: V3| {
                (p[0] - focus[0]) * axis[0]
                    + (p[1] - focus[1]) * axis[1]
                    + (p[2] - focus[2]) * axis[2]
            };
            [
                (0.5 + dx) * width + dot(right) * scale,
                (0.5 + dy) * height - (dot(up) + height_shift) * scale,
            ]
        };
        let bridge = self.world.bridge();
        let chimney = if matches!(self.world, World::Mesa | World::Sakura) {
            -100.
        } else {
            altitude + 29.
        };
        let detail = ((scale - 1.75) * 0.175).clamp(0., 1.);
        let floor = (1. - close * 1.5).max(0.) * (1. - (1. - self.gain).abs() * 1.65).max(0.);

        Projection {
            params: [
                with(right, 0.),
                with(up, 0.),
                with(look, 0.),
                with(focus, height_shift),
                [2. * scale / width, 2. * scale / height, 2. * dx, -2. * dy],
                [self.time, self.time, self.night, self.enter],
                [self.world.index() as f32, detail, 0., 0.],
                [bridge - 18.5, 72.5, 37.5, 0.],
                [bridge + 19.5, 72.5, 37.5, 0.],
                [109., 90., altitude + if gate { 25. } else { 7.5 }, 0.],
                [101., 103., chimney, 0.],
                with(pose.fox, pose.gait[0]),
                with(pose.duck, pose.gait[1]),
                with(pose.chick, 0.),
            ],
            composition: [
                (self.enter / 0.70).min(1.),
                self.night,
                span,
                floor,
                width,
                height,
                dx,
                dy,
                self.size[0] as f32,
                self.size[1] as f32,
                0.,
                0.,
            ],
            targets: [
                pose.fox,
                pose.duck,
                house,
                pose.chick,
                v(bridge - 14., 66., 34.),
                v(bridge + 14., 66., 34.),
                v(self.world.river(12.), 12., 17.3),
                v(self.world.river(26.), 26., 17.3),
            ]
            .map(pixel),
        }
    }
}

impl Projection {
    pub fn anchor(&self, shot: Shot) -> Option<[f32; 2]> {
        match shot {
            Shot::Panorama => None,
            Shot::Fox => Some(self.targets[0]),
            Shot::Pond => Some(self.targets[1]),
            Shot::Cabin => Some(self.targets[2]),
        }
    }

    pub fn hit(&self, at: [f32; 2]) -> Option<Shot> {
        let scale = self.params[4][0] * self.composition[4] * 0.5;
        let minimum = if cfg!(target_os = "android") {
            26.
        } else {
            21.
        };
        let mut best = 1.;
        let mut result = None;

        for (shot, a, b, radius) in [
            (Shot::Fox, 4, 5, 9.),
            (Shot::Pond, 6, 7, 9.),
            (Shot::Cabin, 2, 2, 15.5),
            (Shot::Fox, 0, 0, 10.),
            (Shot::Pond, 1, 3, 9.),
        ] {
            let [x, y] = self.targets[a];
            let dx = self.targets[b][0] - x;
            let dy = self.targets[b][1] - y;
            let dot = (at[0] - x) * dx + (at[1] - y) * dy;
            let t = (dot / (dx * dx + dy * dy).max(0.01)).clamp(0., 1.);
            let d = (at[0] - x - t * dx).hypot(at[1] - y - t * dy);
            let score = d / (radius * scale).clamp(minimum, 84.);

            if score < best {
                best = score;
                result = Some(shot);
            }
        }

        result
    }
}
