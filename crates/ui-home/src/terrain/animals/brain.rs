//! A world owns its patrol clocks. Camera changes never reset an actor's route.
use super::super::{Interaction, Shot};
use super::flight::{Flight, Roost};
use super::fx::{FxPool, Kind};
use super::life::{SQUASH, SaccadeGaze, Spring1D, TAIL_LAG, asym_breath};
use super::pounce::{Pounce, RunUp};
use super::social::Encounter;
use super::{Colony, Joint, PI, Quad, V3, World, across, ease_walk, swim, valley};

#[derive(Clone, Copy, PartialEq, Default)]
pub(super) enum Actor {
    #[default]
    Lead,
    Guest,
    Chick,
    Duck,
    Young,
    Last,
    Finch,
}

const CAST: [Actor; 7] = [
    Actor::Lead,
    Actor::Guest,
    Actor::Chick,
    Actor::Duck,
    Actor::Young,
    Actor::Last,
    Actor::Finch,
];

#[derive(Default, Clone, Copy)]
pub(super) struct Expression {
    pub yaw: f32,
    pub pitch: f32,
    pub roll: f32,
    pub ear: f32,
    pub tail: f32,
    pub breath: f32,
    pub squash: f32,
    pub bounce: f32,
    pub happy: f32,
    pub flutter: f32,
    pub rest: f32,
    pub yawn: f32,
    pub sniff: f32,
    pub lick: f32,
    pub chew: f32,
    pub focus: f32,
}

impl Expression {
    pub fn eyes(self, blink: f32) -> f32 {
        across(blink, 0.10, self.rest)
    }
}

struct ActorState {
    gaze: SaccadeGaze,
    tail_spring: Spring1D,
    ear_spring: Spring1D,
    squash_spring: Spring1D,
    look_weight: f32,
    poke_age: f32,
    happy: f32,
    poke_streak: u8,
    queued: bool,
    jump_age: f32,
    streak_start: f32,
    prev_yaw: f32,
    prev_hop: f32,
    prev_z: f32,
    recent_drive: f32,
    patrol: f32,
    night_s: Option<f32>,
    sleep_pose: f32,
    wake: f32,
    pace: f32,
    phase: f32,
}

impl ActorState {
    fn new(seed: u32, clock: f32) -> Self {
        Self {
            gaze: SaccadeGaze::at(seed, clock),
            tail_spring: Spring1D::default(),
            ear_spring: Spring1D::default(),
            squash_spring: Spring1D::default(),
            look_weight: 0.,
            poke_age: -1.,
            happy: 0.,
            poke_streak: 0,
            queued: false,
            jump_age: -1.,
            streak_start: 0.,
            prev_yaw: 0.,
            prev_hop: 0.,
            prev_z: f32::NAN,
            recent_drive: 0.,
            patrol: clock,
            night_s: None,
            sleep_pose: 0.,
            wake: 0.,
            pace: 1.,
            phase: (clock / 3.8 + (seed & 255) as f32 / 256.).fract(),
        }
    }

    fn poke(&mut self, time: f32) {
        if self.poke_streak == 0 || time - self.streak_start > 3. || self.poke_streak == 3 {
            self.streak_start = time;
            self.poke_streak = 0;
        }
        self.poke_streak += 1;
        self.poke_age = 0.;
        self.queued = true;
    }

    fn rest(&self) -> f32 {
        ease_walk((self.sleep_pose - 0.45) / 0.55)
    }

    fn turn(&self) -> f32 {
        (self.sleep_pose / 0.45).min(1.)
    }

    // A second click may arrive half-way through a jump. Do not snap back
    // to ground or stop the route on a flight segment or in the air.
    fn play(&mut self, dt: f32, ready: impl FnOnce() -> bool) -> bool {
        if self.jump_age >= 0. {
            self.jump_age += dt;
            if self.jump_age >= 1.02 {
                self.jump_age = -1.;
            }
        }

        if self.queued && self.jump_age < 0. && ready() {
            self.queued = false;
            self.jump_age = 0.;
        }
        self.jump_age >= 0.
    }

    fn resumed_pace(&self, dt: f32) -> f32 {
        (self.pace + dt * 5.).min(1.)
    }

    fn travel(&mut self, dt: f32, night: bool, stop: impl FnOnce(f32) -> f32) {
        if night {
            self.wake = 0.;
            let end = *self.night_s.get_or_insert_with(|| {
                if self.sleep_pose > 0. {
                    self.patrol
                } else {
                    stop(self.patrol)
                }
            });
            let left = (end - self.patrol).max(0.);
            if left > 0.001 {
                // Ease to a stop without ever integrating a negative velocity.
                self.pace = (left / 0.14).sqrt().min(1.);
                self.patrol = (self.patrol + dt * self.pace).min(end);
            } else {
                self.patrol = end;
                self.pace = 0.;
                self.sleep_pose = (self.sleep_pose + dt / 1.16).min(1.);
            }
            return;
        }

        if self.night_s.take().is_some() && self.sleep_pose > 0. {
            self.wake = 0.6;
        }
        if self.wake > 0. {
            self.wake = (self.wake - dt).max(0.);
            self.sleep_pose = (self.sleep_pose - dt / 0.6).max(0.);
            return;
        }

        self.pace = self.resumed_pace(dt);
        self.patrol += self.pace * dt;
    }
}

pub(crate) struct WorldBrain {
    actors: [ActorState; CAST.len()],
    fx: FxPool,
    hunts: [Option<Pounce>; 2],
    pub(super) roost: Roost,
    pub(super) encounter: Encounter,
    pub(super) family: swim::Family,
    ripple: f32,
    time: f32,
    dt: f32,
    input: Interaction,
    last_poke: Option<u32>,
    target: [Actor; 2],
    snow: bool,
    touched: Option<Actor>,
    positions: [Option<V3>; CAST.len()],
}

impl WorldBrain {
    pub(crate) fn step_deterministic(seed: u32, clock: f32) -> Self {
        let actors =
            std::array::from_fn(|i| ActorState::new(seed.wrapping_add(i as u32 * 7919), clock));

        Self {
            actors,
            fx: FxPool::default(),
            hunts: [None; 2],
            roost: Roost::new(seed),
            encounter: Encounter::default(),
            family: swim::Family::new(seed),
            ripple: 0.,
            time: clock,
            dt: 0.,
            input: Interaction::default(),
            last_poke: None,
            target: [Actor::Lead, Actor::Duck],
            snow: false,
            touched: None,
            positions: [None; CAST.len()],
        }
    }

    pub(in super::super) fn tick(
        &mut self,
        time: f32,
        input: Interaction,
        night: f32,
        colony: Option<&Colony>,
        snow: bool,
    ) {
        let dt = (time - self.time).clamp(0., 0.1);
        self.dt = dt;
        self.time = time;
        self.input = input;
        self.snow = snow;
        self.fx.tick(dt);
        self.ripple = (self.ripple - dt * 0.95).max(0.);
        let duck_leads = colony.is_some_and(|a| a.species == 7);
        self.target = [
            if duck_leads { Actor::Duck } else { Actor::Lead },
            if colony.is_some_and(|a| a.visit.is_some()) {
                Actor::Guest
            } else {
                Actor::Duck
            },
        ];

        let poke = input.poke.and_then(|(shot, seq)| {
            if self.last_poke == Some(seq) {
                return None;
            }

            self.last_poke = Some(seq);
            self.target_of(shot)
        });
        self.touched = poke;

        let ready = night < 0.5
            && !matches!(poke, Some(Actor::Lead | Actor::Guest))
            && self.hunts.iter().all(Option::is_none)
            && self.actors[..2]
                .iter()
                .all(|a| a.wake <= 0. && a.night_s.is_none() && a.poke_age < 0. && a.jump_age < 0.);
        let clocks = [self.clock(Actor::Lead), self.clock(Actor::Guest)];
        self.encounter.tick(dt, colony, clocks, ready);

        for id in CAST {
            let a = &mut self.actors[id as usize];
            if a.poke_age >= 0. {
                a.poke_age += dt;
                if a.poke_age >= 1.8 {
                    a.poke_age = -1.;
                }
            }
            if poke == Some(id) {
                a.poke(time);
            }

            // A fresh tap extends the smile without reopening the eyes mid-bounce.
            a.happy = if a.poke_age >= 0. {
                (a.happy + dt * 10.).min(1. - ease_walk(a.poke_age / 1.4))
            } else {
                0.
            };

            let path = colony.and_then(|c| match id {
                Actor::Lead => c.track.as_ref(),
                Actor::Guest => c.visit.as_ref(),
                Actor::Chick => c.chick.as_ref(),
                _ => None,
            });
            let flying =
                colony.is_some_and(|c| c.species == 6) && matches!(id, Actor::Lead | Actor::Finch);
            let dark = night > 0.68 || night > 0.32 && a.night_s.is_some();
            let clock = a.patrol;
            let rooftop = id == Actor::Finch && colony.is_none();
            if rooftop {
                let free = !dark && a.wake == 0. && a.jump_age < 0.;
                self.roost.tick(dt, free, input.swirl_impulse);
            }

            let swimmer = matches!(id, Actor::Duck | Actor::Young | Actor::Last);
            let bird = id == Actor::Lead && colony.is_some_and(|c| c.species == 8);
            let in_flight = flying || rooftop && self.roost.flying();
            if dark || in_flight || swimmer || a.wake > 0. || a.poke_age < 0. || a.poke_age > 1.1 {
                a.queued = false;
            }
            if let Some(hunt) = self.hunts.get_mut(id as usize)
                && !self.encounter.active()
            {
                let free = night < 0.5 && a.night_s.is_none() && a.wake == 0.;
                if hunt.is_none() && free && a.jump_age < 0. && a.poke_age < 0. {
                    let spot = if colony.is_none() && id == Actor::Lead {
                        Some(RunUp::BRIDGE)
                    } else {
                        path.and_then(|p| p.hunt)
                    };
                    let step = dt * a.resumed_pace(dt);
                    *hunt = spot.and_then(|s| s.begin(clock, step));
                }

                if let Some(action) = hunt {
                    if let Some(next) = action.tick(dt, !free || a.queued) {
                        a.patrol = next;
                        a.pace = 0.;
                        continue;
                    }
                    *hunt = None;
                }
            }

            if a.play(dt, || {
                if self.encounter.active() && matches!(id, Actor::Lead | Actor::Guest) {
                    return false;
                }
                if let Some(path) = path {
                    let step = path.walk(clock);
                    return step.grounded() && step.swim <= 0.4;
                }
                !bird || colony.is_some_and(|c| Flight::landing(clock, c) == clock)
            }) {
                // Finish retracting the moving feet during the anticipation pose.
                a.pace = a.pace.min(1. - ease_walk(a.jump_age / 0.12));
                continue;
            }

            let dt = if swimmer && !dark && a.wake == 0. {
                dt * self.family.pace()
            } else {
                dt * self.encounter.speed(id)
            };
            a.travel(dt, dark && !in_flight, |clock| {
                if let Some(path) = path {
                    let shift = if id == Actor::Chick { 0.69 } else { 0. };
                    return path.rest_time(clock - shift) + shift;
                }

                // A perched bird may settle immediately. Finish an airborne arc first.
                if rooftop {
                    return clock;
                }
                if bird && let Some(c) = colony {
                    return Flight::landing(clock, c);
                }

                clock + 0.19
            });
        }
    }

    pub(in super::super) fn emit(&self, quads: &mut Vec<Quad>, right: V3, up: V3) -> f32 {
        self.fx.emit(quads, right, up);
        self.ripple
    }

    pub(in super::super) fn swim(
        &mut self,
        world: World,
        colony: Option<&Colony>,
        heights: &[u8],
        night: f32,
    ) {
        let duck = &self.actors[Actor::Duck as usize];
        let clock = duck.patrol;
        let awake = night < 0.5 && duck.night_s.is_none() && duck.wake == 0.;
        let (point, position) = if let Some(a) = colony {
            if a.swim == 0. {
                return;
            }
            let lane = a.paddle(clock + a.phase, 0.);
            (
                a.wake(clock + a.phase, lane[2]),
                a.point(lane[0], lane[1], 15.),
            )
        } else {
            let (x, y, yaw, _) = valley::paddle(world, clock, 0.);
            (swim::Wake::river(clock, yaw), [x, y, 15.])
        };
        let deep = self.family.due(self.dt) && swim::deep_water(heights, position);

        if self.family.advance(self.dt, point, awake, deep) {
            self.fx.burst(Kind::Splash, position, self.snow);
            self.ripple = 1.25;
        }
    }

    fn target_of(&self, shot: Shot) -> Option<Actor> {
        match shot {
            Shot::Fox => Some(self.target[0]),
            Shot::Pond => Some(self.target[1]),
            Shot::Cabin => Some(Actor::Finch),
            Shot::Panorama => None,
        }
    }

    pub(super) fn pounce(&self, id: Actor) -> Option<Pounce> {
        self.hunts.get(id as usize).copied().flatten()
    }

    pub(super) fn clock(&self, id: Actor) -> f32 {
        self.actors[id as usize].patrol
    }

    pub(super) fn turn(&self, id: Actor) -> f32 {
        self.actors[id as usize].turn()
    }

    pub(super) fn pace(&self, id: Actor) -> f32 {
        self.actors[id as usize].pace * self.encounter.speed(id)
    }

    pub(super) fn react(
        &mut self,
        id: Actor,
        frame: Joint,
        hop: f32,
        drive: f32,
        water: bool,
        height: f32,
    ) -> Expression {
        let focused = self.input.attention.and_then(|s| self.target_of(s)) == Some(id);
        self.positions[id as usize] = Some(frame.pos);
        let companion = match id {
            Actor::Lead => self.target[1],
            Actor::Duck => Actor::Young,
            Actor::Young | Actor::Last => Actor::Duck,
            Actor::Chick => Actor::Guest,
            _ => self.target[0],
        };
        let other = self.positions[companion as usize];
        // A family shares its camera target. Let the young copy the smile
        // without a second burst of particles or a pause in their patrol.
        let family = match id {
            Actor::Young | Actor::Last | Actor::Chick => self.actors[companion as usize].happy,
            _ => 0.,
        };

        let hunt = self.pounce(id);
        let a = &mut self.actors[id as usize];
        let dt = self.dt;
        let rest = a.rest();
        let awake = 1. - rest;
        let look = self.input.viewer_dir;
        let direction = |x: f32, y: f32| {
            let dot = |axis: V3| x * axis[0] + y * axis[1];
            dot(frame.basis[1]).atan2(dot(frame.basis[0]))
        };
        let mut relative = direction(look[0], look[1]);
        // Keep the current shoulder when the camera crosses directly behind the animal.
        if relative.abs() > 2.78 && a.gaze.yaw.pos.abs() > 0.24 {
            relative = relative.abs().copysign(a.gaze.yaw.pos);
        }
        let camera = [
            relative.clamp(-0.85, 0.85),
            (look[2] * 0.48).clamp(-0.21, 0.36),
        ];
        let alert = self.input.swirl_impulse.clamp(0., 1.) * awake;
        let watching = f32::from(focused) * awake;
        a.look_weight = across(a.look_weight, watching, 1. - (-12. * dt).exp());
        let glance = other.map(|p| direction(p[0] - frame.pos[0], p[1] - frame.pos[1]));
        a.gaze.update(dt, camera, a.look_weight, alert, glance);

        let age = a.poke_age;
        let energy = if age < 0. {
            0.
        } else {
            1. - ease_walk(age / 1.8)
        };
        let wag = energy * (self.time * 23.).sin();
        let stretch = (a.wake * PI / 0.6).sin();
        let yawn = rest * energy * ease_walk(age * 4.);
        let bounce = if water { 0. } else { awake * jumps(a.jump_age) };
        let yaw = frame.basis[0][1].atan2(frame.basis[0][0]);
        let delta = yaw - a.prev_yaw;
        let turn = delta.sin().atan2(delta.cos());
        let landed = a.prev_hop > 0. && hop + bounce == 0.;
        // A brake spans several frames at high refresh rates. Compare against
        // a short peak envelope, and discharge it once the feet have stopped.
        let stopped = a.recent_drive > 0.45 && drive < 0.15;
        let falling = (a.prev_z - frame.pos[2]).max(0.);
        if a.prev_z.is_finite() && dt > 0. {
            a.tail_spring.vel -= turn.clamp(-0.45, 0.45) * 7.2;
            a.ear_spring.vel -= turn.abs().min(0.45) * 2.1;
            if stopped {
                a.tail_spring.vel += 7.4_f32.copysign(a.tail_spring.pos);
            }

            if hunt.is_some_and(|p| p.landed) {
                a.squash_spring.vel -= 7.1;
                a.tail_spring.vel -= 5.4;
                let front = frame.point([2.25, 0., 0.33]);
                self.fx.landing(front, self.snow);
            } else if landed || stopped && hunt.is_none() {
                a.squash_spring.vel -= if landed { 6.5 + falling.min(1.) } else { 2.6 };
                let kind = if water { Kind::Splash } else { Kind::Dust };
                self.fx.burst(kind, frame.pos, self.snow);
            } else if a.prev_hop == 0. && hop + bounce > 0. {
                a.squash_spring.vel += 5.8;
            }
        }

        a.prev_yaw = yaw;
        a.prev_z = frame.pos[2];
        a.prev_hop = hop + bounce;
        a.recent_drive = if stopped {
            drive
        } else {
            (a.recent_drive - 4. * dt).max(drive)
        };
        if self.touched == Some(id) && rest < 0.3 {
            if water {
                self.fx.burst(Kind::Splash, frame.pos, self.snow);
                self.ripple = 1.;
            } else {
                let mut at = frame.pos;
                at[2] += height + 2.35;
                self.fx.burst(Kind::Heart, at, self.snow);
            }
        }

        let perk = a.gaze.ear_perk * 0.26 + a.look_weight * 0.65 + alert;
        let ears = perk.min(1.) * awake + (0.82 + 1.37 * rest) * wag;
        let ear = a.ear_spring.follow(ears, TAIL_LAG, dt);
        let tail = a.tail_spring.follow(2.11 * wag, TAIL_LAG, dt);
        let squash = a.squash_spring.follow(-0.07 * yawn, SQUASH, dt);
        let tilt = if a.poke_streak == 3 { 0.61 } else { 0.11 };
        // Carry the fractional phase through dusk instead of rescaling world time.
        let breath = asym_breath(dt, a.phase, rest) * across(0.03, 0.055, rest);
        a.phase = (a.phase + dt / (3.8 + rest)).fract();

        Expression {
            yaw: across(a.gaze.yaw.pos.clamp(-0.85, 0.85), 0.47, rest),
            pitch: a.gaze.pitch.pos * awake - 0.37 * rest + 0.24 * stretch + 0.31 * yawn,
            roll: tilt * energy * ease_walk(age * 5.) * awake,
            ear,
            tail: tail.clamp(-1.02, 1.02) * awake,
            breath,
            squash,
            bounce,
            happy: awake * a.happy.max(family),
            flutter: energy * awake,
            rest,
            yawn,
            sniff: 0.,
            lick: 0.,
            chew: 0.,
            focus: a.look_weight,
        }
    }
}

fn jumps(age: f32) -> f32 {
    let arc = |start: f32, duration: f32| {
        let u = ((age - start) / duration).clamp(0., 1.);
        4. * u * (1. - u)
    };
    arc(0.12, 0.39) + 0.76 * arc(0.58, 0.34)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(b: &mut WorldBrain, id: Actor, t: f32, poke: Option<u32>, night: f32) -> Expression {
        let swimming = id == Actor::Duck;
        let shot = if swimming { Shot::Pond } else { Shot::Fox };
        let input = Interaction {
            attention: Some(shot),
            poke: poke.map(|seq| (shot, seq)),
            viewer_dir: [0., 0.8, 0.6],
            ..Interaction::default()
        };
        b.tick(t, input, night, None, false);
        b.react(id, Joint::ROOT, 0., 0., swimming, 8.)
    }

    #[test]
    fn a_family_smiles_together_without_poking_unrelated_animals() {
        use super::super::super::generator;

        let seed = 2082394502;
        let (farm, ..) = generator::field(seed, 1).geometry(seed, 1);
        assert_eq!(farm.colony.guest, 12);

        for (colony, shot, family) in [
            (
                None,
                Shot::Pond,
                &[Actor::Duck, Actor::Young, Actor::Last][..],
            ),
            (None, Shot::Cabin, &[Actor::Finch][..]),
            (
                Some(&farm.colony),
                Shot::Pond,
                &[Actor::Guest, Actor::Chick][..],
            ),
        ] {
            let mut brain = WorldBrain::step_deterministic(17, 0.);
            let input = Interaction {
                poke: Some((shot, 1)),
                ..Interaction::default()
            };
            brain.tick(0.1, input, 0., colony, false);

            for actor in CAST {
                let e = brain.react(actor, Joint::ROOT, 0., 0., false, 6.);
                assert_eq!(e.happy > 0.25, family.contains(&actor));
            }
        }
    }

    #[test]
    fn poke_triggers_happy_expression_for_curved_eyes() {
        for actor in [Actor::Lead, Actor::Duck] {
            let mut brain = WorldBrain::step_deterministic(17, 0.);
            let mut last = frame(&mut brain, actor, 0., None, 0.).happy;
            assert_eq!(last, 0.);

            for tick in 1..=160 {
                // Repeated frames of one input do not reset the timer. A
                // fresh tap during decay should extend the current smile.
                let seq = if tick <= 36 { 1 } else { 2 };
                let smile = frame(&mut brain, actor, tick as f32 / 60., Some(seq), 0.).happy;

                assert!((0.0..=1.).contains(&smile));
                assert!((smile - last).abs() < 0.18);
                if (4..=88).contains(&tick) {
                    assert!(smile > 0.25, "lost smile at {tick}");
                }
                if tick > 44 {
                    assert!(smile <= last);
                }
                if tick >= 122 {
                    assert_eq!(smile, 0.);
                }
                last = smile;
            }

            for tick in 161..=360 {
                let asleep = frame(&mut brain, actor, tick as f32 / 60., None, 1.);
                if tick == 360 {
                    assert_eq!(asleep.rest, 1.);
                }
            }

            let sleeping = frame(&mut brain, actor, 6.1, Some(3), 1.);
            assert_eq!(sleeping.happy, 0.);
        }
    }

    #[test]
    fn returning_to_dusk_mid_stretch_never_moves_sleeping_feet() {
        let mut brain = WorldBrain::step_deterministic(11, 0.);
        for i in 0..=150 {
            frame(&mut brain, Actor::Lead, i as f32 / 60., None, 1.);
        }

        let stop = brain.clock(Actor::Lead);
        for i in 151..=240 {
            let night = if i < 164 { 0. } else { 1. };
            let e = frame(&mut brain, Actor::Lead, i as f32 / 60., None, night);
            assert_eq!(brain.clock(Actor::Lead), stop);
            if i == 160 {
                assert!(e.rest < 1.);
            }
            if i == 240 {
                assert_eq!(e.rest, 1.);
            }
        }
    }

    #[test]
    fn spinning_the_camera_alerts_a_resting_actor_without_changing_its_route() {
        assert!(std::mem::size_of::<ActorState>() <= 128);
        let mut plain = WorldBrain::step_deterministic(0, 0.);
        let mut spun = WorldBrain::step_deterministic(0, 0.);
        for i in 0..90 {
            let t = i as f32 / 60.;
            let attention = Interaction {
                swirl_impulse: f32::from(i < 12),
                ..Interaction::default()
            };
            let sample = |brain: &mut WorldBrain, input| {
                brain.tick(t, input, 0., None, false);
                brain.react(Actor::Lead, Joint::ROOT, 0., 0., false, 8.)
            };
            let focus = sample(&mut spun, attention);
            let base = sample(&mut plain, Interaction::default());
            assert_eq!(plain.clock(Actor::Lead), spun.clock(Actor::Lead));
            if i == 11 {
                assert!(focus.pitch > base.pitch + 0.3);
                assert!(focus.ear > base.ear + 0.5);
            }
            if i == 89 {
                assert!((focus.pitch - base.pitch).abs() < 0.001);
                assert!((focus.ear - base.ear).abs() < 0.001);
            }
        }
    }

    #[test]
    fn rapid_taps_keep_the_current_arc_and_third_tap_tilts_the_head() {
        let mut brain = WorldBrain::step_deterministic(42, 0.);
        let t = |i: usize| i as f32 / 60.;
        let mut prev = 0.;
        let mut roll = 0.0f32;
        for i in 0..250 {
            let seq = match i {
                0..16 => 1,
                16..23 => 2,
                _ => 3,
            };
            let e = frame(&mut brain, Actor::Lead, t(i), Some(seq), 0.);
            assert!((e.bounce - prev).abs() < 0.18);
            assert!(e.yaw.abs() <= 0.85);
            roll = roll.max(e.roll);
            prev = e.bounce;
        }

        assert!(roll > 0.5);
        let e = frame(&mut brain, Actor::Lead, 4.2, Some(4), 0.);
        assert_eq!(e.roll, 0.);
        assert!(e.ear > 0.4 && e.yaw > 0.8);
        assert_eq!(brain.actors[0].poke_streak, 1);
    }

    #[test]
    fn sleeping_pet_yawns_without_a_jump_or_dust() {
        let mut brain = WorldBrain::step_deterministic(8, 0.);
        for i in 1..=120 {
            frame(&mut brain, Actor::Lead, i as f32 / 60., None, 1.);
        }

        let start = brain.clock(Actor::Lead);
        for i in 0..=120 {
            let e = frame(&mut brain, Actor::Lead, 2. + i as f32 / 60., Some(1), 1.);
            assert_eq!(e.bounce, 0.);
            assert_eq!(brain.clock(Actor::Lead), start);
            assert_eq!(e.rest, 1.);
            if i == 18 {
                assert!(e.yawn > 0.8);
            }
        }
        let mut out = Vec::new();
        brain.emit(&mut out, [0.; 3], [0.; 3]);
        assert!(out.is_empty());
    }

    #[test]
    fn water_pulses_are_one_shot_and_keep_the_brood_together() {
        let mut brain = WorldBrain::step_deterministic(0, 0.);
        for i in 0..=135 {
            let e = frame(&mut brain, Actor::Duck, i as f32 / 60., Some(7), 0.);
            let mut quads = Vec::new();
            let ripple = brain.emit(&mut quads, [1., 0., 0.], [0., 0., 1.]);
            assert_eq!(brain.clock(Actor::Duck), brain.clock(Actor::Young));
            assert_eq!(e.bounce, 0.);
            if i == 0 {
                assert_eq!(quads.len(), 9);
                assert_eq!(e.flutter, 1.);
                assert_eq!(ripple, 1.);
            }
            if i == 135 {
                assert!(quads.is_empty());
                assert_eq!(e.flutter, 0.);
                assert_eq!(ripple, 0.);
            }
        }
    }
}
