// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// Adapted from MochiAnimateHeight.kt. GPUI measures the three slots during prepaint.
use crate::design_system::{MotionPreset, MotionSpring};
use gpui_kit::{
    App, Div, FocusHandle, Pixels, Stateful, Styled as _, Window, base::ElementExt as _, px,
};
use std::{cell::Cell, rc::Rc, time::Instant};

#[derive(Clone, Copy, PartialEq)]
struct Layout {
    width: Pixels,
    rem: Pixels,
    limit: Pixels,
}

#[derive(Clone, Copy)]
struct Track {
    layout: Layout,
    spring: MotionSpring,
    painted: Pixels,
    loading: bool,
}

impl Track {
    fn loading(layout: Layout, height: Pixels) -> Self {
        Self {
            layout,
            spring: MotionSpring::rest(height.into()),
            painted: height,
            loading: true,
        }
    }

    fn measured(
        layout: Layout,
        spring: Option<MotionSpring>,
        target: Pixels,
        painted: Pixels,
        now: Instant,
    ) -> Self {
        let mut spring = spring.unwrap_or_else(|| MotionSpring::rest(target.into()));
        spring.aim(target.into(), now, MotionPreset::SettlePx, false);
        Self {
            layout,
            spring,
            painted,
            loading: false,
        }
    }

    fn freeze(self, layout: Layout) -> Self {
        let painted = self.painted.min(layout.limit);
        Self {
            layout,
            spring: MotionSpring::rest(painted.into()),
            painted,
            loading: false,
        }
    }

    fn resume(self, layout: Layout, now: Instant, reduced: bool) -> Option<MotionSpring> {
        // A pending body already has a visible height. Preserve it on completion
        // even if the viewport also changed; Fit clamps the sample to the new limits.
        if reduced || (!self.loading && self.layout != layout) {
            return None;
        }
        let mut spring = self.spring;
        spring.sample(now, false);
        Some(spring)
    }
}

/// Only the current frame owns these measurements. The spring persists across frames.
pub(super) struct Fit {
    min: Pixels,
    max: Pixels,
    measured: Option<Rc<Cell<Pixels>>>,
    closing: bool,
}

impl Fit {
    pub(super) fn new(min: Pixels, max: Pixels, padding: Option<Pixels>) -> Self {
        Self {
            min: min.max(Pixels::ZERO).min(max),
            max,
            closing: false,
            measured: padding.map(|value| Rc::new(Cell::new(value))),
        }
    }

    pub(super) fn closing(mut self, closing: bool) -> Self {
        self.closing = closing;
        self
    }

    pub(super) fn measure(&self, element: Div) -> Div {
        let Some(total) = self.measured.clone() else {
            return element;
        };
        element.on_prepaint(move |bounds, _, _| {
            total.set(total.get() + bounds.size.height);
        })
    }

    fn clamp(&self, height: Pixels) -> Pixels {
        height.max(self.min).min(self.max)
    }

    pub(super) fn apply(
        self,
        panel: Stateful<Div>,
        focus: &FocusHandle,
        stable_width: Pixels,
        now: Instant,
        window: &mut Window,
        cx: &mut App,
    ) -> Stateful<Div> {
        let layout = Layout {
            // The Pop transform changes the painted width on every frame.
            width: stable_width,
            rem: window.rem_size(),
            limit: self.max,
        };
        let state = window.with_element_namespace("form-height", |window| {
            window.use_keyed_state(focus, cx, |_, _| Cell::new(None::<Track>))
        });
        let previous = state.read(cx).get();
        if self.closing
            && let Some(track) = previous
        {
            let frozen = track.freeze(layout);
            state.read(cx).set(Some(frozen));
            return panel.h(frozen.painted);
        }
        let Some(total) = self.measured.clone() else {
            state.read(cx).set(Some(Track::loading(layout, self.min)));
            return panel.h(self.min);
        };

        // A ready body has no placeholder to animate from. Let flex layout resolve
        // its intrinsic height at the current panel width, keeping the viewport cap.
        let reduced = cx.reduce_motion() || window.is_a11y_active();
        let spring = previous.and_then(|track| track.resume(layout, now, reduced));
        let panel = match spring {
            Some(track) => panel.h(self.clamp(px(track.value()))),
            None => panel.min_h(self.min),
        };
        panel.on_prepaint(move |bounds, window, cx| {
            let target = self.clamp(total.get());
            let painted = bounds.size.height;
            let next = Track::measured(layout, spring, target, painted, now);
            state.read(cx).set(Some(next));
            // A flex viewport can report a smaller intrinsic size than its body.
            // Let the next fixed-height layout correct it, never poll a static layout.
            let correct = !reduced && spring.is_none() && (painted - target).abs() > px(0.5);
            if next.spring.running() || correct {
                window.request_animation_frame();
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn layout() -> Layout {
        Layout {
            width: px(480.),
            rem: px(16.),
            limit: px(600.),
        }
    }

    #[test]
    fn ready_content_starts_at_its_measured_height_without_a_follow_up_animation() {
        let now = Instant::now();
        let ready = Track::measured(layout(), None, px(312.), px(312.), now);
        assert_eq!(ready.spring.value(), 312.);
        assert!(!ready.spring.running());
        let same = ready.resume(layout(), now, false).unwrap();
        let next = Track::measured(layout(), Some(same), px(312.), px(312.), now);
        assert!(!next.spring.running());
    }

    #[test]
    fn resolving_during_entry_grows_from_the_visible_placeholder_even_after_reflow() {
        let now = Instant::now();
        let loading = Track::loading(layout(), px(194.));
        let narrow = Layout {
            width: px(360.),
            ..layout()
        };
        let spring = loading.resume(narrow, now, false);
        let ready = Track::measured(narrow, spring, px(480.), px(194.), now);
        assert_eq!(ready.spring.value(), 194.);
        let later = now + Duration::from_millis(16);
        let moving = ready.resume(narrow, later, false).unwrap();
        assert!(moving.value() > 194. && moving.value() < 480.);
        assert!(moving.velocity() > 0.);
        assert!(loading.resume(narrow, now, true).is_none());
    }

    #[test]
    fn resolving_at_the_same_width_keeps_the_placeholder_then_retargets_in_motion() {
        let now = Instant::now();
        let loading = Track::loading(layout(), px(152.));
        let ready = Track::measured(
            layout(),
            loading.resume(layout(), now, false),
            px(400.),
            px(152.),
            now,
        );
        assert_eq!(ready.spring.value(), 152.);
        assert!(ready.spring.running());

        let mid = now + Duration::from_millis(64);
        let spring = ready.resume(layout(), mid, false).unwrap();
        assert!((152.0..400.0).contains(&spring.value()));
        assert!(spring.velocity() > 0.);
        let painted = px(spring.value());
        let changed = Track::measured(layout(), Some(spring), px(220.), painted, mid);
        assert_eq!(changed.spring.value(), spring.value());
        assert_eq!(changed.spring.velocity(), spring.velocity());
        let frozen = changed.freeze(layout());
        assert_eq!(frozen.painted, painted);
        assert!(!frozen.spring.running());
        assert_eq!(
            changed
                .freeze(Layout {
                    limit: px(120.),
                    ..layout()
                })
                .painted,
            px(120.)
        );
    }

    #[test]
    fn reflow_and_reduced_motion_discard_the_old_target_without_replaying_it() {
        let now = Instant::now();
        let moving = Track::measured(
            layout(),
            Some(MotionSpring::rest(152.)),
            px(400.),
            px(152.),
            now,
        );
        let smaller = Layout {
            width: px(360.),
            ..layout()
        };
        let scaled = Layout {
            rem: px(20.),
            ..layout()
        };
        let short = Layout {
            limit: px(240.),
            ..layout()
        };
        for (layout, reduced) in [
            (smaller, false),
            (scaled, false),
            (short, false),
            (layout(), true),
        ] {
            assert!(moving.resume(layout, now, reduced).is_none());
            let ready = Track::measured(layout, None, px(230.), px(230.), now);
            let spring = ready.resume(layout, now, false).unwrap();
            assert_eq!(spring.value(), 230.);
            assert!(!spring.running());
        }
    }

    #[test]
    fn content_fits_between_loading_height_and_the_reserved_viewport() {
        let fit = Fit::new(px(220.), px(480.), Some(px(8.)));
        assert_eq!(fit.clamp(px(100.)), px(220.));
        assert_eq!(fit.clamp(px(312.)), px(312.));
        assert_eq!(fit.clamp(px(920.)), px(480.));
        let tiny = Fit::new(px(220.), px(150.), None);
        assert_eq!(tiny.min, px(150.));
        assert_eq!(tiny.clamp(px(920.)), px(150.));
    }
}
