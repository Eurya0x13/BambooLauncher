//! Hunt along a short, already cleared section of the patrol. A landing
//! consumes route time, so walking resumes at the paws, without a snap back.
use super::{Expression, PI, Rig, across, ease_walk};

const LISTEN: f32 = 0.4;
const LEAP: f32 = LISTEN + 0.45;
const LAND: f32 = LEAP + 0.35;
const END: f32 = LAND + 0.8;

#[derive(Clone, Copy)]
pub(super) struct RunUp {
    pub at: f32,
    pub advance: f32,
    pub repeat: f32,
}

impl RunUp {
    // The bridge is level throughout. Take off facing along its centre line,
    // far from either turn. Max horizontal speed is 10.7 * PI / 6.8.
    pub const BRIDGE: Self = Self {
        at: 1.32,
        advance: 0.38,
        repeat: 2. * 13.6,
    };

    pub fn begin(self, clock: f32, step: f32) -> Option<Pounce> {
        let until = (self.at - clock).rem_euclid(self.repeat);
        if step <= 0. || until > step {
            return None;
        }

        Some(Pounce {
            start: clock + until,
            travel: self.advance,
            age: -until,
            landed: false,
            fade: 1.,
        })
    }
}

#[derive(Clone, Copy)]
pub(super) struct Pounce {
    start: f32,
    travel: f32,
    age: f32,
    pub landed: bool,
    fade: f32,
}

impl Pounce {
    pub fn tick(&mut self, dt: f32, cancel: bool) -> Option<f32> {
        let last = self.age;
        self.landed = false;
        // Finish an airborne arc even if dusk or a pet interrupts it.
        if (cancel || self.fade < 1.) && !(LEAP..LAND).contains(&last) {
            self.fade -= dt / 0.16;
        } else {
            self.age += dt;
            self.landed = last < LAND && self.age >= LAND;
        }

        if self.age >= END || self.fade <= 0. {
            return None;
        }

        let distance = ease_walk((self.age - LEAP) / (LAND - LEAP));
        Some(self.start + self.travel * distance)
    }

    fn pose(self, e: &mut Expression) -> Hunt {
        let t = self.age;
        let wind = ease_walk((t - LISTEN) / 0.25);
        let fly = ((t - LEAP) / (LAND - LEAP)).clamp(0., 1.);
        let land = t - LAND;
        let lock = ease_walk(t / 0.12) * ease_walk((END - t) / 0.19) * self.fade;
        let press = wind * (1. - ease_walk(fly * 3.)) * self.fade;
        let sway = ((t - LISTEN) * 8. * PI).sin() * press;
        let arc = 4. * fly * (1. - fly);
        let peek = ease_walk(land / 0.21) * lock;
        let scan = 1. - 2. * ease_walk((land - 0.31) / 0.24);

        e.ear = across(e.ear, 1.21 - 0.52 * arc, lock);
        e.yaw = across(e.yaw, 0.42 * scan * peek, lock);
        e.pitch = across(e.pitch, -0.1 + 0.21 * peek - 0.13 * arc, lock);
        e.roll += 0.38 * scan * peek;
        e.tail += 0.64 * sway;

        Hunt {
            arc,
            pitch: -0.23 * press + 0.33 * arc * (1. - fly * 2.),
            sway: 0.09 * sway,
            crouch: press * 0.39,
        }
    }
}

#[derive(Default)]
pub(super) struct Hunt {
    pub arc: f32,
    pub pitch: f32,
    pub sway: f32,
    pub crouch: f32,
}

impl Rig<'_> {
    pub(super) fn hunt(&self, e: &mut Expression, lead: f32) -> Hunt {
        e.yaw += lead.clamp(-0.64, 0.64) * (1. - e.rest) * self.pace();

        self.brain
            .as_ref()
            .and_then(|brain| brain.pounce(self.actor))
            .map_or_else(Hunt::default, |action| action.pose(e))
    }
}
