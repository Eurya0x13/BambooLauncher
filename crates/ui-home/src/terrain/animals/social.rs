//! One shared clock for both participants. Slow their existing patrols
//! symmetrically and turn in place. No steering force can leave the path.
use super::{Actor, Colony, Expression, PI, Path, Step, across, ease_walk};

const LENGTH: f32 = 1.6;
const BRAKE: f32 = 0.30;
const TURN: f32 = 0.43;
const MIN_GAP: f32 = 17.;
const MAX_GAP: f32 = 28.;

#[derive(Default)]
pub(super) struct Encounter {
    age: Option<f32>,
    delay: f32,
    release: f32,
    angle: [f32; 2],
}

impl Encounter {
    pub fn active(&self) -> bool {
        self.age.is_some()
    }

    pub fn tick(&mut self, dt: f32, colony: Option<&Colony>, clocks: [f32; 2], ready: bool) {
        if let Some(age) = self.age {
            // Shorten the envelope without skipping the nod or snapping to
            // the smile at the end of a greeting when tapped mid-turn.
            if !ready {
                self.release = self.release.min(age + age.min(TURN));
            }
            self.age = (age + dt < self.release).then_some(age + dt);
            if !self.active() {
                self.delay = 12.;
            }
            return;
        }

        self.delay = (self.delay - dt).max(0.);
        if !ready || self.delay > 0. || dt <= 0. {
            return;
        }

        let Some(c) = colony else {
            return;
        };
        let (Some(lead), Some(guest)) = (&c.track, &c.visit) else {
            return;
        };

        self.delay = 0.16;
        let Some([start, a, end]) = stopping_points(lead, clocks[0]) else {
            return;
        };
        let Some([before, b, after]) = stopping_points(guest, clocks[1]) else {
            return;
        };

        let dx = b.x - a.x;
        let dy = b.y - a.y;
        let nearby = |p: Step, q: Step| {
            let dist = (p.x - q.x).powi(2) + (p.y - q.y).powi(2);
            (MIN_GAP * MIN_GAP..=MAX_GAP * MAX_GAP).contains(&dist)
        };
        if (a.z - b.z).abs() > 4. || !nearby(start, before) || !nearby(a, b) || !nearby(end, after)
        {
            return;
        }

        let yaw = dy.atan2(dx);
        let gaps = [yaw - a.yaw, yaw + PI - b.yaw].map(|r| r.sin().atan2(r.cos()));
        if gaps.iter().all(|angle| angle.abs() <= 2.27) {
            self.angle = gaps;
            self.age = Some(0.);
            self.release = LENGTH;
        }
    }

    pub fn speed(&self, id: Actor) -> f32 {
        match (self.age, id) {
            (Some(t), Actor::Lead | Actor::Guest | Actor::Chick) => {
                1. - ease_walk(t.min(self.release - t) / BRAKE)
            }
            _ => 1.,
        }
    }

    pub fn turn(&self, id: Actor, step: &mut Step) {
        let Some(t) = self.age else {
            return;
        };
        if !matches!(id, Actor::Lead | Actor::Guest) {
            return;
        }

        let yaw = self.angle[id as usize];
        let weight = ease_walk(t.min(self.release - t) / TURN);
        let pivot = yaw - yaw.clamp(-0.55, 0.55);
        step.yaw += pivot * weight;
        step.drive = step.drive.max(pivot.abs() * weight * (1. - weight));
        step.lead *= 1. - weight;
        step.rest *= 1. - weight;
    }

    pub fn greet(&self, id: Actor, e: &mut Expression) {
        let Some(t) = self.age else {
            return;
        };
        if !matches!(id, Actor::Lead | Actor::Guest) {
            return;
        }

        let weight = ease_walk(t.min(self.release - t) / TURN);
        let delay = if id == Actor::Lead { 0. } else { 0.19 };
        let nod = (PI * ((t - 0.41 - delay) / 0.42).clamp(0., 1.)).sin();
        let nose = (t - 0.57 - delay).abs();
        let sniff = ease_walk((0.44 - nose) / 0.23) * ((t - delay) * 28.).sin();
        let yaw = self.angle[id as usize].clamp(-0.55, 0.55);
        e.yaw = across(e.yaw, yaw, weight);
        e.pitch = across(e.pitch, 0.04 - 0.37 * nod + 0.052 * sniff, weight);
        e.sniff = sniff * weight;
        e.ear += 0.65 * weight;
        e.tail = across(e.tail, 0.57 * ((t - delay) * 18.).sin(), weight);
        e.happy = e.happy.max(ease_walk((t - 0.72 - delay) / 0.23) * weight);
    }
}

fn stopping_points(path: &Path, clock: f32) -> Option<[Step; 3]> {
    // Both ease ramps together advance BRAKE seconds of route time.
    // Include the last frame on departure, even with a 10 Hz renderer.
    let span = BRAKE + 0.1;
    if path.hunt.is_some_and(|h| h.begin(clock, span).is_some()) {
        return None;
    }

    let start = path.walk(clock);
    let clear = |p: Step| p.grounded() && p.swim == 0. && p.sit == 0. && p.ground == start.ground;
    if !clear(start) {
        return None;
    }
    let center = path.walk(clock + BRAKE * 0.5);
    let end = path.walk(clock + span);
    if !clear(center) || !clear(end) || !clear(path.walk(clock + BRAKE)) {
        return None;
    }
    Some([start, center, end])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terrain::{Interaction, Shot, animals::WorldBrain, generator};

    #[test]
    fn greeting_stops_both_clocks_faces_the_partner_and_releases_them() {
        let seed = 3962276429;
        let (island, ..) = generator::field(seed, 4).geometry(seed, 4);
        let c = &island.colony;
        let paths = [c.track.as_ref().unwrap(), c.visit.as_ref().unwrap()];
        let mut b = WorldBrain::step_deterministic(seed, 0.);
        let mut before = [0.; 2];
        let mut onsets = 0;
        let mut frames = 0;
        let mut held = 0;
        let mut active = false;
        let mut nod = [false; 2];

        // Allow the fox to finish its next two-second hunt after the greeting.
        for frame in 0..480 {
            let t = frame as f32 / 60.;
            b.tick(t, Default::default(), 0., Some(c), false);
            let ids = [Actor::Lead, Actor::Guest];
            let clocks = ids.map(|id| b.clock(id));
            let pair = &b.encounter;
            if pair.active() {
                onsets += usize::from(!active);
                frames += 1;
                let mut steps = [paths[0].walk(clocks[0]), paths[1].walk(clocks[1])];
                for i in 0..2 {
                    let p = &mut steps[i];
                    let center = c.point(p.x, p.y, p.z);
                    pair.turn(ids[i], p);
                    assert!(p.grounded() && c.corridor(center[0], center[1]) > 0);
                    assert_eq!(center, c.point(p.x, p.y, p.z));

                    let mut e = Expression::default();
                    pair.greet(ids[i], &mut e);
                    p.yaw += e.yaw;
                    nod[i] |= e.pitch < -0.19;
                }
                if clocks == before {
                    held += 1;
                    if (0.48..1.1).contains(&pair.age.unwrap()) {
                        let [a, z] = steps;
                        let heading = (z.y - a.y).atan2(z.x - a.x);
                        assert!((heading - a.yaw).cos() > 0.97);
                        assert!((heading - z.yaw).cos() < -0.97);
                    }
                }
            }
            active = pair.active();
            before = clocks;
        }

        assert_eq!(onsets, 1);
        assert!((95..=97).contains(&frames));
        assert!(held > 48, "{held} frames at rest");
        assert!(
            before.into_iter().all(|s| s > 4.),
            "patrol clocks {before:?}"
        );
        assert!(nod.into_iter().all(|p| p));

        let mut b = WorldBrain::step_deterministic(seed, 0.);
        for i in 0..300 {
            let input = Interaction {
                poke: (i == 5).then_some((Shot::Pond, 1)),
                ..Interaction::default()
            };
            b.tick(i as f32 / 30., input, 1., Some(c), false);
            assert!(!b.encounter.active());
        }
    }
}
