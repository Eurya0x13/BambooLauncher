use super::*;
use crate::terrain::generator;
use flate2::read::GzDecoder;
use std::io::Read;

fn baked(world: World) -> Vec<Quad> {
    let mut bytes = Vec::new();
    GzDecoder::new(world.mesh())
        .read_to_end(&mut bytes)
        .unwrap();
    bytemuck::cast_slice(&bytes[36 * 36 + 288 * 288..]).to_vec()
}

#[test]
fn baked_worlds_keep_their_original_cliffs() {
    for world in World::ALL {
        let mut mesh = baked(world);
        let original = mesh.clone();
        let field = LightField::from_quads(&mesh);
        furnish(world, &field, &mut mesh, None);

        assert_eq!(&mesh[..original.len()], &original);
        assert!(mesh[original.len()..].iter().all(|q| q[2] >= 14.));
    }
}

// Reconstruct every solid interval by crossing exposed X faces, independent
// of the generator's own roof test. Each bit is one level below z=64.
fn solid_columns(field: &generator::Field) -> Vec<u64> {
    let mut edges = vec![0u64; 145 * 144];
    for q in field.faces.as_chunks::<17>().0 {
        let [x, y, z, code, w, h] = std::array::from_fn(|i| q[i] as usize);
        if code % 8 >= 2 || z >= 64 {
            continue;
        }
        for row in y..y + w {
            edges[row * 145 + x] ^= ((1 << h) - 1) << z;
        }
    }

    for row in edges.chunks_exact_mut(145) {
        for i in 1..145 {
            row[i] ^= row[i - 1];
        }
        assert_eq!(row[144], 0);
    }
    edges
}

#[test]
fn cutaway_keeps_bedrock_and_water_sealed_across_all_biomes() {
    let mut orientations = [[false; 2]; 2];
    let mut max_added = 0;
    for mode in 0..6 {
        let mut found = 0;
        for n in (0..12u32).chain([71]) {
            let seed = if n == 0 {
                2175734977
            } else {
                n.wrapping_mul(2654435761)
            };
            let field = generator::field(seed, mode);
            let original = generator::original(seed, mode);
            assert_eq!(field.routes, original.routes);
            assert_eq!(field.anchors[..43], original.anchors[..43]);
            assert!((1..180000).contains(&(field.faces.len() / 17)));
            let a = &field.anchors;
            let width = a[46] as usize;
            if width == 0 {
                assert_eq!(field.faces, original.faces);
                continue;
            }

            found += 1;
            let start = a[43] as usize;
            let side = a[44] as usize;
            let height = a[47] as usize;
            let depth = a[48] as usize;
            orientations[a[19] as usize][side] = true;
            assert!((32..=48).contains(&width));
            assert_eq!(start % 4, 0);
            assert_eq!(width % 4, 0);
            assert!((14..=22).contains(&height));
            assert!((14..=20).contains(&depth));
            assert_ne!(a[52], 0.);
            assert_ne!(a[56], 0.);

            let added = field.faces.len().saturating_sub(original.faces.len()) / 17;
            assert!((1..3500).contains(&added));
            max_added = max_added.max(added);
            let before = solid_columns(&original);
            let after = solid_columns(&field);
            let cap = height + 6;
            let mut opening = 0;
            let mut ceiling = 0;
            for y in 0..144 {
                for x in 0..144 {
                    let i = y * 145 + x;
                    let d = if side == 1 { 143 - x } else { y };
                    let inside = (start..start + width).contains(&[x, y][side]) && d < depth;
                    let diff = before[i] ^ after[i];
                    if !inside {
                        assert_eq!(diff, 0);
                        continue;
                    }
                    assert_eq!(before[i] & ((1 << (cap + 8)) - 1), (1 << (cap + 8)) - 1);
                    assert_eq!(diff & 0b11111, 0);
                    assert_eq!(diff >> cap, 0);
                    // Every carved voxel with solid rock above it has a roof,
                    // even though the camera never sees that downward face.
                    ceiling += (diff & (after[i] >> 1)).count_ones();
                    if d == 0 {
                        opening += diff.count_ones();
                    }
                }
            }
            assert!(opening > 120);

            let mut water = 0;
            let mut glowing = 0;
            for q in field.faces.as_chunks::<17>().0 {
                let [x, y, z, code, w, h] = std::array::from_fn(|i| q[i] as usize);
                assert_ne!(code % 8, 4);
                let u = [x, y][side];
                let d = if side == 1 { 144 - x } else { y };
                if (start..start + width).contains(&u) && d <= depth && z <= cap {
                    if code / 8 == 20 {
                        assert!(matches!(mode, 1 | 3));
                        assert!(z <= 16);
                        glowing += w * h;
                    }
                    if code / 8 == 2 {
                        assert!(z >= 10);
                    }
                }
                if code / 8 != 1 {
                    continue;
                }
                let axis = code % 8 / 2;
                let mut span = [0; 3];
                span[(axis + 1) % 3] = w;
                span[(axis + 2) % 3] = h;
                if u + span[side] + 6 <= start || u >= start + width + 6 {
                    continue;
                }
                if (side == 1 && x + span[0] <= 144 - depth - 6) || (side == 0 && y >= depth + 6) {
                    continue;
                }
                assert!(matches!(mode, 1 | 3));
                assert_eq!((code % 8, z), (5, 8));
                for j in y..y + h {
                    for i in x..x + w {
                        let cell = j * 145 + i;
                        assert_ne!(after[cell] & 32, 0);
                        for adjacent in [cell - 1, cell + 1, cell - 145, cell + 145] {
                            assert_eq!(after[adjacent] & 192, 192);
                        }
                    }
                }
                water += w * h;
            }
            assert!(ceiling > 120);
            assert_eq!(glowing > 0, matches!(mode, 1 | 3));
            assert_eq!(water > 0, matches!(mode, 1 | 3));
        }
        assert!(found >= 2);
    }
    assert_eq!(orientations, [[true; 2]; 2]);
    eprintln!("Maximum added cave faces: {max_added}");
}

#[test]
fn anchor_micro_props_stay_outside_animal_corridor() {
    let mut blocks = 0;
    for n in 0..36u32 {
        let seed = n.wrapping_mul(2654435761);
        let biome = (n % 6) as u8;
        let field = generator::field(seed, biome);
        let (island, mesh, _, _, light) = field.geometry(seed, biome);
        let colony = &island.colony;
        let added = &mesh[island.pocket_start..];
        assert!(added.len() < 4000);
        for faces in added.chunks_exact(6) {
            blocks += 1;
            let top = faces[5];
            let x = top[0] + top[4] * 0.5;
            let y = top[1] + top[8] * 0.5;
            let (sky, sun) = light.sample(x, y);
            if top[6] == 0. && top[9] == 0. {
                assert!((top[13] - sky.clamp(0.30, 0.98)).abs() < 1e-5);
                assert!((top[17] - sun.clamp(0.06, 0.95)).abs() < 1e-5);
            }
            for q in faces {
                for u in [0., 0.5, 1.] {
                    for v in [0., 0.5, 1.] {
                        let x = q[0] + u * q[4] + v * q[7];
                        let y = q[1] + u * q[5] + v * q[8];
                        assert_eq!(colony.corridor(x, y), 0, "{seed} at {x},{y}");
                    }
                }
            }
        }
    }
    assert!(blocks > 40);
}

#[test]
fn preset_markets_keep_their_decks_clear_and_touch_ground() {
    for world in World::ALL {
        let mut mesh = baked(world);
        let field = LightField::from_quads(&mesh);
        furnish(world, &field, &mut mesh, None);
        crate::terrain::lodge::presets::refit(world, &mut mesh, &field);
        let first = mesh.len();
        crate::terrain::market::island::preset(world, &field, &mut mesh);

        let deck = mesh[first + 5];
        let floor = deck[2] - 1.;
        let mut highest = 0.0_f32;
        for q in &mesh[..first] {
            if q[3] as usize % 8 == 5
                && q[0] < deck[0] + deck[4]
                && q[0] + q[4] > deck[0]
                && q[1] < deck[1] + deck[8]
                && q[1] + q[8] > deck[1]
            {
                highest = highest.max(q[2]);
            }
        }

        assert_eq!(highest, floor, "{world:?}");
        assert!(mesh.len() - first < 400);
    }
}
