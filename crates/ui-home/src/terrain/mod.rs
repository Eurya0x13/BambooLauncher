//! The launcher diorama. Rendering is independent of GPUI and never opens a surface.
mod animals;
mod dress;
pub(crate) mod generator;
mod gpu;
mod lighting;
mod regions;

use animals::Pose;
pub use gpu::Renderer;

const PARAMS: usize = 20;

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
    Island {
        seed: u32,
        biome: u8,
    },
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
        Self::ALL.iter().position(|w| *w == self).unwrap_or(0)
    }

    pub fn key(self) -> String {
        if let Self::Island { seed, biome } = self {
            return format!("island-1-{seed}-{biome}");
        }

        Self::KEYS[self.index()].to_owned()
    }

    const KEYS: [&'static str; 5] = ["spruce", "frost", "mesa", "sakura", "autumn"];

    pub fn random() -> Self {
        use std::hash::{BuildHasher, RandomState};
        use std::sync::Mutex;

        static PREVIOUS: Mutex<Vec<u32>> = Mutex::new(Vec::new());
        let mut previous = PREVIOUS.lock().unwrap_or_else(|e| e.into_inner());
        let hash = RandomState::new();

        let mut sequence = 0u64;
        loop {
            let seed = hash.hash_one(sequence) as u32;
            sequence = sequence.wrapping_add(1);
            if previous
                .iter()
                .any(|old| old % 6 == seed % 6 || ((old ^ seed) >> 21) & 7 == 0)
            {
                continue;
            }

            if previous.len() >= 2 {
                previous.remove(0);
            }

            previous.push(seed);
            return Self::Island {
                seed,
                biome: (seed % 6) as u8,
            };
        }
    }

    pub fn for_instance(key: Option<&str>, folder: Option<&std::path::Path>) -> Self {
        if let Some(value) = key {
            if let Some(idx) = Self::KEYS.iter().position(|k| *k == value) {
                return Self::ALL[idx];
            }

            if let Some((a, b)) = value
                .strip_prefix("island-1-")
                .and_then(|s| s.split_once('-'))
                && let (Ok(seed), Ok(biome @ 0..=5)) = (a.parse(), b.parse())
            {
                return Self::Island { seed, biome };
            }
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
        // Sequential folder names must change the upper bits that select a landform.
        let mixed = (slot ^ (slot >> 16)).wrapping_mul(0x85eb_ca6b);
        let seed = mixed ^ (mixed >> 13);
        Self::Island {
            seed,
            biome: (seed % 6) as u8,
        }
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
            Self::Spruce | Self::Island { .. } => include_bytes!("../../assets/spruce.mesh.gz"),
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
            Self::Spruce | Self::Island { .. } => plate!("spruce"),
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

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Interaction {
    pub attention: Option<Shot>,
    pub poke: Option<(Shot, u32)>,
    pub swirl_impulse: f32,
    pub viewer_dir: V3,
}

#[derive(Clone, Copy, Debug)]
pub struct Request {
    pub interaction: Interaction,
    pub size: [u32; 2],
    pub logical: [f32; 2],
    pub clip: [f32; 4],
    pub interactive: bool,
    pub panels: [Option<crate::motion::Slot>; 2],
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
    params: [[f32; 4]; PARAMS],
    pub(crate) world: World,
    pub(crate) names: Option<[&'static str; 3]>,
    pub(crate) views: Option<[V3; 4]>,
    composition: [f32; 16],
    targets: [[f32; 2]; 8],
    radii: [f32; 2],
}

impl Camera {
    pub(crate) fn viewer_dir(&self, enter: f32) -> V3 {
        let phase = 1. - enter;
        let (sa, ca) = (self.yaw + 0.62 * phase).sin_cos();
        let (st, ct) = (self.tilt + 0.09 * phase).sin_cos();
        v(ca * ct, -sa * ct, st)
    }
}

impl Request {
    /// Hold the sample grid still while the camera moves. 4x MSAA already smooths
    /// large viewports and gestures. Small settled views share the home SSAA budget.
    fn samples(&self) -> [u32; 2] {
        let [out_w, out_h] = self.size;
        if self.interactive {
            return self.size;
        }

        let pixels = f32::from(out_w.min(4096) as u16) * f32::from(out_h.min(4096) as u16);
        if !cfg!(target_os = "android") && pixels >= 700_000. {
            return self.size;
        }

        let [w, h] = [
            self.logical[0] * self.clip[2],
            self.logical[1] * self.clip[3],
        ];
        let density = (out_w as f32 / w).max(out_h as f32 / h);
        let (target, budget) = if cfg!(target_os = "android") {
            (
                (1.75 * (350_000. / (w * h)).sqrt()).clamp(1.25, 1.75),
                2_600_000.,
            )
        } else {
            (
                (1.35 * (350_000. / (w * h)).sqrt()).clamp(1.0, 1.35),
                1_200_000.,
            )
        };
        let ratio = (budget / (w * h)).sqrt().min(4096. / w.max(h)).min(target);

        if ratio <= density * 1.01 {
            return self.size;
        }

        [w, h].map(|x| (x * ratio).round().max(1.) as u32)
    }

    fn project(
        &self,
        pose: Pose,
        heights: &[u8],
        island: Option<&generator::Island>,
    ) -> Projection {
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
        let house = island.map_or(house, |i| i.colony.near);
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

        let [u0, v0, du, dv] = self.clip;
        let du = du.max(1e-4);
        let dv = dv.max(1e-4);
        let lens = [
            2. * scale / (width * du),
            2. * scale / (height * dv),
            (2. * dx + 1. - 2. * u0) / du - 1.,
            1. - (1. + 2. * dy - 2. * v0) / dv,
        ];

        let mut projection = Projection {
            world: self.world,
            views: island.map(|i| i.colony.views),
            names: island.map(|i| i.colony.names),
            params: [
                with(right, 0.),
                with(up, 0.),
                with(look, 0.),
                with(focus, height_shift),
                lens,
                [self.time, self.time, self.night, self.enter],
                [self.world.index() as f32, detail, 0., 0.],
                [bridge - 18.5, 72.5, 37.5, 0.],
                [bridge + 19.5, 72.5, 37.5, 0.],
                [109., 90., altitude + if gate { 25. } else { 7.5 }, 0.],
                [101., 103., chimney, 0.],
                with(pose.fox, pose.gait[0]),
                with(pose.duck, pose.gait[1]),
                with(pose.chick, 0.),
                [0.; 4],
                [0.; 4],
                [0.; 4],
                [0.; 4],
                [0.; 4],
                [0.; 4],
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
                u0,
                v0,
                du,
                dv,
            ],
            radii: [9.4, 5.5],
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
        };

        if let Some(island) = island
            && let World::Island { biome, .. } = self.world
        {
            let field = &island.colony;
            let p = &mut projection.params;
            p[6] = [f32::from(biome % 6), detail, 1., field.scene as f32];
            for (i, light) in island.lights.iter().enumerate() {
                p[7 + i] = with(*light, 0.);
            }

            p[10] = with(field.chimney, 0.);
            for (i, anchor) in pose.shadows.iter().enumerate() {
                p[11 + i] = with(*anchor, 0.);
            }

            p[15] = with(field.falls[0], 0.);
            p[16] = with(field.falls[1], 0.);
            p[17] = with(field.vent, 0.);
            projection.radii[0] = match field.species {
                0 => 12.8,
                7 | 8 => 5.8,
                _ => 8.8,
            };
            if field.guest >= 0 {
                projection.radii[1] = 7.1;
            }
            projection.targets[4..].fill([-1e5; 2]);
            if field.species == 6 {
                projection.targets[4] = projection.targets[3];
                projection.targets[5] = projection.targets[3];
            }
            projection.targets[3] = if field.guest < 0 && field.swim != 0. {
                pixel(pose.shadows[2])
            } else {
                projection.targets[1]
            };
        }

        projection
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
        self.hit_subject(at, true)
    }

    pub(crate) fn hit_subject(&self, at: [f32; 2], panorama: bool) -> Option<Shot> {
        let scale = self.params[4][0] * self.composition[4] * self.composition[14] * 0.5;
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
            (Shot::Fox, 0, 0, self.radii[0]),
            (Shot::Pond, 1, 1, self.radii[1]),
            (Shot::Pond, 3, 3, 3.7),
        ] {
            // A large zoom must not turn the empty bridge or river into a pet target.
            if !panorama && a >= 4 && !matches!(self.world, World::Island { .. }) {
                continue;
            }

            let [x, y] = self.targets[a];
            let dx = self.targets[b][0] - x;
            let dy = self.targets[b][1] - y;
            let dot = (at[0] - x) * dx + (at[1] - y) * dy;
            let t = (dot / (dx * dx + dy * dy).max(0.01)).clamp(0., 1.);
            let d = (at[0] - x - t * dx).hypot(at[1] - y - t * dy);
            let reach = (radius * scale).max(minimum);
            let score = d / if panorama { reach.min(84.) } else { reach };

            if score < best {
                best = score;
                result = Some(shot);
            }
        }

        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoomed_hits_follow_the_animal_instead_of_the_whole_bridge() {
        let r = Request {
            size: [1440, 900],
            logical: [1440., 900.],
            clip: [0., 0., 1., 1.],
            interactive: false,
            panels: [None; 2],
            world: World::Spruce,
            camera: Shot::Fox.camera(),
            time: 0.,
            night: 0.,
            enter: 1.,
            gain: 1.,
            offset: [0.; 2],
            interaction: Interaction::default(),
        };
        let pose = Pose {
            fox: [63., 66., 34.],
            duck: [70., 22., 15.],
            chick: [72., 14., 15.],
            ..Pose::default()
        };
        let p = r.project(pose, &[32; 1296], None);
        assert_eq!(p.hit_subject([720., 450.], false), Some(Shot::Fox));
        assert_eq!(p.hit_subject([835., 450.], false), Some(Shot::Fox));
        assert_eq!(p.hit_subject(p.targets[5], false), None);
        assert_eq!(p.hit_subject([35., 65.], false), None);
        assert_eq!(p.hit(p.targets[5]), Some(Shot::Fox));
    }
}
