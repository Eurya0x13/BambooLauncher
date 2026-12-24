//! A wake follows the route, so a duckling never cuts through an inside bank.
use super::life::Spring1D;
use super::*;

const DOWN: f32 = 0.30;
const UP: f32 = DOWN + 1.40;
const FINISH: f32 = UP + 0.70;
pub(super) const MIN_GAP: f32 = 0.89;
const SAMPLE: f32 = 0.10;
const HISTORY: usize = 61;

#[derive(Clone, Copy, Default)]
pub(super) struct Wake {
    // Unwrapped route distance in units of one safe bill-to-tail gap.
    // Interpolate this instead of XY so a follower cannot cut across a bank.
    pub station: f32,
    pub yaw: f32,
    pub delay: f32,
    pub river: bool,
}

impl Wake {
    pub fn river(clock: f32, yaw: f32) -> Self {
        let delay = valley::GAP / valley::CURRENT;
        Self {
            station: clock / delay,
            yaw,
            delay,
            river: true,
        }
    }
}

#[derive(Default, Clone, Copy)]
pub(super) struct Swim {
    pub lag: f32,
    pub side: f32,
    pub dive: f32,
    pub shake: f32,
}

pub(super) struct Family {
    next: f32,
    age: f32,
    trail: [Wake; HISTORY],
    last: Wake,
    cursor: usize,
    sample: f32,
    spring: [Spring1D; 2],
    sway: f32,
}

impl Family {
    pub fn new(seed: u32) -> Self {
        Self {
            next: 14. + (seed % 3) as f32,
            age: -1.,
            trail: [Wake::default(); HISTORY],
            last: Wake::default(),
            cursor: 0,
            sample: -1.,
            spring: [Spring1D::default(); 2],
            sway: 0.,
        }
    }

    pub fn pace(&self) -> f32 {
        if self.age < 0. {
            return 1.;
        }
        ease_walk((self.age - UP) / 0.7)
    }

    pub fn pose(&self, n: usize) -> Swim {
        if n == 0 {
            let shake = ((self.age - UP) / 0.70).clamp(0., 1.);
            Swim {
                dive: ease_walk(self.age / DOWN) * (1. - ease_walk(shake * 1.65)),
                shake: (PI * shake).sin() * (37. * self.age).sin(),
                ..Swim::default()
            }
        } else {
            let lag = self.spring[..n].iter().map(|s| 1. + s.pos).sum();
            Swim {
                lag,
                side: (self.sway * 2.7 - n as f32 * 1.84).sin() * 0.20,
                ..Swim::default()
            }
        }
    }

    fn past(&self, delay: f32) -> Wake {
        let offset = (delay - self.sample).max(0.) / SAMPLE;
        let i = (offset as usize).min(HISTORY - 2);
        let a = self.trail[(self.cursor + HISTORY - i) % HISTORY];
        let b = self.trail[(self.cursor + HISTORY - i - 1) % HISTORY];
        Wake {
            station: across(a.station, b.station, offset.fract()),
            ..a
        }
    }

    fn follow(&mut self, dt: f32, current: Wake) {
        if self.sample < 0. {
            // Enter an already swimming family when the view opens.
            for (i, p) in self.trail.iter_mut().rev().enumerate() {
                p.station = current.station - i as f32 * SAMPLE / current.delay;
                p.yaw = current.yaw;
            }
            self.cursor = HISTORY - 1;
            self.sample = 0.;
            self.last = current;
        }
        self.sample += dt;
        self.sway += dt;
        if self.sample >= SAMPLE {
            self.sample -= SAMPLE;
            self.cursor = (self.cursor + 1) % HISTORY;
            self.trail[self.cursor] = Wake {
                station: across(current.station, self.last.station, self.sample / dt),
                ..current
            };
        }
        self.last = current;

        // Each gap tracks its own slice of the wake. When the adult stops,
        // the second gap only starts contracting after the first duckling.
        let count = if current.river { 1 } else { 2 };
        let (short, long) = if current.river {
            (-0.036, 0.014)
        } else {
            (MIN_GAP - 1., 0.022)
        };
        let mut ahead = current;
        for i in 0..count {
            let target = self.past(current.delay * (i + 1) as f32);
            let turn = 0.5 - 0.5 * (target.yaw - ahead.yaw).cos();
            let offset = (ahead.station - target.station - 1.) * 0.44;
            let offset = (offset + short * turn * 0.73).clamp(short, long);
            let gap = &mut self.spring[i];
            gap.step(offset, 6.8 - i as f32, 0.62, dt);
            gap.pos = gap.pos.clamp(short, long);
            ahead = target;
        }
    }

    pub fn advance(&mut self, dt: f32, point: Wake, awake: bool, deep: bool) -> bool {
        if awake {
            self.follow(dt, point);
            self.next -= dt;
            if self.age < 0. && self.next <= 0. && deep {
                self.age = 0.;
                self.next = 14. + (self.sway * 3.81).rem_euclid(2.);
            }
        }
        if self.age < 0. {
            return false;
        }

        let last = self.age;
        if !awake && self.age < UP {
            // Reverse the descent continuously if the light changes.
            self.age = UP + (1. - (self.age / DOWN).min(1.)) * 0.70 / 1.65;
        }
        self.age += dt;
        if self.age >= FINISH {
            self.age = -1.;
        }

        awake && (last < DOWN && self.age >= DOWN || last < UP && self.age >= UP)
    }

    pub fn due(&self, dt: f32) -> bool {
        self.next <= dt && self.age < 0.
    }
}

// The first water layer is four units deep. Reject exposed banks, rocks
// and falls under the whole arc of the moving bill, including map edges.
pub(super) fn deep_water(heights: &[u8], [x, y, _]: V3) -> bool {
    let margin = 5.2;
    if x.min(y) < margin || x.max(y) >= 144. - margin {
        return false;
    }
    let cell = |p: f32| p as usize / 4;

    (cell(y - margin)..=cell(y + margin)).all(|row| {
        let start = row * 36 + cell(x - margin);
        let end = row * 36 + cell(x + margin);
        heights[start..=end].iter().all(|&z| z == 15)
    })
}

impl Rig<'_> {
    pub(super) fn swimming(&self, n: usize) -> Swim {
        self.brain.as_ref().map_or_else(
            || Swim {
                lag: n as f32,
                ..Swim::default()
            },
            |b| b.family.pose(n),
        )
    }

    pub(super) fn diving_feet(&mut self, body: Joint, t: f32, dive: f32) {
        if dive < 0.04 {
            return;
        }

        for side in SIDES {
            let beat = side * (t * 23.).sin();
            let hip = v(-1.18, side * 0.91, 0.04);
            let leg = body.child(hip, 0., -0.36 + 0.59 * beat, side * 0.27);
            let toe = leg.child(v(0., 0., -1.47), 0., -0.41 + 0.42 * beat, 0.);

            self.block(leg, v(0., 0., -0.76), v(0.34, 0.35, 1.60), 0xe49047);
            self.block(toe, v(0.4, 0., 0.), v(1.23, 0.72, 0.26), 0xffb346);
            self.block(toe, v(0.82, 0., 0.), v(0.62, 1., 0.22), 0xffad47);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::read::GzDecoder;
    use std::io::Read;

    #[test]
    fn duck_dive_only_triggers_in_awake_deep_water() {
        let mut flock = Family::new(2);
        let point = v(20., 32., 1.7);
        let mut channel = [15; 1296];
        assert!(deep_water(&channel, point));
        channel[8 * 36 + 6] = 18;
        assert!(!deep_water(&channel, point));
        assert!(!deep_water(&channel, v(3., 4., 0.)));

        for (awake, deep) in [(false, true), (true, false)] {
            for _ in 0..1400 {
                assert!(!flock.advance(1. / 60., Wake::river(0., 0.), awake, deep));
                assert_eq!(flock.pose(0).dive, 0.);
            }
        }

        let mut splashes = 0;
        for tick in 1..=146 {
            splashes += usize::from(flock.advance(1. / 60., Wake::river(0., 0.), true, true));
            let pose = flock.pose(0);
            if (19..=102).contains(&tick) {
                assert!((pose.dive - 1.).abs() < 0.001);
                assert_eq!(flock.pace(), 0.);
            }
            if tick == 115 {
                assert!(pose.shake.abs() > 0.1);
            }
            assert_eq!(flock.pose(1).dive, 0.);
        }

        assert_eq!(splashes, 2);
        assert_eq!(flock.pose(0).dive, 0.);
        assert_eq!(flock.pace(), 1.);
    }

    #[test]
    fn dives_recur_in_clear_water_on_all_five_rivers() {
        for world in World::ALL {
            let mut heights = [0; 1296];
            GzDecoder::new(world.mesh())
                .read_exact(&mut heights)
                .unwrap();
            let mut brain = WorldBrain::step_deterministic(world.index() as u32, 0.);
            let mut last = 0.;
            let mut diving = false;

            for frame in 1..=6300 {
                let t = frame as f32 / 60.;
                brain.tick(t, Default::default(), 0., None, world == World::Frost);
                brain.swim(world, None, &heights, 0.);
                let pose = brain.family.pose(0);
                if pose.dive > 0. && !diving {
                    let elapsed = t - last;
                    assert!((13.99..22.02).contains(&elapsed), "{world:?}: {elapsed}");
                    last = t;
                }
                diving = pose.dive > 0.;
                assert!(t - last < 22.02, "{world:?} waited since {last}");
            }
        }
    }

    #[test]
    fn a_compressed_family_clears_the_inside_of_a_hairpin() {
        for (seed, biome) in [(2695682051, 4), (1872867248, 1), (784022533, 0)] {
            let (island, ..) = crate::terrain::generator::field(seed, biome).geometry(seed, biome);
            let a = &island.colony;
            assert!(a.swim > 6.);
            for k in 0..900 {
                let t = k as f32 / 30.;
                let [x, y, _] = a.paddle(t, 0.);
                let [u, v, _] = a.paddle(t, MIN_GAP);
                assert!((x - u).hypot(y - v) > 6.8, "{seed} at {t}");
            }
        }
    }

    #[test]
    fn following_a_turn_or_a_stop_closes_the_line_in_sequence() {
        let mut flock = Family::new(2);
        let mut first = 0.;
        let mut last = 0.;

        for i in 0..420 {
            let t = i as f32 / 60.;
            let sample = Wake {
                station: t.min(3.),
                yaw: 0.,
                delay: 1.,
                river: false,
            };
            flock.advance(1. / 60., sample, true, false);
            if i == 170 {
                assert!((flock.pose(1).lag - 1.).abs() < 0.001);
            }
            if i == 230 {
                first = flock.pose(1).lag;
                last = flock.pose(2).lag - first;
            }
        }

        assert!(first < last - 0.08, "{first} vs {last}");
        assert!(flock.pose(2).lag < 1.81);
        assert_ne!(flock.pose(1).side, flock.pose(2).side);
    }
}
