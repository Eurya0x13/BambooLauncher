// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// Adapted MochiDialog.kt's presence, interrupted segments and scrim to GPUI.
// A dialog owner keeps the exit lifetime and restores focus after its own close.
use crate::design_system::{FollowSpring, smooth};
use gpui_kit::{
    App, Div, FocusHandle, InteractiveElement as _, IntoElement, ParentElement as _, Pixels,
    RenderOnce, Styled as _, Window, base::Dialog, div, prelude::FluentBuilder as _,
};
use std::{cell::Cell, time::Instant};

#[derive(Clone, Copy, Debug, PartialEq)]
struct Pose {
    scale: f32,
    alpha: f32,
}

const START: Pose = Pose {
    scale: 1.12,
    alpha: 0.,
};
const END: Pose = Pose {
    scale: 0.94,
    alpha: 0.,
};

#[derive(Clone, Copy)]
struct Segment {
    closing: bool,
    progress: f32,
    from: Pose,
}

impl Segment {
    const ENTER: Self = Self {
        closing: false,
        progress: 0.,
        from: START,
    };

    fn sample(self, p: f32) -> Pose {
        let from = self.progress;
        if self.closing {
            if from < 0.0001 {
                return END;
            }
            let t = ((from - p) / from).clamp(0., 1.);
            let zero = (from - 0.72).max(0.);
            return Pose {
                scale: self.from.scale + (END.scale - self.from.scale) * t,
                alpha: self.from.alpha * smooth((p - zero) / (from - zero)),
            };
        }

        let scale = if from > 1.0001 {
            let t = ((p - 1.) / (from - 1.)).clamp(0., 1.);
            1. + (self.from.scale - 1.) * t
        } else if p > 1. {
            1. - (START.scale - 1.) * (p - 1.)
        } else if from < 0.9999 {
            let t = ((p - from) / (1. - from)).clamp(0., 1.);
            self.from.scale + (1. - self.from.scale) * t
        } else {
            1.
        };
        let ramp = (1. - from).clamp(0.0001, 0.65);
        let alpha = self.from.alpha + (1. - self.from.alpha) * smooth((p - from) / ramp);
        Pose { scale, alpha }
    }
}

#[derive(Clone, Copy)]
struct Presence {
    progress: FollowSpring,
    segment: Segment,
    last: Instant,
}

impl Presence {
    fn new(now: Instant) -> Self {
        Self {
            progress: FollowSpring::rest(0.),
            segment: Segment::ENTER,
            last: now,
        }
    }

    fn advance(&mut self, now: Instant, exit: f32, reduce: bool) -> bool {
        let mut dt = now.saturating_duration_since(self.last).as_secs_f32();
        self.last = now;
        let closing = exit > 0.;
        let target = if closing { 0. } else { 1. };
        if closing != self.segment.closing {
            // Idle time before a dismissal does not belong to the new segment.
            dt = 0.;
            let progress = self.progress.position;
            self.segment = if !closing && progress <= 0. {
                Segment::ENTER
            } else {
                Segment {
                    closing,
                    progress,
                    from: self.segment.sample(progress),
                }
            };
        }

        if !reduce && exit < 1. {
            let (response, damping) = if closing { (0.28, 1.) } else { (0.36, 0.78) };
            self.progress.step(target, dt, response, damping);
            if !self.progress.settled(target, 1.) {
                return true;
            }
        }
        self.progress = FollowSpring::rest(target);
        false
    }

    fn pose(self) -> Pose {
        self.segment.sample(self.progress.position)
    }
}

#[derive(IntoElement)]
pub(super) struct Surface {
    pub host: Dialog,
    pub focus: FocusHandle,
    pub panel: gpui_kit::Stateful<Div>,
    pub backdrop: Div,
    pub width: Pixels,
    pub available: Pixels,
    pub exit: f32,
}

impl RenderOnce for Surface {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let now = Instant::now();
        let state = window.with_element_namespace("form-presence", |window| {
            window.use_keyed_state(&self.focus, cx, |_, _| Cell::new(Presence::new(now)))
        });
        let state = state.read(cx);
        let mut motion = state.get();
        if motion.advance(
            now,
            self.exit,
            cx.reduce_motion() || window.is_a11y_active(),
        ) {
            window.request_animation_frame();
        }
        state.set(motion);

        let pose = motion.pose();
        let width = (self.width * pose.scale).min(self.available);
        let zoom = if self.width > Pixels::ZERO {
            width / self.width
        } else {
            1.
        };
        let panel = self
            .panel
            .w(width)
            .opacity(pose.alpha)
            .when(self.exit > 0., |panel| {
                panel.capture_key_down(|_, _, cx| cx.stop_propagation())
            });
        let popup = crate::design_system::scaled_panel(panel, zoom);
        let scrim = self
            .backdrop
            .opacity(motion.progress.position.clamp(0., 1.));

        // Block presses on a departing panel without surrendering the host's focus trap.
        self.host
            .backdrop(scrim)
            .popup(popup)
            .when(self.exit > 0., |host| {
                host.child(
                    div()
                        .absolute()
                        .inset_0()
                        .occlude()
                        .on_any_mouse_down(|_, _, cx| cx.stop_propagation()),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn dialog_grows_inward_and_dismisses_at_a_different_scale() {
        let now = Instant::now();
        let mut state = Presence::new(now);
        assert_eq!(state.pose(), START);
        assert!(state.advance(now + Duration::from_millis(36), 0., false));
        let opening = state.pose();
        assert!((1.0..1.12).contains(&opening.scale));
        assert!((0.0..1.0).contains(&opening.alpha));
        let before = state.progress;
        state.advance(state.last, 0.01, false);
        assert_eq!(state.pose(), opening);
        assert_eq!(state.progress, before);
        state.advance(state.last + Duration::from_millis(48), 0.5, false);
        let closing = state.pose();
        state.advance(state.last, 0., false);
        assert_eq!(state.pose(), closing);
        assert!(!state.advance(state.last, 1., false));
        assert_eq!(state.pose(), END);
    }

    #[test]
    fn reduced_motion_during_presence_completes_without_another_frame() {
        let now = Instant::now();
        let mut state = Presence::new(now);
        state.advance(now + Duration::from_millis(48), 0., false);
        assert!(!state.advance(now + Duration::from_millis(64), 0., true));
        assert_eq!(
            state.pose(),
            Pose {
                scale: 1.,
                alpha: 1.
            }
        );
        assert!(!state.advance(now + Duration::from_millis(80), 0.1, true));
        assert_eq!(state.pose(), END);
        assert_eq!(state.progress.velocity, 0.);
    }
}
