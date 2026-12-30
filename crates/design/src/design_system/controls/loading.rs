//! A repeating layout animation requests frames even when the scroll view clips
//! the whole indicator. Let its paint pass decide whether another frame is needed.
use super::*;
use crate::design_system::{motion::animation_frame, spring_phase};
use gpui_kit::{Transformation, ease_in_out, percentage};

#[derive(IntoElement)]
pub(super) enum Cycle {
    Spinner(Pixels, Hsla),
    Sweep(ElementId, Hsla),
    Skeleton(&'static str, Div),
}

fn phase(elapsed: Duration, period: Duration) -> f32 {
    (elapsed.as_secs_f64() / period.as_secs_f64()).fract() as f32
}

fn pulse(t: f32) -> f32 {
    0.6 + 0.4 * spring_phase((2. * t - 1.).abs())
}

fn sweep_left(t: f32) -> f32 {
    let travel = 1. - LINEAR_TRACK_SWEEP_FRACTION;
    travel * 0.5 * (1. - (t * std::f32::consts::TAU).cos())
}

impl RenderOnce for Cycle {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (id, period) = match &self {
            Self::Spinner(..) => ("circle".into(), MOTION_LOADING_SPINNER),
            Self::Sweep(id, _) => (id.clone(), MOTION_PROGRESS_SWEEP),
            Self::Skeleton(id, _) => ((*id).into(), MOTION_SKELETON_PULSE),
        };
        let start = window.with_element_namespace(id, |window| {
            window.use_keyed_state("loading-cycle", cx, |window, _| {
                // Focus changes already refresh the window. Restoring visibility
                // without changing focus needs a wake even when no frame is queued.
                let view = window.current_view();
                let wake = window.observe_window_visibility(move |visibility, _, cx| {
                    if visibility.is_visible() {
                        cx.notify(view);
                    }
                });
                (Instant::now(), wake)
            })
        });
        let t = if cx.reduce_motion() {
            0.
        } else {
            phase(start.read(cx).0.elapsed(), period)
        };
        let face = match self {
            Self::Sweep(_, ink) => div()
                .absolute()
                .top_0()
                .h_full()
                .left(relative(sweep_left(t)))
                .w(relative(LINEAR_TRACK_SWEEP_FRACTION))
                .bg(ink)
                .g2(Curve::Pill),
            Self::Skeleton(_, content) => content.opacity(pulse(t)),
            // Match gpui-component's Spinner icon, intrinsic layout and easing.
            Self::Spinner(size, ink) => div().child(
                Icon::new(IconName::LoaderCircle)
                    .with_size(size)
                    .text_color(ink)
                    .transform(Transformation::rotate(percentage(ease_in_out(t)))),
            ),
        };
        face.child(animation_frame())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_band_reverses_at_the_track_edges_and_wraps_after_a_frame_gap() {
        let period = MOTION_PROGRESS_SWEEP;
        let sample = |elapsed| sweep_left(phase(elapsed, period));

        assert_eq!(sample(Duration::ZERO), 0.);
        assert_eq!(sample(period / 2) + LINEAR_TRACK_SWEEP_FRACTION, 1.);
        assert_eq!(sample(period), 0.);
        assert!((sample(period * 3 + period / 4) - sample(period * 3 / 4)).abs() < 1e-6);
    }

    #[test]
    fn cycles_keep_the_existing_periods_and_skeleton_endpoints() {
        for period in [MOTION_LOADING_SPINNER, MOTION_SKELETON_PULSE] {
            assert_eq!(phase(period, period), 0.);
            assert_eq!(phase(period + period / 2, period), 0.5);
        }
        assert_eq!(pulse(0.), 1.);
        assert_eq!(pulse(0.5), 0.6);
        assert_eq!(pulse(1.), 1.);
    }
}
