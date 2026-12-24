//! Local detail is scheduled once, after the trails and water lanes are fixed.
use super::{CELLS, Colony, Slot, W, World};

impl Slot<'_> {
    fn planter(&mut self, x: f64, y: f64, z: f64, mode: usize) {
        self.put([x, y, z], [4.8, 1.3, 0.8], 0x875138, 7);
        self.put([x, y, z + 0.8], [4.5, 1.2, 0.31], 0x62843c, 21);
        let tint = [0xffdb43, 0x89cffa, 0xff7549, 0xff89af, 0xff9136, 0xedeaff][mode % 6];
        for (offset, h) in [(-1.42, 0.65), (0., 1.03), (1.42, 0.8)] {
            self.put([x + offset, y, z + 1.11], [0.18, 0.18, h], 0x476438, 21);
            let color = if offset == 0. { 0xfff5c4 } else { tint };
            self.put([x + offset, y, z + 1.11 + h], [0.79, 0.71, 0.62], color, 21);
        }
    }

    fn tools(&mut self, x: f64, y: f64) {
        for (u, h) in [(-0.55, 0.), (0.55, 0.), (0., 1.)] {
            self.put([x + u, y, h], [1., 1.9, 1.], 0x733f29, 7);
            self.put([x + u, y - 1., h + 0.1], [0.8, 0.1, 0.8], 0xe5ae73, 7);
        }
        let stump = x - 2.4;
        self.put([stump, y, 0.], [1.8, 1.7, 1.55], 0x75442c, 10);
        self.put([stump, y, 1.55], [1.68, 1.58, 0.18], 0xefbb7c, 21);
        self.put([stump, y, 1.73], [1.1, 0.53, 0.68], 0x687989, 16);

        let first = self.out.len();
        let [cx, cy, cz] = self.world([stump, y, 2.41]);
        self.put([stump, y, 2.41], [0.34, 0.34, 2.3], 0xd89450, 7);
        // Pitch the handle about the socket, including the reflected porch.
        let axis = usize::from(self.turn == 4);
        let (s, c) = if axis == 0 { (-0.6, 0.8) } else { (0.6, 0.8) };
        for q in &mut self.out[first..] {
            for j in [0, 4, 7] {
                let a = if j == 0 { [cx, cy][axis] as f32 } else { 0. };
                let b = if j == 0 { cz as f32 } else { 0. };
                let u = q[j + axis] - a;
                let h = q[j + 2] - b;
                q[j + axis] = a + u * c + h * s;
                q[j + 2] = b + h * c - u * s;
            }
        }
    }

    fn porch(&mut self, mode: usize, baked: bool) {
        if baked {
            // The cedar valleys already contain hand-modelled planters.
            self.crate_at(-5., -11.55, 0., 2.);
            self.crate_at(-4.75, -11.55, 2., 1.6);
            self.tools(6., -11.55);
            return;
        }

        // Attach the boxes to the sill at y=-9. Extend both ends of the
        // top step (x=-3..5, z=2), leaving the front door clear.
        self.planter(-5., -9.65, 4., mode);
        self.planter(6., -9.65, 4., mode);
        self.lantern(-2.8, -10.6, 13., 2.25);
        self.put([-4.5, -11.5, 1.], [3., 3., 1.], 0xb56734, 18);
        self.put([6., -11.5, 1.], [2., 3., 1.], 0xb56734, 18);
        self.crate_at(-4.5, -11.6, 2., 2.);
        self.crate_at(-4.25, -11.6, 4., 1.6);
        self.base[2] += 2.;
        self.tools(5.85, -11.95);
    }

    fn pier(&mut self, mode: usize, h: f64) {
        for i in 0..6 {
            self.put(
                [0., i as f64 * 0.83 + 0.39, h],
                [4., 0.78, 0.4],
                0xba8051,
                18,
            );
        }
        for x in [-1.5, 1.5] {
            for y in [0.65, 4.3] {
                self.put([x, y, 0.], [0.56, 0.56, h], 0x664533, 10);
            }
        }
        self.put([-1.6, 4.5, h + 0.4], [0.46, 0.46, 3.8], 0x573929, 10);
        self.put([-0.94, 4.5, h + 4.2], [1.78, 0.48, 0.32], 0x98623a, 7);
        self.lantern(-0.34, 4.5, h + 4.2, 0.61);

        if matches!(mode, 0 | 3) {
            self.put([1., -1., h], [0.84, 0.84, 1.5], 0x757c77, 0);
            self.put([1., -1., h + 1.5], [1.2, 1.2, 1.], 0xffc87a, 2);
            self.put([1., -1., h + 2.5], [1.9, 1.9, 0.41], 0x526365, 0);
            self.put([1., -1., h + 2.91], [0.76, 0.76, 0.5], 0x626e75, 0);
        } else {
            for x in [-1.4, -0.57, 0.23, 1.18] {
                self.put([x, -1., h], [0.72, 0.68, 0.35], 0x9d9187, 0);
                self.put([x, -1.36, h], [0.19, 0.18, 1.9 + x * 0.48], 0x7d973d, 21);
            }
        }
    }

    fn clearing(&mut self, kind: u32) {
        match kind {
            0 => {
                self.put([0., 0., 0.], [5.6, 5.2, 0.18], 0x70482d, 17);
                for x in [-2.4, 0., 2.4] {
                    self.put([x, 2.4, 0.18], [0.47, 0.47, 1.92], 0x805438, 10);
                }
                self.put([0., 2., 1.31], [5.58, 0.36, 0.52], 0xb88254, 7);
                for (x, y, h) in [(-1.6, -1., 1.5), (0.47, 0.76, 1.17), (1.56, -1.2, 1.83)] {
                    self.put([x, y, 0.18], [1.73, 1.62, h], 0xf27a14, 21);
                    self.put([x, y, 0.18 + h], [0.44, 0.44, 0.39], 0x66752a, 21);
                    self.put([x, y - 0.86, 0.2], [0.67, 0.12, h - 0.05], 0xff9c24, 21);
                }
            }
            1 => {
                self.put([0., 0., 0.], [0.6, 0.62, 4.42], 0x6f422a, 10);
                self.put([0., -0.53, 2.6], [4.4, 0.44, 1.58], 0xc58b51, 7);
                self.put([0., -0.8, 3.27], [2.55, 0.16, 0.27], 0xffedbe, 21);
                for z in [2.98, 3.56] {
                    self.put([0.77, -0.8, z], [0.48, 0.16, 0.31], 0xffedbe, 21);
                }
            }
            _ => {
                for y in [-1.7, 1.7] {
                    self.put([0., y, 0.], [5., 1.42, 1.32], 0x714931, 10);
                    self.put([0., y, 1.32], [4.84, 1.32, 0.19], 0xd89e69, 7);
                }
            }
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Patch {
    top: u8,
    mat: u8,
    blocked: bool,
}

fn site(x: i32, y: i32) -> usize {
    y as usize * W + x as usize
}

impl Slot<'_> {
    pub fn pockets(
        &mut self,
        world: World,
        mode: usize,
        seed: u32,
        island: Option<(&Colony, &[f32])>,
    ) {
        let mut land = vec![Patch::default(); CELLS];
        for q in self.out.iter() {
            let face = q[3] as usize;
            if face % 8 != 5 || q[2] < 14. {
                continue;
            }
            for j in q[1] as usize..((q[1] + q[8]).ceil() as usize).min(W) {
                for i in q[0] as usize..((q[0] + q[4]).ceil() as usize).min(W) {
                    let p = &mut land[j * W + i];
                    if q[2] >= f32::from(p.top) {
                        p.mat = (face / 8) as u8;
                        p.top = q[2].ceil() as u8;
                    }
                }
            }
        }

        let mut reserve = |x: f32, y: f32| {
            for j in (y - 7.) as usize..=((y + 7.) as usize).min(W - 1) {
                for i in (x - 7.) as usize..=((x + 7.) as usize).min(W - 1) {
                    land[j * W + i].blocked = true;
                }
            }
        };
        if let Some((c, _)) = island {
            c.reserve_water(&mut reserve);
        } else {
            for j in 11..=27 {
                let x = world.river(j as f32);
                reserve(x - 3., j as f32);
                reserve(x + 3., j as f32);
            }
        }

        let mut cabin = [109., 99., world.elevation()];
        let mut house = true;
        let mut pond = [world.river(19.), 19., 15.];
        let mut camp = false;
        if let Some((c, a)) = island {
            cabin = c.point(c.cx, c.cy, c.base);
            house = a[45] != 0. && matches!(c.home, 0 | 4);
            camp = c.scene == 6;
            pond = c.point(c.px, c.py, 15.);
            for j in (0..W).step_by(4) {
                for i in (0..W).step_by(4) {
                    if c.corridor(i as f32, j as f32) != 0 {
                        for y in j..j + 4 {
                            for x in i..i + 4 {
                                land[y * W + x].blocked = true;
                            }
                        }
                    }
                }
            }
        }
        let [cx, cy, _] = cabin;
        let mirror = island.is_some_and(|(_, a)| a[19] != 0.);
        if house && !matches!(mode, 2 | 3) {
            self.base = cabin.map(f64::from);
            self.turn = if mirror { 4 } else { 0 };
            let free = (-8..=8).all(|u| {
                (-13..=-9).all(|d| {
                    let [x, y, _] = self.world([u as f64, d as f64, 0.]);
                    !land[site(x as i32, y as i32)].blocked
                })
            });
            if free {
                self.porch(mode, island.is_none());
            }
        }

        // One bank with an unbroken five-cell water apron, selected near the
        // pond camera. Waterfalls and cascades have the wrong surface height.
        let mut best = None;
        let mut score = f32::INFINITY;
        for y in 7..137 {
            for x in 7..137 {
                let p = land[site(x, y)];
                if p.blocked || p.mat != 1 || p.top != 15 {
                    continue;
                }
                let behind = island.is_none() && x as f32 > pond[0];
                let cost = (x as f32 - pond[0]).abs()
                    + (y as f32 - pond[1]).abs()
                    + if behind { 30. } else { 0. };
                if cost >= score {
                    continue;
                }
                for (turn, (dx, dy)) in [(0, 1), (-1, 0), (0, -1), (1, 0)].into_iter().enumerate() {
                    let at = |u, d| land[site(x + u * dy + d * dx, y - u * dx + d * dy)];
                    let bank = at(0, -1);
                    if !(16..=20).contains(&bank.top) || !matches!(bank.mat, 0 | 6 | 11 | 12 | 17) {
                        continue;
                    }
                    if !(-2..2).all(|u| {
                        (-2..5).all(|d| {
                            let t = at(u, d);
                            !t.blocked
                                && if d < 0 {
                                    t.top == bank.top && t.mat == bank.mat
                                } else {
                                    t.top == 15 && t.mat == 1
                                }
                        })
                    }) {
                        continue;
                    }
                    best = Some((
                        [
                            x as f64 + 0.5 - dx as f64 * 0.5,
                            y as f64 + 0.5 - dy as f64 * 0.5,
                            15.,
                        ],
                        turn as u8,
                        bank.top - 15,
                    ));
                    score = cost;
                    break;
                }
            }
        }
        if let Some((pos, turn, height)) = best {
            self.base = pos;
            self.turn = turn;
            self.pier(mode, height as f64);
        }

        // Never scatter a second plot. Reject roofs, paths, and steep ground.
        let mut spot = None;
        let mut nearest = f32::INFINITY;
        if let Some((c, _)) = island.filter(|_| camp) {
            // The tent wall takes the sixth row. Fit both benches into
            // the five planks between the wall and the edge of the deck.
            let clear = (94..100).all(|i| {
                (20..25).all(|j| {
                    let [x, y, _] = c.point(i as f32 + 0.5, j as f32 + 0.5, 26.);
                    let cell = land[site(x as i32, y as i32)];
                    !cell.blocked && cell.top == 26 && cell.mat == 18
                })
            });
            if clear {
                self.base = c.point(97., 22.5, 26.).map(f64::from);
                self.turn = if mirror { 4 } else { 0 };
                self.clearing(2);
            }
            return;
        }

        for j in (8..136).step_by(4) {
            for i in (8..136).step_by(4) {
                let t = land[site(i, j)];
                let x = i as f32;
                let y = j as f32;
                if house && (x - cx).abs() < 17. && (y - cy).abs() < 18.
                    || !matches!(t.mat, 6 | 11 | 12)
                {
                    continue;
                }
                let cost = (x - cx).abs() + (y - cy).abs();
                if cost >= nearest || cost > 52. {
                    continue;
                }
                if !(i - 3..i + 3).all(|u| {
                    (j - 3..j + 3).all(|v| {
                        let cell = land[site(u, v)];
                        !cell.blocked && cell.top == t.top && cell.mat == t.mat
                    })
                }) {
                    continue;
                }
                nearest = cost;
                spot = Some([x as f64, y as f64, t.top as f64]);
            }
        }
        if let Some(origin) = spot {
            self.base = origin;
            self.turn = if mirror { 4 } else { 0 };
            self.clearing(seed % 2);
        }
    }
}
