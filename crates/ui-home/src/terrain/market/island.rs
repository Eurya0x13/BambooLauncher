//! One voxel model for the animated island, static painter and baked valleys.
use super::{BEAM, PLANK, Quad, TIMBER, World, biome, dress};
use crate::terrain::lighting::LightField;

pub(in crate::terrain) type Part = [i32; 8];

pub(in crate::terrain) fn model(mode: usize) -> Vec<Part> {
    let mut parts = Vec::with_capacity(56);
    let mut put = |[x, y, z]: [i32; 3], [w, d, h]: [i32; 3], color: u32, material: u32| {
        parts.push([x, y, z, w, d, h, color as i32, material as i32]);
    };

    // Deck, counter and two tiers of mineral crates.
    put([-10, -7, 0], [20, 14, 1], PLANK, TIMBER);
    put([-9, 1, 1], [12, 5, 2], BEAM, TIMBER);
    put([-9, 1, 3], [12, 5, 1], PLANK, TIMBER);
    put([-8, 4, 4], [10, 2, 2], BEAM, TIMBER);
    let gems = [0x6bb8d0, 0xeb8356, 0x9a79c3, 0x76ba81, 0xe9b947, 0x5484ce];
    for (i, color) in gems.into_iter().enumerate() {
        let x = -8 + 4 * (i as i32 % 3);
        let row = i as i32 / 3;
        let y = 1 + 3 * row;
        let z = 4 + 2 * row;
        put([x, y, z], [3, 2, 2], 0xc99a63, TIMBER);
        put([x + 1, y, z + 2], [1, 2, 1], color, 21);
    }

    // Keep stripes broad enough to survive the small shelf previews.
    for x in [-9, 2] {
        put([x, 0, 1], [1, 1, 11], BEAM, TIMBER);
        put([x, 6, 1], [1, 1, 13], BEAM, TIMBER);
    }
    for i in 0..7 {
        let color = if i % 2 == 0 {
            super::cloth(mode)
        } else {
            0xf6e3c0
        };
        let x = -10 + i * 2;
        put([x, -1, 11], [2, 1, 2], color, 21);
        put([x, 0, 12], [2, 3, 1], color, 21);
        put([x, 3, 13], [2, 3, 1], color, 21);
        put([x, 6, 14], [2, 1, 1], color, 21);
    }
    put([3, 0, 9], [1, 1, 2], 0xffd27a, 20);

    // The cart sits in front of the open end of the stall.
    for x in [4, 8] {
        put([x, -6, 1], [1, 3, 2], 0x523a32, TIMBER);
    }
    put([3, -6, 3], [7, 3, 1], BEAM, TIMBER);
    put([3, -6, 4], [7, 3, 1], 0xd79858, TIMBER);
    parts
}

pub(in crate::terrain) fn preset(world: World, light: &LightField, quads: &mut Vec<Quad>) {
    // Highest ground under the platform in each of the five immutable meshes.
    let [x, y, z] = match world {
        World::Spruce | World::Frost => [122, 52, 40],
        World::Mesa => [16, 34, 28],
        World::Sakura => [98, 24, 28],
        World::Autumn => [102, 20, 28],
        World::Island { .. } => unreachable!(),
    };
    let mut blocks = model(biome(world));
    for u in [-9, 0, 8] {
        for v in [-6, 5] {
            let a = (x + u) as f32 + 0.5;
            let b = (y + v) as f32 + 0.5;
            let ground = quads
                .iter()
                .filter(|q| {
                    q[3] as usize % 8 == 5
                        && (q[0]..q[0] + q[4]).contains(&a)
                        && (q[1]..q[1] + q[8]).contains(&b)
                })
                .map(|q| q[2] as i32)
                .max()
                .expect("preset deck stands on dry ground");
            if ground < z {
                blocks.push([
                    u,
                    v,
                    ground - z,
                    1,
                    1,
                    z - ground,
                    BEAM as i32,
                    TIMBER as i32,
                ]);
            }
        }
    }
    for [u, v, h, w, d, depth, color, kind] in blocks {
        dress::block(
            light,
            quads,
            f64::from(x + u) + f64::from(w) * 0.5,
            f64::from(y + v) + f64::from(d) * 0.5,
            f64::from(z + h),
            w.into(),
            d.into(),
            depth.into(),
            color as u32,
            kind as u32,
        );
    }
}
