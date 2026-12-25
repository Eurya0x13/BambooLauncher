//! Jobs copy their results out before another request reuses the shared voxel field.
use super::{Quad, animals::Colony, lighting::LightField};
use image::RgbaImage;
use std::sync::Mutex;

static FIELD: Mutex<()> = Mutex::new(());
unsafe extern "C" {
    fn bamboo_island_mesh(seed: u32, biome: i32, excavate: bool) -> i32;
    fn bamboo_island_faces() -> *const u8;
    fn bamboo_island_markers() -> *const [i32; 57];
    fn bamboo_island_paths() -> *const [u8; 1376];
    fn bamboo_island_paint(seed: u32, biome: i32, night: i32, large: i32) -> *const u8;
    fn bamboo_island_porch() -> *const [f32; 17];
}

pub(crate) struct Field {
    pub(super) porch: super::lodge::Porch,
    pub faces: Vec<u8>,
    pub anchors: [f32; 57],
    pub routes: [u8; 1376],
}

pub(crate) fn field(seed: u32, biome: u8) -> Field {
    generate(seed, biome, true)
}

#[cfg(test)]
pub(crate) fn original(seed: u32, biome: u8) -> Field {
    generate(seed, biome, false)
}

fn generate(seed: u32, biome: u8, excavate: bool) -> Field {
    let _lock = FIELD.lock().unwrap_or_else(|e| e.into_inner());

    // SAFETY: all entry points operate on fixed, static storage in mesh.hh.
    // The generator checks the 17-byte face capacity before writing each record.
    unsafe {
        let bytes = bamboo_island_mesh(seed, i32::from(biome % 6), excavate) as usize;
        assert!((17..=180000 * 17).contains(&bytes));
        Field {
            porch: super::lodge::Porch::from_markers(*bamboo_island_porch()),
            faces: std::slice::from_raw_parts(bamboo_island_faces(), bytes).to_vec(),
            anchors: (*bamboo_island_markers()).map(|v| v as f32),
            routes: *bamboo_island_paths(),
        }
    }
}

pub(crate) fn poster(seed: u32, biome: u8, night: bool) -> RgbaImage {
    paint(seed, biome, night, false)
}

pub(crate) fn paint(seed: u32, biome: u8, night: bool, large: bool) -> RgbaImage {
    let _lock = FIELD.lock().unwrap_or_else(|e| e.into_inner());
    let (width, height) = if large { (768, 720) } else { (384, 360) };

    // SAFETY: light.hh fills width * height packed pixels. Copy before releasing FIELD.
    let rgba = unsafe {
        let ptr = bamboo_island_paint(seed, i32::from(biome % 6), night.into(), large.into());
        std::slice::from_raw_parts(ptr, (width * height * 4) as usize).to_vec()
    };

    RgbaImage::from_raw(width, height, rgba).unwrap()
}

pub(super) struct Island {
    pub colony: Colony,
    #[cfg(test)]
    pub pocket_start: usize,
    pub cave_lights: [[f32; 4]; 2],
    pub lights: [[f32; 3]; 3],
}

impl Field {
    pub(super) fn geometry(
        self,
        seed: u32,
        biome: u8,
    ) -> (Island, Vec<Quad>, Vec<u8>, Box<[u8]>, LightField) {
        let mut columns = [0u8; 144 * 144];
        let mut heights = vec![0u8; 36 * 36];
        let mut quads = Vec::with_capacity(self.faces.len() / 17 + 2048);

        let side = self.anchors[44] as usize;
        let start = self.anchors[43];
        let end = start + self.anchors[46];
        let cap = self.anchors[47] + 6.;
        let depth = self.anchors[48];

        for face in self.faces.as_chunks::<17>().0 {
            let mut quad = [0.; 21];
            let axis = usize::from(face[3] & 7) / 2;
            for i in 0..4 {
                quad[i] = f32::from(face[i]);
                quad[13 + i] = f32::from(face[9 + 2 * i]) / 255.;
                quad[17 + i] = f32::from(face[10 + 2 * i]) / 255.;
            }

            quad[4 + (axis + 1) % 3] = f32::from(face[4]);
            quad[7 + (axis + 2) % 3] = f32::from(face[5]);
            for i in 0..3 {
                quad[10 + i] = f32::from(face[6 + i]);
            }

            // Bit 0 of the two fractional bits selects cave lights. Bit 1
            // remains reserved for the independent animal contact shadow.
            if depth > 0. && quad[2] <= cap {
                let u = quad[side];
                let d = if side == 1 { 144. - quad[0] } else { quad[1] };
                if (start..=end).contains(&u) && d <= depth {
                    quad[3] += 0.25;
                }
            }

            quads.push(quad);
            if face[3] & 7 != 5 {
                continue;
            }

            let [x, y, w, h] = [face[0], face[1], face[4], face[5]].map(usize::from);
            let cell = x / 4 + y / 4 * 36;
            heights[cell] = heights[cell].max(face[2]);

            for j in y..y + h {
                for i in x..x + w {
                    let z = &mut columns[j * 144 + i];
                    *z = (*z).max(face[2]);
                }
            }
        }

        let colony = Colony::new(seed, biome, &self.anchors, &self.routes, &columns);
        // An unused half bit in the face code marks surfaces that can receive
        // a moving contact shadow. Most of the terrain is outside both paths.
        for quad in &mut quads {
            if colony.near_feet(quad[0], quad[1], quad[2]) {
                quad[3] += 0.5;
            }
        }

        let light = if depth > 0. {
            LightField::from_quads(&quads)
        } else {
            LightField::from_faces(&self.faces)
        };
        let roots = super::dress::dress(
            &light,
            seed,
            biome as usize,
            &self.faces,
            &columns,
            |x, y| colony.corridor(x, y),
            colony.scene,
            &mut quads,
        );
        colony.add_perch(&light, &mut quads);
        #[cfg(test)]
        let pocket_start = quads.len();
        super::dress::furnish(
            super::World::Island { seed, biome },
            &light,
            &mut quads,
            Some((&colony, &self.anchors)),
        );
        let lights = [13, 16, 9].map(|i| self.anchors[i..i + 3].try_into().unwrap());

        (
            Island {
                colony,
                lights,
                cave_lights: [49, 53].map(|i| self.anchors[i..i + 4].try_into().unwrap()),
                #[cfg(test)]
                pocket_start,
            },
            quads,
            roots,
            heights.into_boxed_slice(),
            light,
        )
    }
}
