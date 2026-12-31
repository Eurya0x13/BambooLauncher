// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// Adapted MochiDialog.kt's presence, interrupted segments and scrim to GPUI.
// A dialog owner keeps the exit lifetime and restores focus after its own close.
use crate::design_system::{MotionPreset, MotionSpring, smooth};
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
    progress: MotionSpring,
    segment: Segment,
    #[cfg(target_os = "android")]
    back: f32,
}

impl Presence {
    fn new(now: Instant) -> Self {
        let mut progress = MotionSpring::rest(0.);
        progress.aim(1., now, MotionPreset::Pop, false);
        Self {
            progress,
            segment: Segment::ENTER,
            #[cfg(target_os = "android")]
            back: 0.,
        }
    }

    fn advance(&mut self, now: Instant, closing: bool, reduce: bool) -> bool {
        if closing != self.segment.closing {
            let progress = self.progress.value();
            self.segment = if !closing && progress <= 0. {
                Segment::ENTER
            } else {
                Segment {
                    closing,
                    progress,
                    from: self.pose(),
                }
            };
        }

        let profile = if closing {
            MotionPreset::Settle
        } else {
            MotionPreset::Pop
        };
        self.progress.aim(f32::from(!closing), now, profile, reduce);
        let progress = self.progress.sample(now, reduce);
        // The panel has faded and the scrim covers less than a color step.
        // Do not let an invisible modal capture the next click on slow frames.
        if closing && progress <= 1. / 255. && self.progress.velocity() <= 0. {
            self.progress = MotionSpring::rest(0.);
        }
        self.progress.running()
    }

    fn pose(self) -> Pose {
        let pose = self.segment.sample(self.progress.value());
        #[cfg(target_os = "android")]
        let pose = Pose {
            scale: pose.scale * (1. - (1. - END.scale) * self.back),
            alpha: pose.alpha,
        };
        pose
    }
}

pub(super) type Completion = Box<dyn FnOnce(&mut Window, &mut App)>;

#[derive(IntoElement)]
pub(super) struct Surface {
    pub host: Dialog,
    pub focus: FocusHandle,
    pub panel: gpui_kit::Stateful<Div>,
    pub fit: Option<super::fit::Fit>,
    pub backdrop: Div,
    pub width: Pixels,
    pub available: Pixels,
    pub closing: bool,
    pub force_end: bool,
    pub after_exit: Option<Completion>,
}

impl RenderOnce for Surface {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let now = Instant::now();
        let state = window.with_element_namespace("form-presence", |window| {
            window.use_keyed_state(&self.focus, cx, |_, _| Cell::new(Presence::new(now)))
        });
        let state = state.read(cx);
        let mut motion = state.get();
        let moving = motion.advance(
            now,
            self.closing,
            self.force_end || cx.reduce_motion() || window.is_a11y_active(),
        );
        // Capture the previous scaled pose in the exit segment before
        // removing the interactive preview on commit.
        #[cfg(target_os = "android")]
        {
            motion.back = if self.closing {
                0.
            } else {
                crate::design_system::BackPreview::current(window, cx).dialog
            };
        }
        state.set(motion);
        if moving {
            window.request_animation_frame();
        } else if let Some(done) = self.after_exit {
            window.defer(cx, done);
        }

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
            .when_some(self.fit, |panel, fit| {
                fit.closing(self.closing)
                    .apply(panel, &self.focus, self.width, now, window, cx)
            })
            .opacity(pose.alpha)
            .when(self.closing, |panel| {
                panel
                    .capture_key_down(|_, _, cx| cx.stop_propagation())
                    .capture_key_up(|_, _, cx| cx.stop_propagation())
            });
        // GPUI defers popups to the window root. Lift only the foreground form,
        // leaving its scrim, the editor board and the page beneath it stationary.
        #[cfg(target_os = "android")]
        let panel = {
            use crate::android_insets::KeyboardReveal;

            let offset = window.with_element_namespace("form-keyboard", |window| {
                window.use_keyed_state(&self.focus, cx, |_, _| Cell::new(KeyboardReveal::default()))
            });
            let mut reveal = offset.read(cx).get();
            let lift = reveal.offset(window, cx);
            offset.read(cx).set(reveal);
            panel.relative().top(-lift)
        };
        let popup = crate::design_system::scaled_panel(panel, zoom);
        let scrim = self.backdrop.opacity(motion.progress.value().clamp(0., 1.));

        // Block presses on a departing panel without surrendering the host's focus trap.
        self.host
            .backdrop(scrim)
            .popup(popup)
            .when(self.closing, |host| {
                host.child(
                    div()
                        .absolute()
                        .inset_0()
                        .occlude()
                        .on_any_mouse_down(|_, _, cx| cx.stop_propagation())
                        .on_scroll(|_, _, cx| cx.stop_propagation()),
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
        assert!(state.advance(now + Duration::from_millis(36), false, false));
        let opening = state.pose();
        assert!((1.0..1.12).contains(&opening.scale));
        assert!((0.0..1.0).contains(&opening.alpha));
        let before = (state.progress.value(), state.progress.velocity());
        let reverse = now + Duration::from_millis(36);
        state.advance(reverse, true, false);
        assert_eq!(state.pose(), opening);
        assert_eq!((state.progress.value(), state.progress.velocity()), before);
        let reopen = reverse + Duration::from_millis(48);
        state.advance(reopen, true, false);
        let closing = state.pose();
        state.advance(reopen, false, false);
        assert_eq!(state.pose(), closing);
        assert!(!state.advance(reopen, true, true));
        assert_eq!(state.pose(), END);
    }

    #[test]
    fn dismissal_retains_the_last_pose_then_quiesces_even_when_interrupted() {
        let start = Instant::now();
        for age in [0, 64, 900] {
            let mut state = Presence::new(start);
            for t in (0..age).step_by(16) {
                state.advance(start + Duration::from_millis(t), false, false);
            }
            let before = state.pose();
            let closing = start + Duration::from_millis(age);
            let active = state.advance(closing, true, false);
            if age == 0 {
                assert!(!active);
            } else {
                assert!(active);
                assert_eq!(before, state.pose());
            }
            for tick in 1..=60 {
                state.advance(closing + Duration::from_millis(tick * 16), true, false);
            }
            assert!(!state.advance(closing + Duration::from_secs(1), true, false));
            assert_eq!(state.pose().alpha, 0.);
        }
    }

    #[test]
    fn a_slow_frame_after_close_cannot_keep_an_invisible_modal_mounted() {
        let start = Instant::now();
        let mut state = Presence::new(start);
        let close = start + Duration::from_secs(1);
        state.advance(close, false, false);
        assert!(state.advance(close, true, false));
        assert!(state.advance(close + Duration::from_millis(80), true, false));
        assert!(!state.advance(close + Duration::from_millis(360), true, false));
        assert_eq!(state.pose().alpha, 0.);
    }

    #[test]
    fn reduced_motion_during_presence_completes_without_another_frame() {
        let now = Instant::now();
        let mut state = Presence::new(now);
        state.advance(now + Duration::from_millis(48), false, false);
        assert!(!state.advance(now + Duration::from_millis(64), false, true));
        assert_eq!(
            state.pose(),
            Pose {
                scale: 1.,
                alpha: 1.
            }
        );
        assert!(!state.advance(now + Duration::from_millis(80), true, true));
        assert_eq!(state.pose(), END);
        assert_eq!(state.progress.velocity(), 0.);
    }
}
