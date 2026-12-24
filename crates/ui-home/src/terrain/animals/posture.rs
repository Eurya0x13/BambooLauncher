//! Small motions layered over a planted stop. All timing is local to the
//! trip, so an interruption or a change of view cannot skip a paw stroke.
use super::{Cub, Expression, Joint, Motion, PI, Rig, V3, across, ease_walk, v};

#[derive(Default)]
pub(super) struct Cat {
    pub seat: f32,
    pub stretch: f32,
    pub paw: f32,
    rub: f32,
}

impl Cat {
    pub fn pose(m: &Motion<'_>, e: &mut Expression) -> Self {
        let age = m.pause.age - 2.2;
        if age <= 0. || m.pause.duration <= 2.2 || m.rest <= 0. {
            return Self::default();
        }

        let awake = m.rest * (1. - e.rest) * (1. - e.flutter);
        if m.pause.alternate {
            let stretch = (PI * (age / 0.9).min(1.)).sin().max(0.) * awake;
            e.yaw *= 1. - stretch;
            e.pitch += 0.26 * stretch;
            e.happy = e.happy.max(0.78 * stretch);
            return Self {
                stretch,
                ..Self::default()
            };
        }

        let seat = ease_walk(age / 0.31) * ease_walk((1.83 - age) / 0.35) * awake;
        let paw = ease_walk((age - 0.13) / 0.33) * ease_walk((1.64 - age) / 0.32) * seat;
        let rub = (1. - ((age - 0.41) * 4.8 * PI).cos()) * 0.5 * paw;
        e.yaw = across(e.yaw, 0.16 - 0.33 * rub, seat);
        e.pitch = across(e.pitch, -0.56 + 0.22 * rub, seat);
        e.roll += 0.18 * rub;
        e.lick = paw - rub;
        e.happy = e.happy.max(0.73 * rub);

        Self {
            seat,
            paw,
            rub,
            stretch: 0.,
        }
    }

    pub fn pitch(&self) -> f32 {
        0.37 * self.seat - 0.31 * self.stretch
    }
}

impl Rig<'_> {
    // The cheek moves with both the nod and the bent spine. Transform its
    // contact point back into the unskewed, scaled frame of the foreleg.
    pub(super) fn wash_face(
        &mut self,
        body: Joint,
        head: Joint,
        cub: Cub,
        cat: &Cat,
        (shoulder, floor): (V3, V3),
    ) {
        let touch = head.point(v(
            3.58 - 0.34 * cat.rub,
            -0.6 - 1.56 * cat.rub,
            -2.16 + 1.38 * cat.rub,
        ));
        let local = body.basis.map(|axis| {
            let mut dot = 0.;
            let mut scale = 0.;
            for i in 0..3 {
                dot += axis[i] * (touch[i] - body.pos[i]);
                scale += axis[i] * axis[i];
            }
            dot / scale
        });
        let p = cat.paw;
        let mut paw = std::array::from_fn(|k| across(floor[k], local[k], p));
        paw[0] += 3.3 * p * (1. - p);
        paw[1] -= 4.2 * p * (1. - p);

        let elbow = v(
            across(shoulder[0], paw[0], 0.45) - 0.43 * p,
            across(shoulder[1], paw[1], 0.56) - p * (0.86 - 0.41 * cat.rub),
            across(shoulder[2], paw[2], 0.5) - 0.79 * p,
        );
        self.link(body, shoulder, elbow, 1.32, 1.22, cub.coat);
        self.link(body, elbow, paw, 1.24, 1.16, cub.coat);
        let wrist = body.child(paw, 0., p * 0.94, -0.22 * cat.rub);
        self.block(wrist, [0.; 3], v(1.9, 1.32, 0.63 + 0.47 * p), cub.paw());
    }
}

pub(super) fn rabbit(m: &Motion<'_>, e: &mut Expression) {
    let still = (1. - e.rest) * (1. - e.flutter);
    let age = m.pause.age;
    let settle = ease_walk((0.49 - age) / 0.25);
    let twitch = (age * 36.).sin() * settle;
    let radar = (2. * PI * age / m.pause.duration).sin();
    e.ear += still * (m.rest * (0.71 + 0.85 * radar) - 0.93 * m.hop);
    e.yaw = across(e.yaw, 0.44 * radar, m.rest * still);
    e.pitch += still * (0.14 * m.rest - 0.23 * m.hop);
    e.sniff += twitch * still;
}

pub(super) fn graze(m: &Motion<'_>, e: &mut Expression, ahead: f32) -> f32 {
    if m.path.deck.is_some() && m.ground == 29 {
        return 0.;
    }

    let pause = m.pause;
    let time = pause.age;
    let start = if pause.alternate { 0.26 } else { 0.14 };
    let release = ease_walk((pause.duration - time - 0.26) / 0.56);
    let down = ease_walk((time - start) / 0.6) * release;
    let awake = m.rest * (1. - e.rest) * (1. - e.flutter);
    let weight = down * awake * (1. - ahead);
    let bite = (time * 8.4).sin();

    e.chew = weight * bite;
    e.yaw = across(e.yaw, 0.18 * (time * 2.4).sin(), weight);
    e.pitch += 0.09 * e.chew;
    if !pause.alternate {
        let tick = (time - 1.29) / 0.32;
        let flick = (2. * PI * tick).sin() * (PI * tick.clamp(0., 1.)).sin();
        e.ear += 2.6 * flick * awake;
    }

    weight * (0.94 + 0.06 * bite)
}

pub(super) struct Lunch {
    pub chew: f32,
    pub bite: f32,
    pub stare: f32,
}

impl Lunch {
    pub fn sample(m: &Motion<'_>, e: &mut Expression) -> Self {
        let t = m.pause.age;
        let nibble = ease_walk((m.sit - 0.42) / 0.58) * (1. - e.rest);
        let stop = ease_walk((t - 1.84) / 0.13) * ease_walk((2.81 - t) / 0.15);
        let stare = stop * nibble * (1. - e.flutter);
        // Two brief, held poses read as noticing the leaf and studying it.
        let tilt = ease_walk((t - 2.04) / 0.095) - 0.57 * ease_walk((t - 2.47) / 0.09);
        e.yaw = across(e.yaw, -0.59, stare);
        e.pitch = across(e.pitch, -0.39, stare);
        e.roll += 0.41 * tilt * stare;
        e.ear += 0.41 * stare;
        Self {
            chew: (t * 12.2).sin() * nibble * (1. - stare),
            bite: (0.61 + 0.39 * (t * 3.5).cos()) * nibble * (1. - stare),
            stare,
        }
    }
}
