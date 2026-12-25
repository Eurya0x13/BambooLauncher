//! A single, short arrival. Only the destination is live, including during a reversal.
use super::*;

#[derive(Clone, Copy)]
pub struct PageTurn {
    start: Instant,
    duration: Duration,
    from: f32,
    velocity: f32,
    cue: f32,
    fade_start: Instant,
    fade_duration: Duration,
}

impl PageTurn {
    pub fn start(previous: Option<Self>, distance: f32, now: Instant, duration: Duration) -> Self {
        if let Some(turn) = previous
            && let Some((x, speed, _)) = turn.sample(now)
        {
            return Self {
                start: now,
                duration,
                from: x,
                velocity: speed * duration.as_secs_f32(),
                cue: distance * 0.30,
                ..turn
            };
        }

        Self {
            start: now,
            duration,
            from: distance,
            velocity: 0.,
            cue: 0.,
            fade_start: now,
            fade_duration: duration.mul_f32(0.625),
        }
    }

    // The position crosses zero once, then settles within 6% of the initial travel.
    // On interruption, carry the derivative in units per second into the new duration.
    fn sample(self, now: Instant) -> Option<(f32, f32, f32)> {
        let elapsed = now.saturating_duration_since(self.start);
        if elapsed >= self.duration {
            return None;
        }

        let seconds = self.duration.as_secs_f32();
        let t = elapsed.as_secs_f32() / seconds;
        let u = 1. - t;
        let a = self.from;
        let b = 4. * a + self.velocity;
        let c = -15. * a;
        let curve = a + t * (b + t * c);
        let pulse = 16. * t * t * u * u;
        let slope = 32. * t * u * (1. - 2. * t);
        let x = u.powi(4) * curve + self.cue * pulse;
        let speed = u.powi(3) * (u * (b + 2. * t * c) - 4. * curve) + self.cue * slope;
        let elapsed = now.saturating_duration_since(self.fade_start);
        let fade = if elapsed >= self.fade_duration {
            0.
        } else {
            1. - spring_phase(elapsed.as_secs_f32() / self.fade_duration.as_secs_f32())
        };

        Some((x, speed / seconds, fade))
    }

    pub fn pose(self, now: Instant) -> Option<(f32, f32)> {
        self.sample(now).map(|(x, _, fade)| (x, fade))
    }

    /// A staged section keeps its navigation, chrome and scroll state in place.
    pub fn section<K: Copy + Ord + 'static>(
        id: &'static str,
        selected: K,
        window: &mut Window,
        cx: &mut App,
    ) -> (f32, f32) {
        let state = window.use_keyed_state(id, cx, |_, _| Cell::new((selected, None::<Self>)));
        let state = state.read(cx);
        let (last, mut turn) = state.get();
        let now = Instant::now();
        if cx.reduce_motion() {
            turn = None;
        } else if selected != last {
            let direction = if selected > last { 1. } else { -1. };
            turn = Some(Self::start(turn, direction, now, TAB_SLIDE));
        }

        state.set((selected, turn));
        if let Some(pose) = turn.and_then(|entry| entry.pose(now)) {
            window.request_animation_frame();
            return pose;
        }

        (0., 0.)
    }

    /// Panels ride an existing camera or lighting phase without starting a second timer.
    pub fn landing(progress: f32) -> f32 {
        (1. - progress) * (1. - 1.5 * progress)
    }
}
