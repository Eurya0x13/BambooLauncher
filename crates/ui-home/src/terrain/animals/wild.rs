//! Island actors, camera views, flight paths, and swimming lanes.
use super::{ABSENT, Joint, Path, across};

const ISLAND_SPECIES: [&str; 18] = [
    "熊猫", "雪狐", "沙狐", "兔子", "绵羊", "赤狐", "海鸥", "水鸟", "林鸟", "山羊", "奶牛", "小猪",
    "鸡群", "青蛙", "海龟", "猫咪", "灰狼", "小马",
];

const LANDMARKS: [&str; 8] = [
    "梯田", "庭院", "灯塔", "溪谷", "遗迹", "湖畔", "营地", "石拱",
];

#[derive(Clone, Copy, Debug, PartialEq)]
struct PoolPoint {
    pub x: f32,
    pub y: f32,
    pub s: f32,
}

#[derive(Clone, Debug, PartialEq)]
struct Pool {
    pub points: Vec<PoolPoint>,
    pub length: f32,
    spacing: f32,
}

pub struct Habitat {
    pub scene: usize,
    pub bio: i32,
    pub home: i32,
    pub cx: f32,
    pub cy: f32,
    pub base: f32,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub species: usize,
    pub px: f32,
    pub py: f32,
    pub swim: f32,
    pub guest: i32,
    pub phase: f32,
    pub(super) root: Joint,
    pub chimney: [f32; 3],
    pub vent: [f32; 3],
    pub falls: [[f32; 3]; 2],
    pub names: [&'static str; 3],
    pub near: [f32; 3],
    pub bees: [f32; 3],
    lift_profile: Option<[f32; 96]>,
    pool: Option<Pool>,
}

impl Habitat {
    pub fn point(&self, u: f32, v: f32, h: f32) -> [f32; 3] {
        transform_point(&self.root, u, v, h)
    }

    fn clearance(&self, columns: &[u8; 20736], u: f64, v: f64, r: f64) -> f64 {
        // Rounding before floor/ceil can include an entire extra ridge column.
        let (x, y) = if self.root.pos[0] != 0. {
            (144. - v, 144. - u)
        } else {
            (u, v)
        };
        let x0 = 0.0f64.max((x - r).floor()) as i32;
        let x1 = 144.0f64.min((x + r).ceil()) as i32;
        let y0 = 0.0f64.max((y - r).floor()) as i32;
        let y1 = 144.0f64.min((y + r).ceil()) as i32;
        let mut h = 0.0f64;

        for j in y0..y1 {
            for i in x0..x1 {
                h = h.max(columns[(i + 144 * j) as usize] as f64);
            }
        }

        h
    }

    pub fn lift(&self, angle: f32) -> f32 {
        let Some(profile) = self.lift_profile.as_ref() else {
            return 0.0;
        };

        const N: usize = 96;
        let cycle = 2.0f32 * std::f32::consts::PI;
        let p = (((angle / cycle) % 1.0 + 1.0) % 1.0) * N as f32;
        let i = p.floor() as i32;
        let mut delta = 0.0f32;

        for k in -4..=4 {
            let j = ((i + N as i32 + k) % N as i32) as usize;
            let next = (j + 1) % N;
            let h = profile[j] + (p - i as f32) * (profile[next] - profile[j]);
            delta += h * (5 - k.abs()) as f32;
        }

        delta / 25.0
    }

    pub(super) fn wake(&self, t: f32, yaw: f32) -> super::swim::Wake {
        let unit = self.pool.as_ref().map_or(1., |p| p.spacing).max(0.1);
        super::swim::Wake {
            station: Pool::distance(t) / unit,
            yaw,
            delay: unit / Pool::SPEED,
            river: false,
        }
    }

    pub fn reserve_water(&self, mut reserve: impl FnMut(f32, f32)) {
        if let Some(pool) = &self.pool {
            for p in &pool.points {
                let [x, y, _] = self.point(p.x, p.y, 15.);
                reserve(x, y);
            }
        }
    }

    pub fn paddle(&self, t: f32, gaps: f32) -> [f32; 3] {
        let Some(pool) = self.pool.as_ref() else {
            return [self.px, self.py, 0.];
        };
        pool.at(t, -gaps * pool.spacing)
    }

    pub(super) fn fish_lane(&self, t: f32, n: f32) -> [f32; 3] {
        if let Some(pool) = &self.pool {
            // The three ducks share one clock. Leap in the open arc between
            // the last duckling and the leader, even as they settle for sleep.
            let open = pool.length - 2. * pool.spacing;
            return pool.at(t, (0.39 + 0.22 * n) * open);
        }

        // Offshore, stay on the seaward side of the boat's bow.
        let (sin, cos) = (t * 1.1 + n * 1.38 + self.phase).sin_cos();
        [
            40. + 9. * sin,
            28. - 3.71 * cos,
            (3.71 * sin).atan2(9. * cos),
        ]
    }

    fn walk_route(&self, route: &Path, height: f32) -> Vec<[f32; 3]> {
        let mut points = Vec::new();
        let mut s = 0.0f32;
        while s < route.span + 4. {
            let p = route.at(s.min(route.span));
            points.push(self.point(p.x, p.y, route.floor(p) + height));
            s += 5.;
        }
        points
    }
}

impl Pool {
    const SPEED: f32 = 6.72;

    fn distance(t: f32) -> f32 {
        t * Self::SPEED + 2.47 * (t * 1.19).sin()
    }

    fn new(points: Vec<PoolPoint>, length: f32) -> Self {
        let limit = (length * 0.32).min(15.);
        let mut pool = Self {
            points,
            length,
            spacing: 10.75f32.min(limit),
        };

        // Distance along the shore overestimates clearance on a hairpin.
        // Bake the smallest gap that leaves room even at full compression.
        while pool.spacing < limit {
            let gap = pool.spacing * super::swim::MIN_GAP;
            let tight = pool.points.iter().any(|p| {
                let [x, y] = pool.along(p.s - gap);
                (p.x - x).hypot(p.y - y) < 7.2
            });
            if !tight {
                break;
            }

            pool.spacing = (pool.spacing + 0.5).min(limit);
        }

        pool
    }

    fn at(&self, t: f32, offset: f32) -> [f32; 3] {
        let s = Self::distance(t) + offset;
        let [x, y] = self.along(s);
        let [u, v] = self.along(s - 1.96);
        let [f, g] = self.along(s + 1.96);

        [x, y, (g - v).atan2(f - u)]
    }

    fn along(&self, s: f32) -> [f32; 2] {
        if self.points.is_empty() {
            return [0.0, 0.0];
        }
        if self.length <= 0.0 {
            return [self.points[0].x, self.points[0].y];
        }

        let samples = self.points.len();
        let d = ((s % self.length) + self.length) % self.length;
        let mut i = ((samples as f32 * d / self.length).floor() as usize).min(samples - 1);
        while i > 0 && self.points[i].s > d {
            i -= 1;
        }
        while i + 1 < samples && self.points[i + 1].s <= d {
            i += 1;
        }

        let p = &self.points[i];
        let q = &self.points[(i + 1) % samples];
        let end = if i + 1 == samples { self.length } else { q.s };
        let span = end - p.s;
        if span <= 0. {
            return [p.x, p.y];
        }
        let t = (d - p.s) / span;

        [across(p.x, q.x, t), across(p.y, q.y, t)]
    }
}

fn transform_point(root: &Joint, u: f32, v: f32, h: f32) -> [f32; 3] {
    if root.pos[0] != 0.0 {
        [144.0 - v, 144.0 - u, h]
    } else {
        [u, v, h]
    }
}

pub fn habitat(values: &[f32], bio: i32) -> Habitat {
    assert!(
        values.len() >= 43,
        "values must contain at least 43 elements"
    );

    let mirror = values[19] != 0.0;
    let scene = values[12] as usize;
    let home = values[20] as i32;
    let cx = values[22];
    let cy = values[23];
    let base = values[24];
    let x = values[25];
    let y = values[26];
    let z = values[27];
    let species = values[28] as usize;
    let px = values[30];
    let py = values[31];
    let swim = values[32];
    let guest = values[33] as i32;
    let phase = values[37] * 0.001;
    let lower = values[38];
    let upper = values[39];
    let lx = values[40];
    let ux = values[41];

    let root = if mirror {
        Joint {
            pos: [144.0, 144.0, 0.0],
            basis: [[0.0, -1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
        }
    } else {
        Joint::ROOT
    };

    let smoke = home == 0 || home == 4;
    let chimney = if smoke && bio != 2 && bio != 3 {
        transform_point(&root, cx - 7.0, cy + 4.0, base + 29.0)
    } else {
        [0.0, 0.0, -200.0]
    };
    let vent = [values[3], values[4], values[5]];
    let falls = if scene == 3 {
        let start = transform_point(&root, lx, lower - 4.0, 15.0);
        let end = transform_point(&root, ux, upper - 4.0, 23.0);
        [start, end]
    } else {
        [ABSENT; 2]
    };
    let mut names = [
        ISLAND_SPECIES[species],
        if guest >= 0 {
            ISLAND_SPECIES[guest as usize]
        } else {
            "水鸟"
        },
        LANDMARKS[scene],
    ];
    if scene == 0 && home == 5 {
        names[2] = "风车";
    }
    let mut near = [values[6], values[7], values[8]];
    if scene == 4 {
        near[2] = 46.0;
    }
    if vent[2] > 0.0 {
        names[2] = "火山口";
        near = vent;
    }

    Habitat {
        scene,
        bio,
        home,
        cx,
        cy,
        base,
        x,
        y,
        z,
        species,
        px,
        py,
        swim,
        guest,
        phase,
        root,
        chimney,
        vent,
        falls,
        names,
        near,
        bees: ABSENT,
        lift_profile: None,
        pool: None,
    }
}

pub fn plan_routes(
    field: &mut Habitat,
    columns: &[u8; 20736],
    track: Option<&Path>,
    visit: Option<&Path>,
) -> [[f32; 3]; 4] {
    if field.swim != 0. {
        swimming_lane(field, columns);
    }
    flight_paths(field, columns);

    let mirrored = field.root.pos[0] != 0.0;
    let species = field.species;
    let guest = field.guest;
    let scene = field.scene;

    let water = field.pool.as_ref().map(|pool| {
        pool.points
            .iter()
            .step_by(2)
            .map(|p| field.point(p.x, p.y, 15.4))
            .collect::<Vec<[f32; 3]>>()
    });
    let fallback = vec![field.point(field.x, field.y, field.z)];
    let (first, first_lake) = if species == 7 {
        match &water {
            Some(points) => (points.to_vec(), true),
            None => (fallback.clone(), false),
        }
    } else if let Some(route) = track {
        let height = if species == 0 { 7.0 } else { 3.0 };
        (field.walk_route(route, height), false)
    } else {
        (fallback.clone(), false)
    };
    let (second, second_lake) = if guest < 0 {
        match &water {
            Some(points) => (points.to_vec(), true),
            None => (fallback, false),
        }
    } else {
        (
            visit.map_or_else(Vec::new, |p| field.walk_route(p, 2.8)),
            false,
        )
    };

    // Share the camera's route samples. Both they and the nest candidates
    // are in the reflected island frame.
    if matches!(scene, 0 | 1) && !matches!(field.bio, 1 | 2) {
        place_bees(field, columns, [&first, &second]);
    }

    let facing = if mirrored { 0.54 } else { 1.03 };
    let front = if species == 0 {
        facing
    } else if mirrored {
        0.45
    } else {
        1.12
    };
    let wide = scene == 2 || scene == 4;
    let one = if wide {
        [0.8, 0.34, 3.65]
    } else {
        let tilt = if species == 7 { 0.55 } else { 0.37 };
        let zoom = if species == 0 { 4.08 } else { 4.46 };
        shot(&first, first_lake, front, tilt, zoom, columns)
    };
    let tilt_two = if guest < 0 { 0.53 } else { 0.44 };
    let zoom_two = if guest == 12 { 4.85 } else { 5.26 };
    let two = shot(&second, second_lake, facing, tilt_two, zoom_two, columns);
    let landmark = if field.vent[2] > 0.0 {
        [0.85, 0.78, 2.91]
    } else if scene == 2 {
        [0.71, 0.31, 2.43]
    } else if scene == 4 {
        [0.73, 0.48, 3.18]
    } else {
        let zoom = if scene == 7 {
            2.17
        } else if field.home == 5 {
            2.55
        } else {
            3.28
        };
        [facing, 0.48, zoom]
    };

    [[0.64, 0.52, 1.0], one, two, landmark]
}

// Judge every candidate heading over the entire route to avoid a second
// camera turn as soon as the subject leaves the initial waypoint.
fn shot(
    points: &[[f32; 3]],
    lake: bool,
    preferred: f32,
    tilt: f32,
    zoom: f32,
    columns: &[u8; 20736],
) -> [f32; 3] {
    let deltas: [f32; 13] = [
        0.0, 0.32, -0.32, 0.65, -0.65, 0.95, -0.95, 1.42, -1.42, 2.0, -2.0, 2.6, -2.6,
    ];
    let lake_rays = [0.0f32, -3.0, 3.0, -6.0, 6.0];
    let land_rays = [0.0f32, -3.0, 3.0];
    let rays: &[f32] = if lake { &lake_rays } else { &land_rays };
    let slopes = [tilt, tilt + 0.17, tilt + 0.34, 0.93];
    let mut best = 1.0e6f32;
    let mut view = [preferred, tilt, zoom];

    for &delta in &deltas {
        let angle = preferred + delta;
        let dx = angle.cos();
        let dy = -angle.sin();

        for &slope in &slopes {
            let rise = slope.tan();
            let mut loss = 0.36 * delta.abs() + 1.33 * (slope - tilt).abs();
            if loss >= best {
                continue;
            }

            for point in points {
                if loss >= best {
                    break;
                }
                let [u, v, h] = *point;

                for &side in rays {
                    let mut s = 2.0f32;
                    while s < 164.0 {
                        let i = (u + s * dx - side * dy).floor();
                        let j = (v + s * dy + side * dx).floor();
                        if i < 0.0 || i >= 144.0 || j < 0.0 || j >= 144.0 {
                            break;
                        }
                        let safe = if lake { (s * 0.36).min(4.4) } else { 0.0 };
                        let idx = i as usize + 144 * (j as usize);
                        let blocked = columns[idx] as f32 - (h + s * rise - safe);
                        if blocked > 0.0 {
                            let weight = if side != 0.0 { 0.22 } else { 1.32 };
                            loss += weight * blocked.min(6.0);
                            break;
                        }
                        s += 1.5;
                    }
                }
            }

            if loss < best {
                view = [angle, slope, zoom];
                best = loss;
            }
        }
    }

    view
}

fn place_bees(a: &mut Habitat, columns: &[u8; 20736], routes: [&[[f32; 3]]; 2]) {
    // Allow for the orbit, wing tips and the leading animal's head.
    let reach = [if a.species == 0 { 22. } else { 16. }, 15.];
    let penalty = |[x, y, _]: [f32; 3]| {
        let mut deficit = 0.0f32;

        for (route, radius) in routes.iter().zip(reach) {
            let distance = route
                .iter()
                .map(|p| (x - p[0]).powi(2) + (y - p[1]).powi(2))
                .fold(f32::INFINITY, f32::min);
            deficit = deficit.max(radius - distance.sqrt());
        }

        deficit * 5.
    };
    let sign = if a.scene == 1 { -1.0 } else { 1.0 };
    let offsets = [-15.0f32, -18., -21., -13., -9., 4., -24., 15., 21.];
    let dys = [-8.0f32, -13., -16., 8., 12., -4., -20., 18., 23., -24., 26.];
    let mut best = f32::INFINITY;

    for &o in &offsets {
        for &dy in &dys {
            let x = a.x - o * sign;
            let y = a.y + dy;
            if !(10.0..=134.0).contains(&x) || !(10.0..=134.0).contains(&y) {
                continue;
            }

            let cost = (o + 15.0).abs() * 0.5 + (dy + 8.0).abs() * 0.6 + penalty(a.point(x, y, 0.));
            if cost >= best {
                continue;
            }

            let z = a.clearance(columns, x.into(), y.into(), 7.0) as f32;
            let score = cost + (z - a.z).abs();
            if score < best {
                best = score;
                a.bees = [x, y, (z + 5.0).max(a.z + 7.0)];
            }
        }
    }
}

fn flight_paths(a: &mut Habitat, columns: &[u8; 20736]) {
    if a.species != 6 && a.species != 8 {
        return;
    }

    const N: usize = 96;
    // Smooth the altitude envelope over a full orbit before the first frame.
    let cycle = std::f64::consts::TAU;
    let gull = a.species == 6;
    let mut raw = [0.0f32; N];
    let mut profile = [0.0f32; N];

    for (i, height) in raw.iter_mut().enumerate() {
        let u = cycle * i as f64 / N as f64;
        let x = (if gull { 42.0 } else { a.x as f64 }) + (if gull { 28.0 } else { 17.0 }) * u.sin();
        let y = if gull {
            39.0 - 17.0 * u.cos()
        } else {
            a.y as f64 - 20.0 * (1.0 - u.cos())
        };
        let z = if gull {
            71.0 + 8.0 * (2.0 * u + 0.4).sin()
        } else {
            a.z as f64 + 18.0 * (u * 0.5).sin()
        };
        let radius = if gull { 12.0 } else { 7.0 };
        let ground = a.clearance(columns, x, y, radius);
        let rise = ground + (if gull { 10.0 } else { 4.0 }) - z;
        *height = rise.max(0.0) as f32;
    }

    for (i, height) in profile.iter_mut().enumerate() {
        let mut add = 0.0f32;
        for (j, &sample) in raw.iter().enumerate() {
            let d = (i as i32 - j as i32).abs() as f32;
            let falloff = d.min(N as f32 - d);
            add = add.max(sample - falloff * 1.38);
        }
        *height = add;
    }

    a.lift_profile = Some(profile);
}

// A summed-area table tests the clearance of the whole duck, not just its center.
fn swimming_lane(a: &mut Habitat, columns: &[u8; 20736]) {
    const SAMPLES: usize = 64;
    const BORDER: usize = 145;

    let mut reach = [0.0f32; SAMPLES];
    let max = if a.scene == 5 { 32.0 } else { 21.0 };
    let mut dry = [0u16; BORDER * BORDER];

    for j in 0..144usize {
        let mut row = 0u16;
        for i in 0..144usize {
            if columns[j * 144 + i] != 15 {
                row += 1;
            }
            dry[(j + 1) * BORDER + i + 1] = row + dry[j * BORDER + i + 1];
        }
    }

    let open = |x: f32, y: f32| -> bool {
        if !x.is_finite() || !y.is_finite() {
            return false;
        }

        let u = (x - 4.7).floor() as i32;
        let v = (y - 4.7).floor() as i32;
        let x1 = (x + 4.7).ceil() as i32;
        let y1 = (y + 4.7).ceil() as i32;
        if u < 0 || x1 > 144 || v < 0 || y1 > 144 {
            return false;
        }

        let u = u as usize;
        let v = v as usize;
        let x1 = x1 as usize;
        let y1 = y1 as usize;
        let left = dry[y1 * BORDER + x1] as u32 + dry[v * BORDER + u] as u32;
        let right = dry[y1 * BORDER + u] as u32 + dry[v * BORDER + x1] as u32;

        left == right
    };

    let loop_len = 2.0f32 * std::f32::consts::PI;
    for (i, edge) in reach.iter_mut().enumerate() {
        let w = i as f32 * loop_len / SAMPLES as f32;
        let dx = w.sin();
        let dy = -w.cos();
        let mut r = 0.0f32;

        while r < max {
            let [u, v, _] = a.point(a.px + dx * r, a.py + dy * r, 15.0);
            if !open(u, v) {
                break;
            }
            *edge = r;
            r += 0.5;
        }
    }

    let mut points: Vec<PoolPoint> = Vec::with_capacity(SAMPLES);
    let mut length = 0.0f32;
    for i in 0..SAMPLES {
        let w = i as f32 * loop_len / SAMPLES as f32;
        let mut best = max;
        for (j, &radius) in reach.iter().enumerate() {
            let d = (i as i32 - j as i32).abs() as f32;
            let ring = d.min(SAMPLES as f32 - d);
            best = best.min(radius + 0.85 * ring);
        }

        let r = best * (0.93 + 0.046 * (3.0 * w + a.phase).sin());
        let x = a.px + r * w.sin();
        let y = a.py - r * w.cos();
        if let Some(p) = points.last() {
            length += (x - p.x).hypot(y - p.y);
        }
        points.push(PoolPoint { x, y, s: length });
    }

    let first = points[0];
    let last = points[SAMPLES - 1];
    length += (first.x - last.x).hypot(first.y - last.y);
    a.pool = Some(Pool::new(points, length));
}

#[test]
fn collapsed_swimming_segments_keep_a_finite_position() {
    let p = PoolPoint {
        x: 4.,
        y: 6.,
        s: 0.,
    };
    let point = Pool::new(vec![p; 2], 0.);
    assert_eq!(point.along(-1.), [4., 6.]);

    let tip = PoolPoint { x: 8., s: 4., ..p };
    let lane = Pool::new(vec![p, p, tip, tip], 8.);
    assert_eq!(lane.along(-2.), [6., 6.]);
    assert_eq!(lane.along(4.), [8., 6.]);

    let collapsed = Pool::new(vec![tip, tip], 4.);
    assert_eq!(collapsed.along(0.), [8., 6.]);
}
