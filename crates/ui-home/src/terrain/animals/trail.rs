//! Round each trail through its waypoints and bake the trips once per island.
//! The camera follows the continuous route, even during a jump.

use super::{PI, across, ease_walk, pounce::RunUp};

const ROAD_SPEEDS: [f32; 18] = [
    6.9, 12.4, 13.3, 12.8, 8.1, 12.4, 0.0, 0.0, 0.0, 11.8, 7.9, 8.8, 9.0, 11.2, 5.8, 10.4, 12.6,
    9.1,
];

fn bound01(x: f32) -> f32 {
    x.clamp(0.0, 1.0)
}

fn yaw_gap(a: f32, b: f32) -> f32 {
    let d = b - a;

    d.sin().atan2(d.cos())
}

fn cell_floor(v: f32) -> i32 {
    (v as i32) >> 2
}

fn ground(heights: &[u8; 1296], x: f32, y: f32) -> u8 {
    let x = x.clamp(0.0, 143.0);
    let y = y.clamp(0.0, 143.0);
    let ix = cell_floor(x) as usize;
    let iy = cell_floor(y) as usize;

    heights[ix + iy * 36]
}

fn surface_at(heights: &[u8; 1296], deck: Option<[f32; 2]>, x: f32, y: f32) -> u8 {
    if let Some(center) = deck
        && x >= center[0] - 24.0
        && x < center[0] + 24.0
        && (y - center[1]).abs() < 8.0
    {
        return 29;
    }

    ground(heights, x, y)
}

fn next_random(state: &mut u32) -> f32 {
    *state = (*state).wrapping_mul(1664525).wrapping_add(1013904223);

    (*state) as f32 / 4_294_967_296.0_f32
}

#[derive(Clone, Copy)]
pub(super) struct At {
    pub x: f32,
    pub y: f32,
    pub yaw: f32,
    pub j: usize,
    pub t: f32,
}

#[derive(Clone, Copy)]
struct Node {
    x: f32,
    y: f32,
    z: u8,
    action: u8,
    s: f32,
    dx: f32,
    dy: f32,
    edge: Option<f32>,
    first: f32,
    last: f32,
}

#[derive(Clone, Copy)]
struct Trip {
    p: Node,
    q: Node,
    dir: f32,
    wait: f32,
    accel: f32,
    duration: f32,
    speed: f32,
    depart: f32,
    arrive: f32,
    bias: f32,
    entering: f32,
    seat: bool,
    look: f32,
    turn: f32,
    ease_in: f32,
    ease_out: f32,
    begin: f32,
    alternate: bool,
    bounds: Option<Bounds>,
}

#[derive(Clone, Copy)]
pub(super) struct Pause {
    pub age: f32,
    pub duration: f32,
    pub alternate: bool,
}

#[derive(Clone, Copy)]
struct Bounds {
    stops: [f32; 4],
    count: usize,
    rise: usize,
}

impl Bounds {
    // A rabbit crosses one terrace per burst. Never split a jump at a
    // height change: both hind paws need a flat landing on the same side.
    fn between(l: Node, r: Node) -> Self {
        let span = r.s - l.s;
        let (left, right) = if l.z == r.z {
            (span * 0.5, span * 0.5)
        } else {
            (r.first - l.s - 4.1, r.s - r.last - 4.1)
        };
        let a = left.clamp(0., span * 0.42);
        let b = right.clamp(0., span * 0.42);
        let three = a.min(b) > 2.45 && span > 16.;

        let (mid, rise) = if three {
            let third = span / 3.;
            ([l.s + a.min(third), r.s - b.min(third)], 1)
        } else if a >= b {
            ([l.s + a, r.s], 1)
        } else {
            ([r.s - b, r.s], 0)
        };
        Self {
            stops: [l.s, mid[0], mid[1], r.s],
            count: if three { 3 } else { 2 },
            rise,
        }
    }

    fn sample(self, fraction: f32, l: Node, r: Node, dir: f32) -> Bound {
        let clock = bound01(fraction) * self.count as f32;
        let i = (clock as usize).min(self.count - 1);
        let beat = clock - i as f32;
        let j = if dir > 0. { i } else { self.count - 1 - i };
        let z = |index| f32::from(if index > self.rise { r.z } else { l.z });
        let dz = z(j + 1) - z(j);
        let phase = bound01((beat - 0.105) / 0.79);
        let p = if dir > 0. { phase } else { 1. - phase };
        let arc = 4. * p * (1. - p);
        let height = if dz == 0. {
            2.04
        } else {
            3.1 + dz.abs() * 0.75
        };
        let kick = ease_walk(beat / 0.09) * ease_walk((0.24 - beat) / 0.15);
        let land = ease_walk((beat - 0.75) / 0.15) * ease_walk((1. - beat) / 0.10);

        Bound {
            s: across(self.stops[j], self.stops[j + 1], p),
            z: across(z(j), z(j + 1), p) + height * arc,
            hop: arc,
            pitch: arc * (0.68 * (1. - 2. * phase) + 0.05 * dz * dir),
            crouch: kick + 0.64 * land,
        }
    }
}

struct Bound {
    s: f32,
    z: f32,
    hop: f32,
    pitch: f32,
    crouch: f32,
}

#[derive(Clone, Copy)]
pub(super) struct Step {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub yaw: f32,
    pub lead: f32,
    pub pause: Pause,
    pub drive: f32,
    pub hop: f32,
    pub tilt: f32,
    pub crouch: f32,
    pub stride: f32,
    pub swim: f32,
    pub rest: f32,
    pub sit: f32,
    pub climbing: f32,
    pub action: u8,
    pub ground: u8,
    pub camera: f32,
    pub lens: At,
}

impl Step {
    pub fn grounded(&self) -> bool {
        // Interpolated foot heights can differ slightly from an integer terrace
        // even after all four feet have cleared its edge.
        self.hop == 0.
            && self.climbing.abs() < 0.01
            && (self.z - f32::from(self.ground)).abs() < 0.02
    }
}

pub(super) struct Path {
    pub heights: [u8; 1296],
    pub deck: Option<[f32; 2]>,
    nodes: Vec<Node>,
    pub ground_strip: [u8; 1296],
    pub span: f32,
    lane: f32,
    kind: usize,
    trips: Vec<Trip>,
    period: f32,
    pub hunt: Option<RunUp>,
}

fn sample_at(nodes: &[Node], lane: f32, s: f32) -> At {
    let last = nodes.len() - 1;
    let mut j = 1;

    while j < last && s > nodes[j].s {
        j += 1;
    }

    let p = nodes[j - 1];
    let q = nodes[j];
    let len = q.s - p.s;
    let t = bound01((s - p.s) / len);
    let m = t * t * (3.0 - 2.0 * t);
    let b = t * (t - 1.0) * (t - 1.0) * len;
    let c = t * t * (t - 1.0) * len;
    let x = across(p.x, q.x, m) + b * p.dx + c * q.dx;
    let y = across(p.y, q.y, m) + b * p.dy + c * q.dy;
    let u = 6.0 * t * (1.0 - t) / len;
    let v = 3.0 * t * t - 4.0 * t + 1.0;
    let w = 3.0 * t * t - 2.0 * t;
    let dx = (q.x - p.x) * u + v * p.dx + w * q.dx;
    let dy = (q.y - p.y) * u + v * p.dy + w * q.dy;
    let yaw = dy.atan2(dx);

    At {
        x: x - lane * yaw.sin(),
        y: y + lane * yaw.cos(),
        yaw,
        j,
        t,
    }
}

// Only the two heights at each crossing may support the animal.
// Taller cliffs just outside the trail must never lift a planted foot.
fn landing_strip(nodes: &[Node], heights: &[u8; 1296], radius: f32) -> [u8; 1296] {
    let mut cells = [0u8; 1296];
    let pad = radius + 2.5;

    for n in 1..nodes.len() {
        let p = nodes[n - 1];
        let q = nodes[n];
        let dx = q.x - p.x;
        let dy = q.y - p.y;
        let length2 = dx * dx + dy * dy;
        let min_x = p.x.min(q.x);
        let min_y = p.y.min(q.y);
        let max_x = p.x.max(q.x);
        let max_y = p.y.max(q.y);
        let i0 = cell_floor(min_x - pad).max(0);
        let j0 = cell_floor(min_y - pad).max(0);
        let i1 = cell_floor(max_x + pad).min(35);
        let j1 = cell_floor(max_y + pad).min(35);

        for j in j0..=j1 {
            for i in i0..=i1 {
                let x = 4.0 * (i as f32) + 2.0;
                let y = 4.0 * (j as f32) + 2.0;
                let z = ground(heights, x, y);

                if z != p.z && z != q.z {
                    continue;
                }

                let u = x - p.x;
                let v = y - p.y;
                let f = bound01((u * dx + v * dy) / length2);
                let ex = u - f * dx;
                let ey = v - f * dy;

                if ex * ex + ey * ey <= pad * pad {
                    cells[(i + 36 * j) as usize] = z;
                }
            }
        }
    }

    cells
}

impl Path {
    pub fn new(
        heights: &[u8; 1296],
        deck: Option<[f32; 2]>,
        packet: &[u8],
        kind: usize,
        seed: u32,
        salt: u32,
        lane: f32,
    ) -> Option<Self> {
        let count = (*packet.first()?) as usize;

        if count < 2 || packet.len() < 4 + count * 4 {
            return None;
        }

        if kind >= ROAD_SPEEDS.len() {
            return None;
        }

        let start = packet[1] as usize;

        if start > count - 1 {
            return None;
        }

        let radius = packet[2] as f32;
        let mut nodes: Vec<Node> = Vec::with_capacity(count);
        let mut span = 0.0_f32;

        for j in 0..count {
            let t = 4 + j * 4;
            let x = packet[t] as f32;
            let y = packet[t + 1] as f32;
            let z = packet[t + 2];
            let action = packet[t + 3];

            if j > 0 {
                let dx = x - nodes[j - 1].x;
                let dy = y - nodes[j - 1].y;
                span += dx.hypot(dy);
            }

            nodes.push(Node {
                x,
                y,
                z,
                action,
                s: span,
                dx: 0.0,
                dy: 0.0,
                edge: None,
                first: span,
                last: span,
            });
        }

        let ground_strip = landing_strip(&nodes, heights, radius);
        let mut path = Path {
            heights: *heights,
            deck,
            nodes,
            ground_strip,
            span,
            lane,
            kind,
            trips: Vec::new(),
            period: 0.0,
            hunt: None,
        };

        path.shape();
        path.init_routine(start, seed, salt)?;
        if matches!(kind, 1 | 2 | 5 | 16) {
            path.hunt = path.hunting_ground();
        }

        Some(path)
    }

    // Test the swept takeoff and landing at bake time, not every frame.
    // The first 0.29 s of travel is on the acceleration ramp. Try a
    // shorter hop if the long one would touch the lip of a staircase.
    fn hunting_ground(&self) -> Option<RunUp> {
        for advance in [0.29, 0.23, 0.17] {
            for trip in &self.trips {
                let at = trip.begin + trip.wait - 0.19;
                let origin = self.walk(at);
                let clear = (0..=6).all(|i| {
                    let p = self.walk(at + advance * i as f32 / 6.);
                    p.grounded()
                        && p.ground == origin.ground
                        && (p.x - origin.x).hypot(p.y - origin.y) <= 2.15
                        && yaw_gap(p.yaw, origin.yaw).abs() < 0.32
                });
                if clear {
                    return Some(RunUp {
                        at,
                        advance,
                        repeat: 2. * self.period,
                    });
                }
            }
        }
        None
    }

    fn segment(&self, time: f32) -> (Trip, f32) {
        let offset = if self.kind == 0 { 1.68 } else { 0.19 };
        let t = (((time + offset) % self.period) + self.period) % self.period;
        let mut idx = self.trips.len() - 1;

        while idx != 0 && t < self.trips[idx].begin {
            idx -= 1;
        }

        let trip = self.trips[idx];
        (trip, t - trip.begin)
    }

    // Pick a stop on the current trip. The patrol clock only advances, even
    // when the direction of increasing route distance is backwards.
    pub fn rest_time(&self, time: f32) -> f32 {
        let (trip, local) = self.segment(time);
        let remaining = (trip.wait + trip.duration - local).max(0.);
        let mut ahead = 0.18;
        while ahead < remaining {
            let step = self.walk(time + ahead);
            if step.grounded() {
                return time + ahead;
            }

            ahead += 0.08;
        }

        time + remaining
    }

    pub fn return_home(&self, time: f32, sleep: f32) -> Step {
        let mut step = self.walk(time);
        let settle = ease_walk(sleep);
        step.drive *= 1. - settle;
        step.sit *= 1. - settle;
        step.rest *= 1. - settle;
        step.yaw += PI * settle;
        step
    }

    pub fn stride_length(&self) -> f32 {
        match self.kind {
            0 => 9.9,
            12 => 4.12,
            _ => 8.65,
        }
    }

    pub fn walk(&self, time: f32) -> Step {
        let panda = self.kind == 0;
        let turtle = self.kind == 14;
        let agile = matches!(self.kind, 1 | 2 | 5 | 9 | 12 | 15 | 16);
        let (trip, local) = self.segment(time);
        let u = (local - trip.wait).max(0.0);
        let half = u.min(trip.duration - u);
        let ramp = bound01(half / trip.accel);
        let ds = trip.speed
            * (if half < trip.accel {
                half * ramp * 0.5
            } else {
                half - trip.accel * 0.5
            });
        let mut s = if half == u {
            trip.p.s + trip.dir * ds
        } else {
            trip.q.s - trip.dir * ds
        };
        let mut f = self.at(s);
        let l = self.nodes[f.j - 1];
        let r = self.nodes[f.j];
        let (from, to) = if trip.dir > 0.0 { (l, r) } else { (r, l) };
        let dz = to.z as f32 - from.z as f32;
        let lens = f;
        let edge = r.edge.unwrap_or(r.s);
        let near = l.s.max(edge - 8.0);
        let far = r.s.min(edge + 8.0);
        let camera = across(l.z as f32, r.z as f32, ease_walk((s - near) / (far - near)));
        let mut floor = l.z as f32;
        let mut hop = 0.0_f32;
        let mut tilt = 0.0_f32;
        let mut crouch = 0.0_f32;
        let mut yaw = f.yaw + (if trip.dir < 0.0 { PI } else { 0.0 });
        let mut drive = ramp;
        let mut lead = 0.;
        let mut swim = 0.0_f32;
        let mut rest = 0.0_f32;
        let mut sit = 0.0_f32;
        let mut climbing = 0.0_f32;

        if turtle {
            swim = 1.0 - ease_walk((s - self.nodes[1].s - 1.0) / 12.0);
        }

        if let Some(bounds) = trip.bounds {
            let (l, r) = if trip.dir > 0. {
                (trip.p, trip.q)
            } else {
                (trip.q, trip.p)
            };
            let jump = bounds.sample(u / trip.duration, l, r, trip.dir);
            s = jump.s;
            hop = jump.hop;
            floor = jump.z;
            tilt = jump.pitch;
            crouch = jump.crouch;
            f = self.at(s);
            yaw = f.yaw + if trip.dir < 0. { PI } else { 0. };
        } else if self.kind == 13 {
            let frac = if trip.dir > 0.0 { f.t } else { 1.0 - f.t };
            let p = bound01((frac - 0.07) / 0.86);
            let level = across(from.z as f32, to.z as f32, p);
            let rise = 5.6 + dz.abs() * 0.61;

            hop = 4.0 * p * (1.0 - p);
            floor = level + hop * rise;
            tilt = hop * (0.79 * (1.0 - 2.0 * p) + 0.055 * dz);
            crouch = (1.0 - ease_walk(frac.min(1.0 - frac) * 6.5)) * drive;
            s = across(from.s, to.s, p);
            f = self.at(s);
            yaw = f.yaw + (if trip.dir < 0.0 { PI } else { 0.0 });
        } else if dz != 0.0 {
            if agile && dz.abs() >= 3.0 {
                let begin = l.s.max(r.first - 7.3);
                let end = r.s.min(r.last + 7.3);
                let phase = bound01((s - begin) / (end - begin));
                let q = if trip.dir > 0.0 { phase } else { 1.0 - phase };
                let air = q * (1.0 - q) * 4.0;

                hop = air;
                floor = across(from.z as f32, to.z as f32, q) + air * (2.28 + dz.abs() * 0.83);
                tilt = air * (0.65 * (1.0 - 2.0 * q) + 0.034 * dz);
                crouch = (1.0 - ease_walk(6.0 * q.min(1.0 - q))) * drive * 0.42;
            } else {
                let radius = if panda { 5.05 } else { 4.15 };
                let reach = radius * 0.88;
                let rise_at = |dx: f32| {
                    let center = edge - dx * trip.dir;
                    let begin = l.s.max((center - reach).min(r.s - 4.0));
                    let end = r.s.min((center + reach).max(l.s + 4.0));
                    let phase = ease_walk((s - begin) / (end - begin));

                    if trip.dir > 0.0 { phase } else { 1.0 - phase }
                };
                let fore = rise_at(radius);
                let rear = rise_at(-radius);

                climbing = fore - rear;
                tilt = (dz * climbing).atan2(2.0 * radius) * 0.85;
                floor = from.z as f32 + dz * (fore + rear) * 0.5 + climbing * 0.86;
            }
        }

        if local < trip.wait {
            let settle = ease_walk(local / trip.ease_in);
            let leave = ease_walk((local - trip.wait + trip.ease_out) / trip.ease_out);
            let turn_rate =
                trip.look.abs() * settle * (1.0 - settle) + trip.turn.abs() * leave * (1.0 - leave);

            let ahead = ease_walk((local + 0.22 - trip.wait + trip.ease_out) / trip.ease_out);
            lead = trip.turn * (ahead - leave);
            yaw = trip.entering + trip.look * settle + trip.turn * leave;
            rest = settle * (1.0 - leave);

            if trip.seat {
                sit = ease_walk((local - trip.ease_in) / 0.77)
                    * ease_walk((trip.wait - local - trip.ease_out) / 0.77);
            }

            drive = bound01(turn_rate) * 0.73;
        }

        let cycle = (s - trip.p.s) * trip.dir / self.stride_length() * PI * 2.0;
        let stride = if local < trip.wait {
            local * 10.64
        } else {
            cycle
        };

        Step {
            x: f.x,
            y: f.y,
            z: floor,
            yaw,
            lead,
            pause: Pause {
                age: local,
                duration: trip.wait,
                alternate: trip.alternate,
            },
            drive,
            hop,
            tilt,
            crouch,
            stride,
            swim,
            rest,
            sit,
            climbing,
            action: trip.p.action,
            ground: self.surface(f.x, f.y),
            camera,
            lens,
        }
    }

    pub fn surface(&self, x: f32, y: f32) -> u8 {
        surface_at(&self.heights, self.deck, x, y)
    }

    pub fn at(&self, s: f32) -> At {
        sample_at(&self.nodes, self.lane, s)
    }

    pub fn floor(&self, p: At) -> f32 {
        self.nodes[p.j - usize::from(p.t < 0.5)].z as f32
    }

    fn shape(&mut self) {
        let last = self.nodes.len() - 1;

        for j in 0..=last {
            let p = self.nodes[j.saturating_sub(1)];
            let q = self.nodes[(j + 1).min(last)];
            let len = q.s - p.s;
            let dx = (q.x - p.x) / len;
            let dy = (q.y - p.y) / len;

            self.nodes[j].dx = dx;
            self.nodes[j].dy = dy;
        }

        for j in 1..=last {
            let p = self.nodes[j - 1];
            let q = self.nodes[j];

            if p.z == q.z {
                continue;
            }

            // A diagonal riser meets the left and right paws at different times.
            let mut edges = [0.0_f32; 3];

            for (k, side) in [-2.0_f32, 0.0, 2.0].into_iter().enumerate() {
                let mut left = p.s;
                let mut right = q.s;

                for _ in 0..9 {
                    let s = (left + right) * 0.5;
                    let f = sample_at(&self.nodes, self.lane, s);
                    let x = f.x - side * f.yaw.sin();
                    let y = f.y + side * f.yaw.cos();
                    let z = self.surface(x, y);

                    if z == p.z {
                        left = s;
                    } else {
                        right = s;
                    }
                }

                edges[k] = (left + right) * 0.5;
            }

            self.nodes[j].edge = Some(edges[1]);
            self.nodes[j].first = edges[0].min(edges[1]).min(edges[2]);
            self.nodes[j].last = edges[0].max(edges[1]).max(edges[2]);
        }
    }

    fn init_routine(&mut self, start: usize, seed: u32, salt: u32) -> Option<()> {
        let last = self.nodes.len() - 1;
        let pace = *ROAD_SPEEDS.get(self.kind)?;
        let panda = self.kind == 0;
        let turtle = self.kind == 14;
        let hopper = self.kind == 3 || self.kind == 13;
        let high = self.nodes[last].z > self.nodes[0].z;
        let uphill = if high { last } else { 0 };
        let opposite = |d: usize| if d == last { 0 } else { last };
        let first = if (self.kind == 9 && start == last - 1) || turtle || panda {
            0
        } else if ((seed >> 9) & 1) != 0 {
            uphill
        } else {
            opposite(uphill)
        };
        let other = opposite(first);
        let traverse = self.nodes.len() == 7;
        let mountain = self.kind == 9 && self.nodes.len() == 6;
        let stops: Vec<usize> = if mountain {
            vec![start, 2, 0, other, start, other, 2, 0, start]
        } else if traverse {
            vec![start, first, other, start, first, other, start]
        } else {
            vec![start, first, other, start, other, first, start]
        };
        let stops = if self.kind == 3 {
            let mut each = vec![start];
            for pair in stops.windows(2) {
                let mut index = pair[0];
                while index != pair[1] {
                    if index < pair[1] {
                        index += 1;
                    } else {
                        index -= 1;
                    }
                    each.push(index);
                }
            }
            each
        } else {
            stops
        };
        let mut state = seed ^ salt.wrapping_add(1).wrapping_mul(0x44fb_9d61);
        let mut trips = Vec::with_capacity(stops.len() - 1);

        for i in 0..stops.len() - 1 {
            let p = self.nodes[stops[i]];
            let q = self.nodes[stops[i + 1]];
            let speed = pace * (0.93 + 0.23 * next_random(&mut state));
            let dir = if q.s > p.s { 1.0_f32 } else { -1.0 };
            let distance = (q.s - p.s).abs();
            let accel = if hopper {
                0.15
            } else if turtle {
                0.55
            } else {
                0.34
            };
            let bounds = (self.kind == 3).then(|| {
                if dir > 0. {
                    Bounds::between(p, q)
                } else {
                    Bounds::between(q, p)
                }
            });
            let duration = distance / speed + accel;
            let (duration, speed) = if let Some(b) = bounds {
                let duration = duration.clamp(0.39 * b.count as f32, 0.54 * b.count as f32);
                (duration, distance / (duration - accel))
            } else {
                (duration, speed)
            };
            let mut dwell = if p.action == 3 { 2.05 } else { 1.54 };

            if panda && p.action == 4 {
                dwell = 4.25;
            } else if mountain && stops[i] == 2 {
                dwell = 0.73;
            } else if i == 0 {
                dwell = if salt != 0 { 0.52 } else { 0.75 };
            }

            let pause = next_random(&mut state);
            let alternate = i % 2 == 1;
            let wait = match self.kind {
                3 => 0.8 + pause * 0.8,
                4 | 9..=11 | super::FOAL if self.deck.is_none() && p.action == 1 => {
                    2.85 + pause * 0.75
                }
                15 if alternate => 4.12 + pause * 0.29,
                15 => 4.94 + pause * 0.23,
                _ => dwell + pause * (if i != 0 { 0.9 } else { 0.59 }),
            };
            let heading_offset = if dir > 0.0 { 0.0 } else { PI };
            let depart = self.at(p.s).yaw + heading_offset;
            let arrive = self.at(q.s).yaw + heading_offset;
            let bias = next_random(&mut state) - 0.5;

            trips.push(Trip {
                alternate,
                bounds,
                p,
                q,
                dir,
                wait,
                accel,
                duration,
                speed,
                depart,
                arrive,
                bias,
                entering: 0.0,
                seat: false,
                look: 0.0,
                turn: 0.0,
                ease_in: 0.0,
                ease_out: 0.0,
                begin: 0.0,
            });
        }

        // Reserve time for reversing at both ends, including the loop boundary.
        let mut period = 0.0_f32;
        let count = trips.len();

        for i in 0..count {
            let entering = trips[(i + count - 1) % count].arrive;
            let seat = panda && trips[i].p.action == 4;
            let front = if seat {
                -0.88
            } else {
                entering + trips[i].bias * 0.64
            };
            let look = yaw_gap(entering, front);
            let turn = yaw_gap(front, trips[i].depart);
            let ease_in = if seat { 0.84 } else { 0.28 + 0.22 * look.abs() };
            let ease_out = if seat { 0.84 } else { 0.28 + 0.21 * turn.abs() };
            let wait = trips[i].wait.max(ease_in + ease_out + 0.11);
            let begin = period;

            period += trips[i].duration + wait;

            let trip = &mut trips[i];
            trip.entering = entering;
            trip.seat = seat;
            trip.look = look;
            trip.turn = turn;
            trip.ease_in = ease_in;
            trip.ease_out = ease_out;
            trip.wait = wait;
            trip.begin = begin;
        }

        self.trips = trips;
        self.period = period;
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Expression, Motion, posture};
    use crate::terrain::generator;

    #[test]
    fn rabbits_scan_then_bound_in_bursts_and_land_on_level_ground() {
        for (seed, biome) in [(556629266, 0), (2413168761, 2)] {
            let (world, ..) = generator::field(seed, biome).geometry(seed, biome);
            let c = &world.colony;
            let path = c.visit.as_ref().unwrap();
            assert_eq!(path.kind, 3);

            for trip in &path.trips {
                assert!((0.8..=1.6).contains(&trip.wait));
                let time = trip.begin - 0.19;
                let mut up = false;
                let mut jumps = 0;

                for i in 0..=180 {
                    let t = time + trip.wait + trip.duration * i as f32 / 180.;
                    let step = path.walk(t);
                    let [x, y, _] = c.point(step.x, step.y, step.z);
                    assert!(c.corridor(x, y) > 0);
                    let airborne = step.hop > 0.001;
                    jumps += usize::from(!up && airborne);
                    if !airborne {
                        assert!(step.grounded(), "{seed} at {t}");
                    }
                    up = airborne;
                }

                assert!((2..=3).contains(&jumps));
                let mut nose = Expression::default();
                let m = Motion {
                    path,
                    step: path.walk(time + 0.04),
                };
                posture::rabbit(&m, &mut nose);
                assert!(nose.sniff > 0.9);
            }
        }
    }

    #[test]
    fn a_cat_only_lifts_its_paw_or_arch_after_a_long_awake_stop() {
        let seed = 3962276429;
        let (world, ..) = generator::field(seed, 4).geometry(seed, 4);
        let path = world.colony.visit.as_ref().unwrap();
        assert_eq!(path.kind, 15);

        for (index, trip) in path.trips.iter().enumerate() {
            let pose = |age: f32, rest| {
                let m = Motion {
                    path,
                    step: path.walk(trip.begin + age - 0.19),
                };
                let mut e = Expression {
                    rest,
                    ..Expression::default()
                };
                let cat = posture::Cat::pose(&m, &mut e);
                (cat.paw, cat.stretch)
            };

            assert_eq!(pose(2.18, 0.), (0., 0.));
            assert_eq!(pose(2.72, 1.), (0., 0.));
            assert_eq!(pose(trip.wait - 0.05, 0.), (0., 0.));
            if index % 2 == 0 {
                assert_eq!(pose(2.76, 0.), (1., 0.));
            } else {
                let (paw, arch) = pose(2.65, 0.);
                assert_eq!(paw, 0.);
                assert!(arch > 0.99);
                assert_eq!(pose(3.15, 0.), (0., 0.));
            }
        }
    }

    #[test]
    fn seeded_canines_launch_and_land_on_the_same_cleared_terrace() {
        for (seed, biome) in [
            (3962276429, 4),
            (2413168761, 2),
            (533286834, 5),
            (1547191060, 1),
        ] {
            let (world, ..) = generator::field(seed, biome).geometry(seed, biome);
            let c = &world.colony;
            let path = c.track.as_ref().unwrap();
            let spot = path.hunt.unwrap();
            let start = path.walk(spot.at);
            assert_eq!(spot.repeat, 2. * path.period);

            for frame in 0..=60 {
                let p = path.walk(spot.at + spot.advance * frame as f32 / 60.);
                let [x, y, _] = c.point(p.x, p.y, p.z);
                assert!(c.corridor(x, y) > 0);
                assert!(p.grounded() && p.ground == start.ground);
                assert!((p.x - start.x).hypot(p.y - start.y) <= 2.2);
            }
        }
    }
}
