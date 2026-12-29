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

    /// Panels ride an existing camera or lighting phase without starting a second timer.
    pub fn landing(progress: f32) -> f32 {
        (1. - progress) * (1. - 1.5 * progress)
    }
}

/// Only the destination is interactive. Never change its layout, rem size or scroll range.
#[derive(Clone, Copy, Default)]
pub struct PageTransition {
    offset: Pixels,
    fade: f32,
}

impl PageTransition {
    /// Route identity, not the kind of navigation, distinguishes consecutive pushes.
    pub fn route<K: Copy + Eq + 'static>(
        route: K,
        motion: Option<PageMotion>,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        Self::keyed("workspace-page-route", route, window, cx, |_| motion)
    }

    /// Tabs keep the header and toolbar fixed. A reversal continues from the visible pose.
    pub fn section<K: Copy + Ord + 'static>(
        id: &'static str,
        selected: K,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        Self::keyed(id, selected, window, cx, |last| {
            let offset = if selected > last { SPACE_S3 } else { -SPACE_S3 };
            Some(PageMotion::slide_from(offset))
        })
    }

    fn keyed<K: Copy + Eq + 'static>(
        id: &'static str,
        selected: K,
        window: &mut Window,
        cx: &mut App,
        motion: impl FnOnce(K) -> Option<PageMotion>,
    ) -> Self {
        let state = window.use_keyed_state(id, cx, |_, _| Cell::new((selected, None::<PageEntry>)));
        let state = state.read(cx);
        let now = Instant::now();
        let reduced = cx.reduce_motion() || window.is_a11y_active();
        let entry = Self::select(state.get(), selected, reduced, now, motion);
        state.set((selected, entry));
        Self::sample(entry, now, window, cx)
    }

    pub(super) fn select<K: Eq>(
        (last, entry): (K, Option<PageEntry>),
        selected: K,
        reduced: bool,
        now: Instant,
        motion: impl FnOnce(K) -> Option<PageMotion>,
    ) -> Option<PageEntry> {
        if reduced {
            None
        } else if selected == last {
            entry
        } else {
            motion(last).map(|motion| PageEntry::arrive(entry, motion, now))
        }
    }

    pub(super) fn body(motion: Option<PageMotion>, window: &mut Window, cx: &mut App) -> Self {
        let state = window.use_keyed_state("page-body", cx, |_, _| Cell::new(None));
        let state = state.read(cx);
        let now = Instant::now();
        let reduced = cx.reduce_motion() || window.is_a11y_active();
        let entry = motion.map(|motion| PageEntry::update(state.get(), motion, now, reduced));
        state.set(entry);
        Self::sample(entry, now, window, cx)
    }

    fn sample(entry: Option<PageEntry>, now: Instant, window: &mut Window, cx: &App) -> Self {
        let Some((offset, fade)) = entry.and_then(|entry| entry.sample(now)) else {
            return Self::default();
        };
        window.request_animation_frame();
        let rtl = gpui_kit::base::LayoutDirection::global(cx).is_rtl();
        Self {
            offset: if rtl { -offset } else { offset },
            fade,
        }
    }

    pub fn apply(self, body: Div) -> Div {
        if self.offset == Pixels::ZERO && self.fade == 0. {
            return body;
        }
        body.relative()
            .left(ui_length(self.offset))
            .opacity(1. - 0.29 * self.fade)
    }

    pub fn content(self, current: impl IntoElement) -> Div {
        let body = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .w_full();
        self.apply(body.child(current))
    }
}
