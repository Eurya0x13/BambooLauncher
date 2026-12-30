//! Market on the south terrace. Scene dimensions are in stall units, each half a terrain block.
use super::{Pose, Projection, Quad, Request, V3, World, dress, lighting::LightField, with};
use crate::motion::Slot;

pub(super) mod island;
mod minerals;

const ORIGIN: V3 = [72., 43., 34.];
const UNIT: f32 = 2.;
const AZIMUTH: f32 = 0.25;
const TILT: f32 = 0.52;
const KEEPER: V3 = [-4.05, -2.45, 0.];
const CONTACT: V3 = [KEEPER[0], KEEPER[1] - 0.45, 1.55];
const CART: V3 = [3.1, -6.7, 1.35];
const CRATE: V3 = [2.75, 1.9, 2.15];

fn crate_base(index: usize) -> V3 {
    let row = (index / 3) as f32;
    [
        -7.3 + (index % 3) as f32 * 3.35,
        2.1 + row * 2.2,
        2.5 + row * 2.35,
    ]
}

pub struct Layout {
    pub keeper: Slot,
    pub slots: [Slot; 4],
}

struct Lens {
    right: V3,
    up: V3,
    look: V3,
    scale: f32,
    center: [f32; 2],
}

impl Lens {
    fn new(slot: Slot) -> Self {
        let (s, c) = AZIMUTH.sin_cos();
        let (t, u) = TILT.sin_cos();
        // The full mockup projects a 1240×1160 view at 41 pixels per block,
        // with its origin at (600, 800). Keep the cart and canopy on screen
        // when the pane is narrower or wider than the mockup.
        let zoom = (slot.width / 1180.)
            .max(slot.height / 1130.)
            .min(slot.width / (22. * 41.))
            .min(slot.height / (26. * 41.));
        Self {
            right: [c, s, 0.],
            up: [-s * t, c * t, u],
            look: [s * u, -c * u, t],
            scale: 41. * zoom,
            center: [
                slot.x + slot.width * 0.5 - 20. * zoom,
                slot.y + slot.height * 0.5 + 220. * zoom,
            ],
        }
    }

    fn point(&self, [x, y, z]: V3) -> [f32; 2] {
        let dot = |[a, b, c]: V3| (a * x + b * y + c * z) * self.scale;
        [
            self.center[0] + dot(self.right),
            self.center[1] - dot(self.up),
        ]
    }
}

/// Logical pixels in the parent of the scene. Cart slots run left to right.
pub fn project(slot: Slot) -> Layout {
    let lens = Lens::new(slot);
    let rect = |center, width, height| {
        let [cx, cy] = lens.point(center);
        Slot {
            x: cx - width * 0.5,
            y: cy - height * 0.5,
            width,
            height,
        }
    };
    let [x, y, z] = CART;
    let edge = lens.scale * 1.3 * 0.92;
    Layout {
        keeper: rect(CONTACT, lens.scale * 4.4, lens.scale * 4.6),
        slots: std::array::from_fn(|i| {
            rect(
                [x + 1. + i as f32 * 1.4, y - 0.2, z + 0.95],
                edge * lens.right[0],
                edge * lens.up[2],
            )
        }),
    }
}

pub(super) fn keeper_base() -> V3 {
    world_point(KEEPER)
}

fn world_point(p: V3) -> V3 {
    std::array::from_fn(|i| ORIGIN[i] + p[i] * UNIT)
}

pub(super) fn projection(
    request: &Request,
    island: Option<&super::generator::Island>,
) -> Projection {
    let [width, height] = request.logical;
    let lens = Lens::new(Slot {
        width,
        height,
        ..Slot::default()
    });
    let [x, y] = lens.center;
    let [u, v, w, h] = request.clip;
    let scale = 2. * lens.scale / UNIT;
    let mut projection = request.project(Pose::default(), &[], island, None);
    let params = &mut projection.params;
    params[0] = with(lens.right, 0.);
    params[1] = with(lens.up, 0.);
    params[2] = with(lens.look, 0.);
    params[3] = with(ORIGIN, 0.);
    params[4] = [
        scale / (width * w),
        scale / (height * h),
        2. * (x / width - u) / w - 1.,
        1. - 2. * (y / height - v) / h,
    ];
    params[5][3] = 1.;
    params[6][0] = biome(request.world) as f32;
    params[6][1] = 1.;
    params[7] = with(world_point([-11.9, -1.6, 5.5]), params[7][3]);
    params[8] = with(world_point([4., 0.7, 8.7]), params[8][3]);
    params[9] = with(world_point([6.1, 8., 3.]), params[9][3]);
    params[10][2] = -100.;
    projection.composition[0] = 1.;
    projection.composition[10] = 1.;
    projection.static_margins = [0.; 2];
    projection
}

pub(super) fn biome(world: World) -> usize {
    match world {
        World::Island { biome, .. } => usize::from(biome % 6),
        _ => world.index(),
    }
}

fn cloth(mode: usize) -> u32 {
    [0x3f8d6c, 0x3f7fae, 0x229390, 0xe1809a, 0xd9552b, 0xc64533][mode]
}

const BEAM: u32 = 0x80492b;
const PLANK: u32 = 0xb87943;
const TIMBER: u32 = 7;
const STONE: u32 = 0;

struct Builder {
    light: LightField,
    faces: Vec<Quad>,
}

pub(super) fn terrace(world: World) -> Vec<Quad> {
    let mut scene = Builder {
        light: LightField::from_quads(&[]),
        faces: Vec::with_capacity(13_000),
    };
    let (grass, path, leaves) = match biome(world) {
        0 => (0x709b4c, 0xa8a79c, 0x418053),
        1 => (0xeaf2f7, 0x9fbccd, 0xcde4f2),
        2 => (0xd98d55, 0xe3b07a, 0x93a94e),
        3 => (0x86ad5b, 0xbdb6b0, 0xf7c3d3),
        4 => (0x9a9a4e, 0xb9a58a, 0xf0922e),
        _ => (0x7d8653, 0xada096, 0xc66035),
    };
    let mut seed = match world {
        World::Island { seed, .. } => seed,
        _ => world.index() as u32,
    };
    let mut random = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 8) as f32 / 16777216.
    };

    for i in -18..18 {
        for j in -19..9 {
            let paved = (-9..11).contains(&i) && (-8..8).contains(&j);
            let color = if paved { path } else { grass };
            let shade = if random() < 0.5 { 0x090906 } else { 0 };
            scene.put(
                [i as f32, j as f32, -2.],
                [1., 1., 2.],
                color - shade,
                STONE,
            );
        }
    }

    for _ in 0..44 {
        let x = random() * 20. - 9.;
        let y = random() * 8. - 8.;
        scene.put([x, y, 0.], [0.32, 0.33, 0.014], leaves, STONE);
    }

    scene.hillside(grass, &mut random);
    let plaza = scene.faces.len();
    scene.grove(leaves, &mut random);
    scene.stall(cloth(biome(world)));
    scene.cart();
    scene.surroundings(leaves);
    scene.storehouse(biome(world) == 1);
    scene.shadows(plaza);
    // The mineral reliefs use their own facet lighting.
    scene.minerals();

    // The camera never rotates around the market. Drop the three hidden faces of each box.
    scene.faces.retain(|q| matches!(q[3] as u32 % 8, 1 | 2 | 5));
    scene.faces
}

impl Builder {
    // The island behind the stall can be a canyon or even open water. Continue
    // the plaza up the bank so the shot never relies on the island's silhouette.
    fn hillside(&mut self, grass: u32, random: &mut impl FnMut() -> f32) {
        // Flat extensions meet the plaza edge to edge. No overlapping surfaces.
        for (x, y, w, d) in [
            (-48., -55., 96., 36.),
            (-48., -19., 30., 28.),
            (18., -19., 30., 28.),
        ] {
            self.put([x, y, -2.], [w, d, 2.], grass, STONE);
        }

        // Adjacent tiles share a level. Use color, not per-tile height noise,
        // for variation across the gentle terraces behind the shop.
        for row in 0..21 {
            let y = 9. + 2. * row as f32;
            let height = row as f32 + 0.5;
            for x in (-48..48).step_by(3) {
                let shade = if random() < 0.5 { 0x0d0c09 } else { 0 };
                self.put(
                    [x as f32, y, height - 1.5],
                    [3., 2., 1.5],
                    grass - shade,
                    STONE,
                );
            }
        }
    }

    fn grove(&mut self, leaves: u32, random: &mut impl FnMut() -> f32) {
        for (x, y, height, r) in [
            (-11.2, 7., 5.6, 3),
            (1.6, 12.4, 7., 2),
            (-12.4, 15., 9., 3),
            (7.5, 18.5, 10., 3),
            (11.6, 18., 8.2, 3),
        ] {
            self.put([x - 0.6, y - 0.6, 0.], [1.2, 1.2, height], BEAM, 10);
            for i in -r..=r {
                for j in -r..=r {
                    for k in -1..=r {
                        if 2 * (i * i + j * j) + 3 * k * k > 2 * r * r + 1 || random() < 0.13 {
                            continue;
                        }
                        let shade = if random() < 0.5 { 0x0e120b } else { 0 };
                        let corner = [
                            x + i as f32 * 1.1 - 0.55,
                            y + j as f32 * 1.1 - 0.55,
                            height + k as f32 * 1.05,
                        ];
                        self.put(corner, [1.1, 1.1, 1.05], leaves - shade, STONE);
                    }
                }
            }
        }
    }

    fn put(&mut self, pos: V3, [w, d, h]: V3, color: u32, material: u32) {
        let [x, y, z] = world_point(pos);
        let [w, d, h] = [w, d, h].map(|n| n * UNIT);
        dress::block(
            &self.light,
            &mut self.faces,
            (x + w * 0.5).into(),
            (y + d * 0.5).into(),
            z.into(),
            w.into(),
            d.into(),
            h.into(),
            color,
            material,
        );
    }

    // Bake the stalls' shadows once when the island first visits the market. Rasterize each
    // caster as slices parallel to the ground, then sample at the shared terrain vertices.
    fn shadows(&mut self, plaza: usize) {
        const SIDE: usize = 336;
        let mut heights = vec![0_f32; SIDE * SIDE];
        let texel = |x: f32, y: f32, z: f32| {
            let h = z - ORIGIN[2];
            let u = (x - 24. - 0.42 * h) * 3.;
            let v = (y + 0.5 * h) * 3.;
            [u, v].map(|n| (n.round() as usize).min(SIDE - 1))
        };
        for block in self.faces[plaza..].chunks_exact(6) {
            let top = &block[5];
            let mut z = top[2];
            while z >= block[4][2] {
                let [x0, y0] = texel(top[0], top[1], z);
                let [x1, y1] = texel(top[0] + top[4], top[1] + top[8], z);
                for y in y0..=y1 {
                    for x in x0..=x1 {
                        let cell = &mut heights[y * SIDE + x];
                        *cell = cell.max(z);
                    }
                }
                z -= 0.5;
            }
        }

        let [base_x, base_y, floor] = keeper_base();
        for q in &mut self.faces {
            for k in 0..4 {
                let u = (k & 1) as f32;
                let v = (k >> 1) as f32;
                let [x, y, z]: V3 = std::array::from_fn(|i| q[i] + u * q[4 + i] + v * q[7 + i]);
                // The keeper never walks, so its soft contact patch can stay on the paving.
                if (z - floor).abs() < 0.05 {
                    let r2 = (x - base_x).powi(2) + (y - base_y).powi(2);
                    let weight = (1. - r2 / 20.).max(0.);
                    q[17 + k] *= 1. - 0.8 * weight;
                    q[13 + k] *= 1. - 0.4 * weight;
                }
                let [a, b] = texel(x, y, z);
                if heights[b * SIDE + a] > z + 0.65 {
                    q[17 + k] *= 0.15;
                    q[13 + k] *= 0.78;
                }
            }
        }
    }

    fn storehouse(&mut self, snow: bool) {
        self.put([4.6, 8.4, -0.1], [6.4, 5., 5.7], 0xcaa77c, STONE);
        self.put([4.3, 8.1, 0.], [6.9, 0.35, 0.7], 0x958475, STONE);
        for x in [4.5, 7.5, 10.6] {
            self.put([x, 8.2, 0.], [0.5, 0.4, 5.6], BEAM, 10);
        }
        self.put([4.4, 8.16, 5.2], [6.8, 0.4, 0.5], BEAM, TIMBER);
        let roof = if snow { 0xdbe6ed } else { 0xac412c };
        for k in 0..5 {
            let t = k as f32;
            self.put(
                [3.8 + t * 0.1, 7.7 + t * 0.75, 5.6 + t * 0.75],
                [7.8 - t * 0.2, 6.4 - t * 1.45, 0.75],
                roof,
                TIMBER,
            );
        }
        self.put([5.4, 8.2, 2.3], [1.5, 0.25, 1.8], 0xffd27a, 19);
        self.put([5.3, 8., 2.05], [1.7, 0.4, 0.25], BEAM, TIMBER);
        self.put([8.4, 8.2, 0.], [1.6, 0.25, 3.5], BEAM, 10);
    }

    fn stall(&mut self, cloth: u32) {
        self.put([-8.4, 1.6, 0.], [11.4, 2.6, 2.2], BEAM, TIMBER);
        for i in 0..8 {
            let color = if i % 2 == 0 { 0x9e5a32 } else { PLANK };
            self.put(
                [-8.35 + i as f32 * 1.43, 1.5, 0.15],
                [1.36, 0.15, 1.9],
                color,
                10,
            );
        }
        self.put([-8.7, 1.4, 2.2], [12., 3., 0.3], BEAM, TIMBER);
        self.put([-8.2, 3.9, 0.], [11., 2.4, 4.6], BEAM, TIMBER);
        self.put([-8.4, 3.9, 4.6], [11.4, 2.5, 0.25], PLANK, TIMBER);
        for x in [-9., 2.9] {
            self.put([x, 1.1, 0.], [0.55, 0.55, 11.8], BEAM, 10);
            self.put([x, 6.4, 0.], [0.55, 0.55, 13.8], BEAM, 10);
        }
        self.put([-9., 1.15, 11.3], [12.4, 0.45, 0.45], BEAM, TIMBER);

        for i in 0..11 {
            let x = -9.6 + i as f32 * 1.2;
            let (color, hem) = if i % 2 == 0 {
                (cloth, 0.95)
            } else {
                (0xf6e3c0, 0.75)
            };
            for k in 0..7 {
                let y = k as f32;
                self.put(
                    [x, 0.1 + y, 11.65 + y * 0.32],
                    [1.2, 1., 0.34],
                    color,
                    STONE,
                );
            }
            self.put([x, -0.05, 11.05], [1.2, 0.2, hem], color, STONE);
        }

        for i in 0..6 {
            let [x, y, z] = crate_base(i);
            let [w, _, h] = CRATE;
            self.put([x, y, z], CRATE, 0xc99a63, TIMBER);
            for level in [z, z + h - 0.22] {
                self.put(
                    [x - 0.07, y - 0.08, level],
                    [w + 0.14, 0.12, 0.22],
                    BEAM,
                    TIMBER,
                );
            }
            for edge in [x - 0.03, x + w - 0.25] {
                self.put([edge, y - 0.09, z], [0.28, 0.12, h], BEAM, 10);
            }
        }
    }

    fn cart(&mut self) {
        let [x, y, z] = CART;
        self.put(CART, [6.2, 3.4, 0.35], BEAM, TIMBER);
        for edge in [y, y + 3.12] {
            self.put([x, edge, z], [6.2, 0.28, 1.9], PLANK, TIMBER);
        }
        for edge in [x, x + 5.92] {
            self.put([edge, y, z], [0.28, 3.4, 1.9], PLANK, TIMBER);
            self.put(
                [edge - 0.03, y - 0.08, z - 0.1],
                [0.35, 0.15, 2.25],
                BEAM,
                10,
            );
        }
        for shaft in [y + 0.7, y + 2.5] {
            self.put([x - 3.1, shaft, z + 0.5], [3.2, 0.25, 0.25], BEAM, TIMBER);
        }
        for hub in [x + 1.1, x + 4.8] {
            for axle in [y - 0.42, y + 3.45] {
                for i in -4..=4 {
                    let r = (20. - (i * i) as f32).sqrt().round() * 0.27;
                    let start = [hub + i as f32 * 0.27 - 0.135, axle, 1.2 - r];
                    self.put(start, [0.27, 0.3, r * 2.], BEAM, TIMBER);
                }
                self.put(
                    [hub - 0.55, axle - 0.06, 0.65],
                    [1.1, 0.42, 1.1],
                    PLANK,
                    TIMBER,
                );
                self.put([hub - 0.2, axle - 0.14, 1.], [0.4, 0.6, 0.4], BEAM, TIMBER);
            }
        }
    }

    fn surroundings(&mut self, leaves: u32) {
        for [x, y, h] in [[5., 2.2, 1.9], [6.6, 3.4, 2.3], [-11.2, 2.6, 1.8]] {
            self.put([x, y, 0.], [1.5, 1.5, h], PLANK, 10);
            for level in [0.35, h - 0.5] {
                self.put(
                    [x - 0.07, y - 0.07, level],
                    [1.64, 1.64, 0.2],
                    0x65686a,
                    STONE,
                );
            }
            self.put([x + 0.15, y + 0.15, h], [1.2, 1.2, 0.08], BEAM, TIMBER);
        }

        for [x, y] in [[-9.2, -3.6], [-7.6, -5.2], [9.8, -1.4]] {
            self.put([x, y, 0.], [1., 1., 0.7], 0xb5643f, STONE);
            self.put([x + 0.1, y + 0.1, 0.7], [0.8, 0.8, 0.7], leaves, STONE);
            self.put([x + 0.3, y + 0.2, 1.4], [0.5, 0.5, 0.4], leaves, STONE);
        }
        for [x, y, h] in [[-12.2, -0.6, 6.6], [11., 2.6, 6.4]] {
            self.put([x, y, 0.], [0.45, 0.45, h], BEAM, 10);
            self.put([x - 0.1, y - 1.1, h - 0.3], [0.65, 1.7, 0.35], BEAM, TIMBER);
            self.put(
                [x - 0.18, y - 1.35, h - 1.65],
                [0.8, 0.8, 1.1],
                0xffd98a,
                19,
            );
            self.put(
                [x - 0.3, y - 1.47, h - 0.6],
                [1.05, 1.05, 0.22],
                BEAM,
                TIMBER,
            );
        }
        self.put([3.3, 0.95, 9.5], [1.1, 0.3, 0.25], BEAM, TIMBER);
        self.put([3.92, 1., 9.22], [0.12, 0.12, 0.3], BEAM, TIMBER);
        self.put([3.7, 0.75, 8.2], [0.7, 0.7, 0.95], 0xffd98a, 19);
        self.put([3.6, 0.65, 9.15], [0.9, 0.9, 0.2], BEAM, TIMBER);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terrain::{Framing, Interaction, Shot};

    #[test]
    fn market_contacts_follow_gpu_camera_at_phone_and_desktop_aspects() {
        for [width, height] in [[296., 324.], [520., 580.], [624., 816.], [610., 346.]] {
            let area = Slot {
                x: 75.5,
                y: 10.25,
                width,
                height,
            };
            let layout = project(area);
            let request = Request {
                size: [width as u32, height as u32],
                logical: [width, height],
                clip: [0., 0., 1., 1.],
                interactive: false,
                framing: Framing::Market(None),
                panels: [None; 2],
                world: World::Autumn,
                camera: Shot::Panorama.camera(),
                time: 0.,
                night: 1.,
                enter: 1.,
                gain: 1.,
                offset: [0.; 2],
                interaction: Interaction::default(),
            };
            let p = projection(&request, None).params;
            let [x, y, z] = CART;
            let cart = layout
                .slots
                .into_iter()
                .enumerate()
                .map(|(i, rect)| (rect, [x + 1. + i as f32 * 1.4, y - 0.2, z + 0.95]));
            for (rect, point) in std::iter::once((layout.keeper, CONTACT)).chain(cart) {
                let face = world_point(point);
                let axis = |a: usize| {
                    let dot: f32 = (0..3).map(|j| (face[j] - p[3][j]) * p[a][j]).sum();
                    dot * p[4][a] + p[4][a + 2]
                };
                let [u, v] = rect.center();
                assert!((u - area.x - (axis(0) + 1.) * width / 2.).abs() < 0.001);
                assert!((v - area.y - (1. - axis(1)) * height / 2.).abs() < 0.001);
                assert!(rect.x >= area.x && rect.x + rect.width <= area.x + width);
                assert!(rect.y >= area.y && rect.y + rect.height <= area.y + height);
            }
            assert!(layout.keeper.x + layout.keeper.width <= layout.slots[0].x);
        }
    }

    #[test]
    fn market_faces_are_finite_and_only_face_the_fixed_camera() {
        for world in World::ALL
            .into_iter()
            .chain([World::Island { seed: 37, biome: 5 }])
        {
            let faces = terrace(world);
            assert!(!faces.is_empty());
            assert!(faces.iter().all(|q| q.iter().all(|n| n.is_finite())));
            assert!(faces.iter().all(|q| matches!(q[3] as u32 % 8, 1 | 2 | 5)));
        }
    }
}
