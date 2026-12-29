//! The launcher diorama. Rendering is independent of GPUI and never opens a surface.
mod animals;
mod dress;
pub(crate) mod generator;
pub(crate) mod gpu;
mod lighting;
pub mod lodge;
pub mod market;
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
        macro_rules! picture {
            ($world:literal, $suffix:literal) => {{ include_bytes!(concat!("../../assets/desktop/", $world, $suffix)) }};
        }
        macro_rules! plate {
            ($world:literal) => {
                match (night, small) {
                    (false, false) => picture!($world, "-light.webp"),
                    (true, false) => picture!($world, "-dark.webp"),
                    (false, true) => picture!($world, "-light-small.webp"),
                    (true, true) => picture!($world, "-dark-small.webp"),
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

/// Maximum projected footprint in units of the smaller fitted camera span.
pub(crate) const PHONE_EXTENT: [f32; 2] = [1.05, 0.85];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Framing {
    Landscape,
    /// Blend the tight phone composition out as the full viewer opens.
    PhoneHome(f32),
    Gathering,
    /// Elapsed seconds since a pet, independent of the island patrol clock.
    Market(Option<f32>),
    /// Transparent island for the instance picker and preview cache.
    Cutout,
}

#[derive(Clone, Copy, Debug)]
pub struct Request {
    pub interaction: Interaction,
    pub size: [u32; 2],
    pub logical: [f32; 2],
    pub clip: [f32; 4],
    pub interactive: bool,
    pub framing: Framing,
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
    /// Invert the displayed home fit before anchoring a pinch in the full viewer.
    pub(crate) home_transform: [f32; 3],
    /// Normalized left/right static drafting-paper margins outside the world + particle AABB.
    pub(crate) static_margins: [f32; 2],
    pub(crate) portrait: Option<lodge::Portrait>,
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

        // A 2:1 resolve samples the exact four texels under each output pixel.
        // Limit the extra work to small desktop panoramas at native density.
        if !cfg!(target_os = "android")
            && pixels <= 360_000.
            && self.camera.weights == [0.; 3]
            && out_w <= 2048
            && out_h <= 2048
            && out_w as f32 <= self.logical[0] * self.clip[2] * 1.05
        {
            return [out_w * 2, out_h * 2];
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
        porch: Option<&lodge::Porch>,
    ) -> Projection {
        self.project_with_bounds(pose, heights, island, porch, None)
    }

    fn project_with_bounds(
        &self,
        pose: Pose,
        heights: &[u8],
        island: Option<&generator::Island>,
        porch: Option<&lodge::Porch>,
        mesh_bounds: Option<([f32; 3], [f32; 3])>,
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
        let mut left = f32::MAX;
        let mut right_edge = f32::MIN;
        let mut low = f32::MAX;
        let mut high = f32::MIN;
        let phone = matches!(self.framing, Framing::PhoneHome(t) if t > 0.);

        for (i, &z) in heights.iter().enumerate() {
            let x = (i % 36 * 4) as f32 - 70.;
            let y = (i / 36 * 4) as f32 - 70.;
            let roof = (f32::from(z) - 40.) * ct + x * up[0] + y * up[1];
            top = top.max(roof);
            if phone && z != 0 {
                let across = x * right[0] + y * right[1];
                left = left.min(across);
                right_edge = right_edge.max(across);
                high = high.max(roof);
                low = low.min(x * up[0] + y * up[1] - 40. * ct);
            }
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
        let house = porch.map_or(house, |p| p.places[0]);
        let [x, y, z] = pose.duck;
        let pond_center = v(x, y, z + 2.);
        let focus = std::array::from_fn(|k| {
            [72., 72., 40.][k] * (1. - close)
                + pose.fox[k] * fox
                + pond_center[k] * pond
                + house[k] * cabin
        });

        let span = width.min(crate::motion::Slot::HEIGHT_GAIN * height) * self.gain;
        let base = span * 1.005 * (fit + (1. - fit) * close * 0.65);
        let (scale, [dx, dy]) = match porch {
            Some(p) => (
                p.scale(self.logical, base / 213., close),
                [0., 0.19 * close],
            ),
            None => (
                base * cam.zoom * (1. - 0.17 * phase) / 213.,
                std::array::from_fn(|i| self.offset[i] + cam.pan[i] * self.gain),
            ),
        };
        // The existing 36 × 36 height map also describes the clipped corners of
        // generated islands. Include each cell's outer corners, not only its center.
        let mut home_transform = [1., 0., 0.];
        let (scale, dx, dy) = if let Framing::PhoneHome(weight) = self.framing
            && high > low
        {
            let across = right_edge - left + 4. * (sa.abs() + ca.abs());
            let vertical = high - low + 4. * (up[0].abs() + up[1].abs());
            let target = (PHONE_EXTENT[0] / across).min(PHONE_EXTENT[1] / vertical);
            let blend = weight * (1. - close);
            let ratio = 1. + (target * 213. / (1.005 * fit) - 1.) * blend;
            let size = scale * ratio;
            let x = -(left + right_edge) * 0.5 * size * blend / width;
            let y = ((high + low) * 0.5 + lift) * size * blend / height;
            home_transform = [ratio, x, y];
            (size, dx + x, dy + y)
        } else {
            (scale, dx, dy)
        };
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

        let [side, cutoff, level] = porch.map_or([0.; 3], |p| p.foreground(close));
        let lamp_pulse = 1. + 0.04 * (self.time * 3.4).sin();
        let warmth_scale = (self.night * 0.779 + 0.024) * (0.98 + 0.02 * (self.time * 4.).sin());
        let hearth_flicker =
            (0.84 + 0.09 * (self.time * 7.).sin() + 0.07 * (self.time * 11.).cos())
                * (0.37 + self.night * 0.24);
        let vent_base = 0.91 + 0.08 * (self.time * 4.4).sin();
        let mut projection = Projection {
            home_transform,
            static_margins: [0.; 2],
            portrait: porch.map(|p| p.portrait(scale, pixel)),
            world: self.world,
            views: island.map(|i| i.colony.views),
            names: island.map(|i| i.colony.names),
            params: [
                with(right, side),
                with(up, cutoff),
                with(look, level),
                with(focus, height_shift),
                lens,
                [self.time, self.time, self.night, self.enter],
                [self.world.index() as f32, detail, 0., 0.],
                [bridge - 18.5, 72.5, 37.5, lamp_pulse],
                [bridge + 19.5, 72.5, 37.5, warmth_scale],
                [
                    109.,
                    90.,
                    altitude + if gate { 25. } else { 7.5 },
                    hearth_flicker,
                ],
                [101., 103., chimney, vent_base],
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
                if porch.is_some() { close } else { 0. },
                match self.framing {
                    Framing::Cutout => 1.,
                    Framing::PhoneHome(weight) => -weight,
                    _ => 0.,
                },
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
            let light_w = [lamp_pulse, warmth_scale, hearth_flicker];
            for (i, light) in island.lights.iter().enumerate() {
                p[7 + i] = with(*light, light_w[i]);
            }

            p[10] = with(field.chimney, vent_base);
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
            projection.targets[3] = if field.guest < 0 && field.swim != 0. {
                pixel(pose.shadows[2])
            } else {
                projection.targets[1]
            };
        }

        if self.enter >= 1. && porch.is_none() && self.size[0] > 0 {
            let p = &projection.params;
            let (mut lo, mut hi) = mesh_bounds.unwrap_or(([0.; 3], [144., 144., 164.]));
            let snow = p[6][0] == 1.;
            let expand = |lo: &mut [f32; 3], hi: &mut [f32; 3], a: [f32; 3], b: [f32; 3]| {
                for k in 0..3 {
                    lo[k] = lo[k].min(a[k]);
                    hi[k] = hi[k].max(b[k]);
                }
            };
            // Ambient particles (snow/fireflies/leaves) + birds + foliage sway.
            expand(
                &mut lo,
                &mut hi,
                [-19., -16., 0.],
                [163., 160., if snow { 126. } else { 96. }],
            );
            // Chimney smoke and volcanic vent sparks.
            if p[10][2] > 0. {
                let c = p[10];
                expand(
                    &mut lo,
                    &mut hi,
                    [c[0] - 8., c[1] - 8., c[2] - 8.],
                    [c[0] + 18., c[1] + 14., c[2] + 34.],
                );
            }
            if p[17][2] > 0. {
                let v = p[17];
                expand(
                    &mut lo,
                    &mut hi,
                    [v[0] - 20., v[1] - 20., v[2] - 2.],
                    [v[0] + 20., v[1] + 20., v[2] + 34.],
                );
            }

            let [fx, fy, _, _] = p[3];
            let [lx, _, lz, _] = p[4];
            let yaw_shifts: &[f32] = if cam.weights == [0.; 3] {
                &[-0.032, 0., 0.032]
            } else {
                &[0.]
            };
            let mut min_x = f32::MAX;
            let mut max_x = f32::MIN;
            for &dyaw in yaw_shifts {
                let (s, c) = (cam.yaw + dyaw).sin_cos();
                for &x in &[lo[0], hi[0]] {
                    for &y in &[lo[1], hi[1]] {
                        let px = (x - fx) * s + (y - fy) * c;
                        let nx = (px * lx + lz) * 0.5 + 0.5;
                        min_x = min_x.min(nx);
                        max_x = max_x.max(nx);
                    }
                }
            }
            let guard = 4. / self.size[0] as f32;
            let left = (min_x - guard).clamp(0., 0.45);
            let right = (1. - max_x - guard).clamp(0., 0.45);
            projection.static_margins = [
                if left >= 0.04 { left } else { 0. },
                if right >= 0.04 { right } else { 0. },
            ];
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
        self.hit_subject(at, true, false)
    }

    pub(crate) fn hit_subject(&self, at: [f32; 2], panorama: bool, touch: bool) -> Option<Shot> {
        let scale = self.params[4][0] * self.composition[4] * self.composition[14] * 0.5;
        let minimum = if touch { 26. } else { 21. };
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

    fn scene_request() -> Request {
        Request {
            size: [1440, 900],
            logical: [1440., 900.],
            clip: [0., 0., 1., 1.],
            interactive: false,
            framing: Framing::Landscape,
            panels: [None; 2],
            world: World::Spruce,
            camera: Shot::Fox.camera(),
            time: 0.,
            night: 0.,
            enter: 1.,
            gain: 1.,
            offset: [0.; 2],
            interaction: Interaction::default(),
        }
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn small_desktop_panorama_resolves_exact_pixels_without_scaling_large_frames() {
        let mut r = scene_request();
        r.camera = Shot::Panorama.camera();
        assert_eq!(r.samples(), r.size);

        r.size = [707, 443];
        r.logical = [707.2, 442.8];
        assert_eq!(r.samples(), [1414, 886]);

        r.interactive = true;
        assert_eq!(r.samples(), r.size);
    }

    #[test]
    fn phone_fit_uses_the_occupied_columns_and_preserves_the_full_view() {
        let mut r = scene_request();
        let stage = crate::layout::Layout::new(773., 360., 1.).stage;
        r.logical = [stage.width, stage.height];
        r.camera = Shot::Panorama.camera();

        for radius in [12, 18, 36] {
            let mut heights = [0; 1296];
            for (i, z) in heights.iter_mut().enumerate() {
                let x = i as i32 % 36 - 18;
                let y = i as i32 / 36 - 18;
                if x * x + y * y <= radius * radius {
                    *z = 70;
                }
            }

            for angle in [0., 0.64, 1.5, 3., 5.] {
                r.camera.yaw = angle;
                r.framing = Framing::Landscape;
                let wide = r.project(Pose::default(), &heights, None, None);
                r.framing = Framing::PhoneHome(0.);
                let full = r.project(Pose::default(), &heights, None, None);
                assert_eq!(wide.params, full.params);

                r.framing = Framing::PhoneHome(1.);
                let p = r.project(Pose::default(), &heights, None, None);
                let [sx, sy, dx, dy] = p.params[4];
                let mut extents = [0_f32; 2];
                for (i, &z) in heights.iter().enumerate().filter(|(_, z)| **z != 0) {
                    for x in [0., 4.] {
                        for y in [0., 4.] {
                            let x = (i % 36 * 4) as f32 - 72. + x;
                            let y = (i / 36 * 4) as f32 - 72. + y;
                            let [a, b, _, _] = p.params[0];
                            let [u, v, w, _] = p.params[1];
                            let across = ((x * a + y * b) * sx + dx).abs();
                            extents[0] = extents[0].max(across * stage.width);
                            for h in [-40., f32::from(z) - 40.] {
                                let up = x * u + y * v + h * w + p.params[3][3];
                                let vertical = (up * sy + dy).abs();
                                extents[1] = extents[1].max(vertical * stage.height);
                            }
                        }
                    }
                }
                let limit = PHONE_EXTENT.map(|axis| axis * stage.span());
                assert!(extents[0] <= limit[0] + 0.01 && extents[1] <= limit[1] + 0.01);
                assert!(extents[0] >= limit[0] - 0.01 || extents[1] >= limit[1] - 0.01);
            }
        }
    }

    #[test]
    fn zoomed_hits_follow_the_animal_instead_of_the_whole_bridge() {
        let r = scene_request();
        let pose = Pose {
            fox: [63., 66., 34.],
            duck: [70., 22., 15.],
            chick: [72., 14., 15.],
            ..Pose::default()
        };
        let p = r.project(pose, &[32; 1296], None, None);
        assert_eq!(p.hit_subject([720., 450.], false, false), Some(Shot::Fox));
        assert_eq!(p.hit_subject([835., 450.], false, false), Some(Shot::Fox));
        assert_eq!(p.hit_subject(p.targets[5], false, false), None);
        assert_eq!(p.hit_subject([35., 65.], false, false), None);
        assert_eq!(p.hit(p.targets[5]), Some(Shot::Fox));
    }
}
