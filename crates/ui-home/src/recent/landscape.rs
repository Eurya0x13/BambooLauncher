//! Static pixel artwork. Use the scene already resolved by the shelf. No mesh or image reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scene {
    pub seed: u32,
    pub biome: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct Block {
    pub layer: i32,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

const SKY: i32 = 0;
const SUN: i32 = 1;
const RIDGE: i32 = 2;
const CAP: i32 = 3;
const WOOD: i32 = 4;
const NEAR: i32 = 5;

impl Scene {
    fn pick(self, x: i32, channel: u32) -> u32 {
        let a = (x as u32).wrapping_mul(0x9e37_79b9);
        let mut n = self.seed ^ a ^ channel.wrapping_mul(0x85eb_ca6b);
        n = (n ^ (n >> 16)).wrapping_mul(0x7feb_352d);
        n = (n ^ (n >> 15)).wrapping_mul(0x846c_a68b);
        n ^ (n >> 16)
    }

    // Integer value noise. Align the distant contour to the island's landform.
    fn hill(self, x: i32, period: i32, height: i32, layer: u32) -> i32 {
        let x = x + ((self.seed >> 21) & 7) as i32 * 3 + layer as i32 * 13;
        let left = x.div_euclid(period);
        let u = x.rem_euclid(period);
        let point = |n| (self.pick(n, layer) % (1 + height as u32)) as i32;
        (point(left) * (period - u) + point(left + 1) * u + period / 2) / period
    }

    fn ground(self, x: i32, layer: i32) -> i32 {
        let d = layer as u32 * 5;
        let detail = self.hill(x, 2, 3, d + 2);
        let mid = self.hill(x, 7, 7, d + 1);
        let base = 22 + 8 * layer;
        match self.biome {
            // Evergreen hills, sharp snow caps, dunes, cherry terraces, autumn canopy, basalt.
            0 => base + 11 - self.hill(x, 16, 12, d) - mid - detail,
            1 if layer == 0 => base + 9 - self.hill(x, 10, 18, d) - detail,
            1 => base + 11 - self.hill(x, 12, 12, d) - mid - detail,
            2 => base + 9 - self.hill(x, 20, 13, d) - self.hill(x, 10, 6, d + 1),
            3 => base + 8 - self.hill(x, 15, 12, d) - mid / 2,
            4 => base + 11 - self.hill(x, 17, 12, d) - mid - detail,
            _ => base + 9 - self.hill(x, 12, 10, d) - (mid / 3) * 3 - detail,
        }
    }

    pub fn blocks(self, width: i32, compact: bool, night: bool) -> Vec<Block> {
        let mut out = Vec::with_capacity((width * 6) as usize);
        let mut add = |layer, x, y, w, h| {
            out.push(Block {
                layer,
                x,
                y,
                width: w,
                height: h,
            });
        };
        let sun_x = if compact && width < 100 {
            width * 26 / 100
        } else if compact {
            width * 44 / 100
        } else {
            width * 56 / 100
        };
        let sun_y = if compact { 5 } else { 7 };
        let sun_size = if compact { 5 } else { 7 };
        if night {
            for x in (2..width).step_by(8) {
                let n = self.pick(x, 54);
                add(SKY, x + (n % 5) as i32, 2 + ((n >> 4) % 12) as i32, 1, 1);
            }
            add(SUN, sun_x + 4, sun_y, 2, 4);
            add(SUN, sun_x + 3, sun_y + 3, 2, 2);
            add(SUN, sun_x, sun_y + 4, 4, 2);
        } else {
            add(SUN, sun_x, sun_y, sun_size, sun_size);
        }

        let clouds = if compact {
            vec![(sun_x - 23, 12), (sun_x + 3, 9)]
        } else {
            vec![
                (width / 5, 9),
                (sun_x + 3, 12),
                (width * 7 / 10, 5),
                (width - 20, 15),
            ]
        };
        for (x, y) in clouds {
            let w = 10 + (self.pick(x, 22) % 9) as i32;
            add(SKY, x, y + 2, w, 1);
            add(SKY, x + 3, y + 1, w - 6, 1);
            add(SKY, x + 5, y, w / 3, 1);
        }

        for (level, ink) in [RIDGE, WOOD, NEAR].into_iter().enumerate() {
            let level = level as i32;
            let unit = if width > 200 { 2 } else { 1 };
            for col in (0..width).step_by(unit as usize) {
                let x = col / unit;
                let y = self.ground(x, level);
                add(ink, col, y, unit, 50 - y);
                if level == 0 {
                    if self.biome == 1 && y < 18 {
                        add(CAP, col, y, unit, 1 + (18 - y) / 2);
                    }
                    if self.biome == 5 && (x % 13 < 3 || x % 17 == 0) {
                        add(ink, col, y - 3, unit, 4);
                    }
                    continue;
                }

                let n = self.pick(x, 71 + level as u32);
                let h = (n % 4) as i32 + 4;
                if x % 5 != 0 || (n >> 4) % 5 < 2 {
                    continue;
                }
                match self.biome {
                    0 | 1 => {
                        add(ink, col, y - h, 1, h + 2);
                        add(ink, col - 1, y - h + 2, 3, h - 2);
                        add(ink, col - 2, y - h + 4, 5, h - 3);
                    }
                    2 if level == 2 && n % 3 == 0 => {
                        add(ink, col, y - h, 1, h + 1);
                        add(ink, col - 2, y - h + 2, 1, 2);
                        add(ink, col - 2, y - h + 3, 2, 1);
                        add(ink, col + 1, y - h + 2, 1, 1);
                    }
                    3 => {
                        add(ink, col, y - h, 1, h + 2);
                        add(ink, col - 2, y - h, 5, 4);
                        add(ink, col - 3, y - h + 1, 7, 2);
                        add(ink, col - 1, y - h - 1, 3, 1);
                    }
                    4 => {
                        add(ink, col, y - h, 1, h + 2);
                        add(ink, col - 1, y - h, 3, h - 1);
                        add(ink, col - 2, y - h + 2, 5, h - 3);
                    }
                    5 => {
                        add(ink, col, y - h, 2, h + 2);
                        add(ink, col + 2, y - h / 2, 2, h / 2 + 3);
                    }
                    _ => {}
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stable_across_reorder_and_different_within_each_biome() {
        for biome in 0..6 {
            let a = Scene {
                seed: 4000 + biome as u32,
                biome,
            };
            let b = Scene {
                seed: a.seed + 6,
                biome,
            };
            for (width, compact) in [(72, true), (140, true), (371, false)] {
                for night in [false, true] {
                    let art = a.blocks(width, compact, night);
                    assert_ne!(art, b.blocks(width, compact, night));
                    assert_eq!(art, a.blocks(width, compact, night));
                    assert!(art.iter().all(|r| r.width > 0 && r.height > 0));
                }
            }
        }
    }
}
