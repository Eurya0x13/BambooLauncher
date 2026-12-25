use super::{Button, Continuous, Curve, Spring, tokens::Palette};
use gpui_kit::{
    App, Div, ElementId, ParentElement as _, Pixels, SharedString, Styled, Window, div,
};
use std::{
    cell::Cell,
    time::{Duration, Instant},
};

#[derive(Default)]
pub struct NavigationMarker(Cell<Option<Ink>>);

pub struct MarkerFrame {
    pub left: f32,
    pub width: f32,
    pub curve: Curve,
}

impl MarkerFrame {
    /// Both navigation strips use the same hover, press and label transition.
    pub fn button(
        &self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        bounds: [f32; 2],
        active: bool,
        c: Palette,
        content: impl FnOnce(super::ButtonMotion) -> Div + 'static,
    ) -> Button {
        let curve = self.curve;
        let cover = self.coverage(bounds[0], bounds[1]);

        let duration = if cfg!(target_os = "android") {
            340
        } else {
            super::ICON_HOVER_MS
        };
        Button::animated(id, label, duration, move |f| {
            let rest = c.text_muted.blend(c.text.opacity(f.tint));

            // G2 appends its paint layer. Install it before the label and glyph.
            div()
                .relative()
                .bg(c.surface_hover.opacity(f.hover * (1. - cover)))
                .g2(curve)
                .text_color(rest.blend(c.canvas.opacity(cover)))
                .child(content(f))
        })
        .focus_curve(curve)
        .selected_in_content(active)
    }

    fn coverage(&self, left: f32, width: f32) -> f32 {
        let shared = (self.left + self.width).min(left + width) - self.left.max(left);
        (shared / width).clamp(0., 1.)
    }
}

impl NavigationMarker {
    /// Keep the marker moving from its current position, even on rapid reversals.
    pub fn frame(
        &self,
        target: Option<[f32; 2]>,
        inset: Pixels,
        window: &Window,
        cx: &App,
    ) -> MarkerFrame {
        let now = Instant::now();
        let last = self.0.get();
        let goal = target.unwrap_or_else(|| {
            let [left, width] = last.map_or([0.; 2], Ink::goal);
            [left + width * 0.5, 0.]
        });
        let ink = Ink::change(last, goal, now, cx.reduce_motion());
        self.0.set(Some(ink));
        if ink.0.iter().any(|track| track.moving(now)) {
            window.request_animation_frame();
        }
        let [left, width] = ink.sample(now);
        MarkerFrame {
            left,
            width: width.max(0.),
            curve: Curve::PanelInset(inset),
        }
    }
}

#[derive(Clone, Copy)]
struct Ink([Spring; 2]);

impl Ink {
    fn sample(self, now: Instant) -> [f32; 2] {
        self.0.map(|track| track.position(now))
    }

    fn goal(self) -> [f32; 2] {
        self.0.map(Spring::target)
    }

    fn change(last: Option<Self>, goal: [f32; 2], now: Instant, snap: bool) -> Self {
        if let Some(last) = last
            && !snap
        {
            let timing = if cfg!(target_os = "android") {
                [420, 340]
            } else {
                [260, 200]
            };
            return Self(std::array::from_fn(|i| {
                let duration = Duration::from_millis(timing[i]);
                last.0[i].aim(goal[i], now, duration)
            }));
        }
        Self(goal.map(|value| Spring::rest(value, now)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn marker_crossing_two_sections_splits_the_highlight() {
        let frame = MarkerFrame {
            left: 84.,
            width: 120.,
            curve: Curve::PanelInset(gpui_kit::px(4.)),
        };

        assert!((frame.coverage(4., 120.) - 1. / 3.).abs() < 1e-6);
        assert!((frame.coverage(124., 120.) - 2. / 3.).abs() < 1e-6);
        assert_eq!(frame.coverage(244., 120.), 0.);
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn marker_width_settles_before_the_position_after_reversal() {
        let start = Instant::now();
        let goal = [0., 86.];
        let home = Ink::change(None, goal, start, false);
        let next = Ink::change(Some(home), [320., 128.], start, false);
        let reverse = start + Duration::from_millis(42);
        let back = Ink::change(Some(next), goal, reverse, false);
        for (before, after) in next.0.into_iter().zip(back.0) {
            assert_eq!(before.sample(reverse), after.sample(reverse));
        }
        let fit = reverse + Duration::from_millis(200);
        assert!(!back.0[1].moving(fit));
        assert!(back.0[0].moving(fit));
        assert_eq!(back.sample(reverse + Duration::from_millis(260)), goal);
    }

    #[test]
    fn retarget_preserves_position_and_width() {
        let start = Instant::now();
        let home = Ink::change(None, [0., 38.], start, false);
        let last = Ink::change(Some(home), [220., 68.], start, false);
        let mid = start + Duration::from_millis(97);
        let current = last.sample(mid);
        assert!(current[0] > 0. && current[0] < 220.);
        assert!(current[1] > 38. && current[1] < 68.);
        let target = [75., 38.];
        let next = Ink::change(Some(last), target, mid, false);
        assert_eq!(next.sample(mid), current);
        let travel = if cfg!(target_os = "android") {
            420
        } else {
            260
        };
        assert_eq!(next.sample(mid + Duration::from_millis(travel)), target);
        assert_eq!(
            Ink::change(Some(last), target, mid, true).sample(mid),
            target
        );
    }
}
