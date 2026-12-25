//! Extend the built-in landmarks at their original threshold, in world coordinates.
//! The fixed maps all face south. The torii has a stone approach, not a cabin door.
use super::Porch;
use crate::terrain::{Quad, World, dress, lighting::LightField};

pub(in crate::terrain) fn refit(world: World, quads: &mut Vec<Quad>, light: &LightField) -> Porch {
    // Axis, spacing, exposed timber, tread, seat cushion. Leave the tree at (134, 74)
    // beside the cedar house intact by turning its landing towards the waterfall.
    let (axis, gap, beam, board, cloth) = match world {
        World::Spruce => (104., 7.25, 0x543628, 0xbf834f, 0x468c77),
        World::Frost => (108., 7.75, 0x493538, 0xb98966, 0x5087ab),
        World::Mesa => (108., 8., 0x893f2b, 0xe3a765, 0x229390),
        World::Sakura => (109., 8., 0x962c22, 0x9c6652, 0xe18190),
        World::Autumn => (108., 7.5, 0x64362a, 0xcb8444, 0xb34029),
        World::Island { .. } => unreachable!("generated islands have their own porch"),
    };
    let level = f64::from(world.elevation()) - 2.;
    if matches!(world, World::Spruce | World::Autumn | World::Frost) {
        // Only open the old front balustrade. The hearth, woodpile, window boxes
        // and side handrails all stay in the original mesh.
        quads.retain(|q| {
            let [x, y, z, ..] = *q;
            !(q[3] as u32 / 8 == 7
                && (97. ..=119.).contains(&x)
                && (81. ..=82.).contains(&y)
                && (level + 2. ..=level + 7.).contains(&f64::from(z))
                && q[1] + q[5] + q[8] <= 82.
                && (f64::from(z) > level + 2. || q[6] + q[9] > 0.))
        });
    }

    let mut deck = Landing {
        light,
        quads,
        axis,
        level,
        beam,
        board,
        cloth,
        edge: gap * 2. + 5.,
    };
    deck.foundation(world);
    deck.steps(world);
    for side in [-1., 1.] {
        deck.bench(side * gap);
        deck.wing(world, side);
    }

    let mark = |x: f64, y: f32, h: f64| [(axis + x) as f32, y, (level + h) as f32];
    Porch {
        places: [
            mark(0., 76.75, 0.),
            mark(-gap, 76., 3.),
            mark(gap, 76., 3.),
            mark(-2. * gap, 75., 0.),
            mark(2. * gap, 75., 0.),
        ],
        mirrored: false,
        spacing: gap as f32,
    }
}

struct Landing<'a> {
    light: &'a LightField,
    quads: &'a mut Vec<Quad>,
    axis: f64,
    level: f64,
    beam: u32,
    board: u32,
    cloth: u32,
    edge: f64,
}

impl Landing<'_> {
    // X is relative to the landing. Y stays absolute to join the original house.
    fn put(&mut self, [x, y, z]: [f64; 3], [w, d, h]: [f64; 3], color: u32, kind: u32) {
        dress::block(
            self.light,
            self.quads,
            self.axis + x,
            y,
            self.level + z,
            w,
            d,
            h,
            color,
            kind,
        );
    }

    fn foundation(&mut self, world: World) {
        let span = self.edge * 2.;
        let stone = world == World::Mesa;
        let kind = if stone { 0 } else { 7 };
        // Pairs of corbels bear on the cliff below, away from the river and its bridge.
        for x in [-12., 12.] {
            let foot = self.level - 18.;
            self.put([x, 77., -foot], [2.6, 3., foot - 3.], self.beam, kind);
            for i in 0..3 {
                let t = f64::from(i);
                self.put(
                    [x, 77., -6. + t],
                    [4.5 + t * 3., 4. + t * 2., 1.],
                    self.beam,
                    kind,
                );
            }
        }
        self.put([0., 77., -3.], [span - 1., 9., 2.], self.beam, kind);
        self.put([0., 77., -1.], [span, 12., 0.54], self.beam, kind);
        for i in 0..8 {
            let tint = if i % 3 == 0 {
                self.board - 0x080604
            } else {
                self.board
            };
            let y = 71.75 + 1.5 * i as f64;
            if world == World::Sakura && i >= 6 {
                // Stop either wing at the original stone stair, without a coplanar overlay.
                let width = self.edge - 7.;
                for side in [-1., 1.] {
                    let x = side * (7. + width / 2.);
                    self.put([x, y, -0.46], [width, 1.48, 0.46], tint, kind);
                }
            } else {
                self.put([0., y, -0.46], [span, 1.48, 0.46], tint, kind);
            }
        }
        // End grain and pegged joists below the lip of the deck.
        for i in -3..=3 {
            let x = i as f64 * (self.edge - 2.) / 3.;
            self.put([x, 76.5, -2.45], [1.45, 11.3, 1.42], self.beam, kind);
            self.put([x, 70.78, -2.21], [1., 0.18, 0.96], self.board, kind);
        }
    }

    fn steps(&mut self, world: World) {
        if world == World::Sakura {
            // The existing three stone treads begin at Y=80, Z=66.
            return;
        }
        let x = 109. - self.axis;
        if world == World::Mesa {
            for i in 1..3 {
                let h = i as f64;
                self.put(
                    [x, 80. + 2. * h, -1.],
                    [12. + (2. - h) * 2., 2., 1. + h],
                    self.board,
                    0,
                );
            }
        } else {
            self.put([x, 79.25, 0.], [10., 1.5, 0.78], self.board, 18);
            self.put([x, 79.25, 0.78], [10.4, 1.64, 0.22], 0xe2ac71, 18);
        }
    }

    fn bench(&mut self, x: f64) {
        for dx in [-2.65, 2.65] {
            self.put([x + dx, 76.5, 0.], [0.82, 3.1, 2.25], self.beam, 7);
            self.put([x + dx, 78.4, 0.], [0.76, 0.72, 5.2], self.beam, 7);
        }
        self.put([x, 76.5, 2.25], [7., 3.6, 0.45], self.board, 7);
        self.put([x, 76.4, 2.7], [6.7, 3.4, 0.3], self.cloth, 21);
        for z in [3.4, 4.5] {
            self.put([x, 78., z], [7., 0.42, 0.78], self.board, 7);
        }
    }

    fn lantern(&mut self, x: f64, y: f64, z: f64) {
        for h in [z, z + 2.65] {
            self.put([x, y, h], [2.1, 2.1, 0.36], 0x443237, 16);
        }
        self.put([x, y, z + 0.36], [1.72, 1.72, 2.29], 0xffc35c, 19);
        self.put([x, y, z + 3.01], [0.8, 0.8, 0.42], self.beam, 16);
    }

    fn wing(&mut self, world: World, side: f64) {
        let x = side * (self.edge - 1.);
        for y in [72., 81.8] {
            self.put([x, y, 0.], [1.3, 1.3, 4.], self.beam, 7);
        }
        for h in [1.2, 3.15] {
            self.put([x, 77., h], [0.74, 9.6, 0.6], self.beam, 7);
        }
        let end = x - side * 3.5;
        match world {
            World::Spruce => {
                // Timber outriggers carry a pair of long hanging miner's lamps.
                self.put([x, 81.8, 4.], [1.3, 1.3, 8.], self.beam, 10);
                self.put([x - side * 1.6, 81.8, 12.], [6.8, 1.3, 0.96], self.board, 7);
                self.put([end, 81.8, 9.43], [0.35, 0.35, 2.57], 0x403138, 16);
                self.lantern(end, 81.8, 6.);
                for i in 0..3 {
                    let t = i as f64;
                    self.put([x - side * t, 81.8, 9. + t], [1.28, 1.28, 1.], self.beam, 7);
                }
            }
            World::Frost => {
                self.lantern(x, 81.8, 4.);
                self.put([x, 81.8, 7.43], [2.45, 2.45, 0.54], 0xf1ffff, 11);
                self.put([x, 76.9, 3.75], [1.4, 11., 0.77], 0xe1f4ff, 11);
                self.put([end, 71.45, 0.], [7.8, 0.92, 0.36], 0xf0faff, 11);
                for (i, h) in [1.8, 0.8, 2.8, 1.5, 1.1].into_iter().enumerate() {
                    let u = x - side * (1. + i as f64 * 1.22);
                    self.put([u, 71., -h], [0.49, 0.52, h], 0xaddbfb, 11);
                }
            }
            World::Mesa => {
                // Continue the market's striped canvas in short side shades.
                self.put([x, 81.8, 4.], [1., 1., 7.], self.beam, 7);
                for i in 0..5 {
                    let u = x - side * i as f64 * 1.75;
                    let tint = if i % 2 == 0 { 0xa73e21 } else { 0xffdf98 };
                    self.put([u, 82., 11.], [1.75, 5., 0.62], tint, 8);
                    self.put([u, 79.75, 10.], [1.75, 0.5, 1.], tint, 8);
                }
                self.put([end, 82., 7.43], [0.3, 0.3, 3.57], self.beam, 16);
                self.lantern(end, 82., 4.);
                self.put([x, 72., 4.], [1.9, 1.9, 0.55], 0x23918b, 0);
            }
            World::Sakura => {
                self.lantern(x, 81.8, 4.);
                self.put([x, 81.8, 7.43], [3.6, 3.6, 0.58], 0x392e35, 9);
                self.put([x, 81.8, 8.01], [2.4, 2.4, 0.57], 0x392e35, 9);
                self.put([x, 72., 4.], [1.6, 1.6, 0.6], 0xffcb6f, 16);
                for i in 0..5 {
                    let u = x - side * (1. + i as f64 * 0.72);
                    self.put(
                        [u, 72. + (i % 3) as f64, 0.],
                        [0.43, 0.3, 0.07],
                        0xffacc7,
                        21,
                    );
                }
            }
            World::Autumn => {
                self.lantern(x, 81.8, 4.);
                for (dx, y, s) in [(0., 81., 3.2), (2.65, 81., 1.9), (1.7, 79., 1.55)] {
                    let u = end - side * dx;
                    self.put([u, y, 0.], [s, s, s], 0xe9681c, 21);
                    self.put([u, y, s], [0.5, 0.5, 0.6], 0x636731, 10);
                    for rib in [-0.22, 0.22] {
                        self.put(
                            [u + rib * s, y - s * 0.5, 0.],
                            [0.26, 0.16, s],
                            0xff9231,
                            21,
                        );
                    }
                }
            }
            World::Island { .. } => unreachable!(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_contact_lands_on_a_tread_or_a_cushion() {
        let light = LightField::from_quads(&[]);
        for world in World::ALL {
            let mut quads = Vec::new();
            let porch = refit(world, &mut quads, &light);
            for (i, [x, y, z]) in porch.places.into_iter().enumerate() {
                let seated = super::super::seated(i);
                let contact = quads.iter().find(|q| {
                    q[3] as u32 % 8 == 5
                        && (q[2] - z).abs() < 0.001
                        && x > q[0]
                        && x < q[0] + q[4]
                        && y > q[1]
                        && y < q[1] + q[8]
                });
                let face = contact.unwrap_or_else(|| panic!("{world:?} slot {i} has no support"));
                assert_eq!(face[3] as u32 / 8 == 21, seated);
            }
        }
    }
}
