//! Faceted voxel reliefs mounted on the six crate fronts.
use super::{Builder, CRATE, crate_base};

// Each digit chooses both a facet tint and its depth above the wooden backing.
type Cut = [&'static str; 12];

const DIAMOND: Cut = [
    "....1111....",
    "..11566511..",
    ".1545664451.",
    ".1655534441.",
    "155542334441",
    "165433444431",
    "154334454331",
    "144344443321",
    ".1434443321.",
    ".1245333221.",
    "..11234211..",
    "....1111....",
];

const EMERALD: Cut = [
    "....1111....",
    "...156651...",
    "..16544551..",
    ".1655334451.",
    ".1543553241.",
    ".1543443241.",
    ".1433443231.",
    ".1433443231.",
    ".1332332231.",
    "..12433321..",
    "...123321...",
    "....1111....",
];

const INGOT: Cut = [
    "..............",
    "........1111..",
    "......1156651.",
    "....1156655421",
    "..115665544321",
    ".1566554433321",
    "1555544333221.",
    "145442332211..",
    ".134322211....",
    "..122211......",
    "...111........",
    "..............",
];

const REDSTONE: Cut = [
    "............",
    "......11....",
    ".....1561...",
    "....145431..",
    "...1533431..",
    "..154543221.",
    ".1534343351.",
    "154343323231",
    "143322434321",
    ".1223432211.",
    "..1122211...",
    "....111.....",
];

const LAPIS: Cut = [
    ".......111..",
    ".....115651.",
    "....1544331.",
    "...154335421",
    "..1654354321",
    "..154333241.",
    ".1453344321.",
    "1543433221..",
    "143323221...",
    ".1324411....",
    "..1221......",
    "...11.......",
];

// The lower shelf comes first, just like the interactive crate positions.
const MODELS: [(&Cut, [u32; 6]); 6] = [
    (
        &INGOT,
        [0x5c300c, 0xb46209, 0xe88b09, 0xffc51a, 0xffe962, 0xfffbd5],
    ),
    (
        &REDSTONE,
        [0x420c15, 0x820b1b, 0xc41920, 0xf52e2e, 0xff6544, 0xffb49c],
    ),
    (
        &LAPIS,
        [0x10193b, 0x16318c, 0x2051bb, 0x3270ea, 0x68aaff, 0xb8e2ff],
    ),
    (
        &DIAMOND,
        [0x083f49, 0x098797, 0x16bbca, 0x36e4eb, 0x93fcfa, 0xf5ffff],
    ),
    (
        &INGOT,
        [0x353441, 0x717082, 0x9a9baa, 0xc3c6d0, 0xe3e6ed, 0xffffff],
    ),
    (
        &EMERALD,
        [0x073c2b, 0x067734, 0x0bb34b, 0x23e569, 0x70ffa1, 0xe0ffeb],
    ),
];

impl Builder {
    pub(super) fn minerals(&mut self) {
        const PITCH: f32 = 0.132;
        for (slot, (cut, palette)) in MODELS.iter().enumerate() {
            let [x, y, z] = crate_base(slot);
            let left = x + (CRATE[0] - cut[0].len() as f32 * PITCH) * 0.5;
            let bottom = z + (CRATE[2] - cut.len() as f32 * PITCH) * 0.5;
            for (row, pixels) in cut.iter().rev().enumerate() {
                let line = pixels.as_bytes();
                let mut start = 0;
                while start < line.len() {
                    // Join adjacent voxels of the same depth into one prism.
                    let facet = line[start];
                    let length = line[start..].iter().take_while(|&&c| c == facet).count();
                    if facet != b'.' {
                        let index = usize::from(facet - b'1');
                        let depth = 0.12 + index as f32 * 0.036;
                        let u = left + start as f32 * PITCH;
                        let v = bottom + row as f32 * PITCH;
                        self.put(
                            [u, y - depth, v],
                            [length as f32 * PITCH, depth, PITCH],
                            palette[index],
                            256,
                        );
                    }
                    start += length;
                }
            }
        }
    }
}
