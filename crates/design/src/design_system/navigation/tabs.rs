// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
//! MochiTabRow RevealSelection and centerOnResize adapted to GPUI scroll offsets.
use super::super::FollowSpring;
use super::follow::settle_tab;
use gpui_kit::{ScrollHandle, Window, px};
use std::{cell::Cell, time::Instant};

/// The measured and equal-width tab rows use the same scroll gesture and timing.
#[derive(Default)]
pub struct TabScroll {
    scroll: ScrollHandle,
    strip: Cell<Option<TabStrip>>,
    pan: Cell<Option<(FollowSpring, Instant)>>,
    page: Cell<Option<f32>>,
}

impl TabScroll {
    pub fn handle(&self) -> &ScrollHandle {
        &self.scroll
    }

    pub fn recenter(&self) {
        self.strip.set(None);
        self.page.set(None);
        self.stop();
    }

    pub fn stop(&self) {
        self.pan.set(None);
    }

    /// Directly dragging a label holds the strip still. Center it on release,
    /// even if the finger ended exactly on a label and the line is at rest.
    pub fn release_strip(&self) {
        if self.strip.get().is_some_and(|s| s.extent > s.viewport) {
            let start = FollowSpring::rest(self.scroll.offset().x.into());
            self.pan.set(Some((start, Instant::now())));
        }
    }

    /// The pager already animates its position. A second spring here would
    /// make the row lag behind the line, particularly after a direction change.
    pub fn follow_pager(
        &self,
        viewport: f32,
        extent: f32,
        center: f32,
        position: f32,
        manual: bool,
        reduced: bool,
    ) -> bool {
        let strip = TabStrip {
            viewport,
            extent,
            center,
        };
        let last = self.page.replace(Some(position));
        if self.pan.get().is_some() && !manual {
            return self.advance(strip, Instant::now(), reduced);
        }
        let previous = self.strip.replace(Some(strip));
        let mut offset = self.scroll.offset();
        let mut x = strip.offset();
        if let Some(previous) = previous
            && previous.viewport == viewport
            && let Some(last) = last
        {
            if manual || last == position {
                // Count labels can change width without resizing the viewport.
                // Keep the reader's offset, clamping only to the new scroll range.
                x = f32::from(offset.x);
            } else {
                // RevealSelection: let a manually scrolled row catch up gradually.
                let keep = (1. - 4. * (position - last).abs()).max(0.);
                x += (f32::from(offset.x) - previous.offset()) * keep;
            }
        }
        let x = px(x.clamp((viewport - extent).min(0.), 0.));
        if x != offset.x {
            offset.x = x;
            self.scroll.set_offset(offset);
        }
        false
    }

    pub fn reveal(
        &self,
        viewport: f32,
        tabs: impl Iterator<Item = (f32, bool)>,
        window: &Window,
        reduced: bool,
    ) {
        let Some(strip) = TabStrip::measure(viewport, tabs) else {
            self.recenter();
            return;
        };
        if self.advance(strip, Instant::now(), reduced) {
            window.request_animation_frame();
        }
    }

    fn advance(&self, strip: TabStrip, now: Instant, reduced: bool) -> bool {
        let previous = self.strip.replace(Some(strip));
        let mut offset = self.scroll.offset();
        if previous == Some(strip) && self.pan.get().is_none() {
            // A gesture can leave the selection off-center until it changes again.
            return false;
        }

        let goal = strip.offset();
        let mut next = FollowSpring::rest(goal);
        if !reduced && let Some(old) = previous.filter(|old| old.viewport == strip.viewport) {
            next = FollowSpring::rest(offset.x.into());
            if let Some((mut pan, last)) = self.pan.get() {
                let elapsed = now.saturating_duration_since(last).as_secs_f32();
                settle_tab(&mut pan, old.offset(), elapsed);
                next = pan;
            }
        }

        let moving = !next.settled(goal, 1.);
        self.pan.set(moving.then_some((next, now)));
        let x = px(if moving { next.position } else { goal });
        let changed = x != offset.x;
        if changed {
            offset.x = x;
            self.scroll.set_offset(offset);
        }
        // A row measured in prepaint also needs to paint the last offset next frame.
        moving || changed
    }
}

#[derive(Clone, Copy, PartialEq)]
struct TabStrip {
    viewport: f32,
    extent: f32,
    center: f32,
}

impl TabStrip {
    fn measure(viewport: f32, tabs: impl Iterator<Item = (f32, bool)>) -> Option<Self> {
        let mut extent = 0.;
        let mut center = None;
        for (width, selected) in tabs {
            if selected {
                center = Some(extent + width * 0.5);
            }
            extent += width;
        }

        Some(Self {
            viewport,
            extent,
            center: center?,
        })
    }

    fn offset(self) -> f32 {
        // GPUI stores the content offset, the negative of Compose's scroll value.
        (self.viewport * 0.5 - self.center)
            .round()
            .clamp((self.viewport - self.extent).min(0.), 0.)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn pager_follows_quarter_pages_and_catches_up_from_a_manual_scroll() {
        let scroll = TabScroll::default();
        let follow = |page, manual| {
            scroll.follow_pager(200., 800., 50. + page * 100., page, manual, false);
            f32::from(scroll.handle().offset().x)
        };
        assert_eq!(follow(3., false), -250.);
        let mut manual = scroll.handle().offset();
        manual.x = px(-150.);
        scroll.handle().set_offset(manual);
        assert_eq!(follow(3., false), -150.);
        // A 0.1-page move retains 60% of the prior 100px manual offset.
        assert!((follow(3.1, false) + 200.).abs() < 0.001);
        assert_eq!(follow(3.5, false), -300.);
        assert_eq!(follow(3.75, true), -300.);
        assert_eq!(follow(4., false), -350.);
        assert_eq!(follow(0., false), 0.);
        assert_eq!(follow(7., false), -600.);
        assert_eq!(follow(2., true), -600.);
        scroll.release_strip();
        scroll.follow_pager(200., 800., 250., 2., false, true);
        assert_eq!(scroll.handle().offset().x, px(-150.));
    }

    #[test]
    fn refreshed_counts_preserve_browsing_but_a_viewport_resize_recenters() {
        for reduced in [false, true] {
            let scroll = TabScroll::default();
            let follow = |width, extent, center, manual| {
                assert!(!scroll.follow_pager(width, extent, center, 3., manual, reduced));
                f32::from(scroll.handle().offset().x)
            };
            assert_eq!(follow(200., 800., 350., false), -250.);
            let mut offset = scroll.handle().offset();
            offset.x = px(-400.);
            scroll.handle().set_offset(offset);
            assert_eq!(follow(200., 850., 370., true), -400.);
            assert_eq!(follow(200., 820., 360., false), -400.);
            assert_eq!(follow(200., 580., 350., true), -380.);
            assert_eq!(follow(160., 580., 350., false), -270.);
            assert_eq!(follow(160., 140., 110., false), 0.);
        }
    }

    #[test]
    fn scroll_keeps_velocity_on_reversal_and_relinquishes_control_to_a_gesture() {
        let now = Instant::now();
        let scroll = TabScroll::default();
        let strip =
            |active| TabStrip::measure(200., (0..8).map(|index| (100., index == active))).unwrap();
        scroll.advance(strip(0), now, false);
        assert_eq!(scroll.handle().offset().x, px(0.));
        scroll.advance(strip(7), now, false);
        let turn = now + Duration::from_millis(52);
        scroll.advance(strip(7), turn, false);
        let midpoint = scroll.handle().offset().x;
        assert!(px(-600.) < midpoint && midpoint < px(0.));
        scroll.advance(strip(0), turn, false);
        assert_eq!(scroll.handle().offset().x, midpoint);
        scroll.advance(strip(0), turn + Duration::from_millis(8), false);
        assert!(scroll.handle().offset().x < midpoint);

        scroll.stop();
        let manual = scroll.handle().offset();
        assert!(!scroll.advance(strip(0), now + Duration::from_secs(1), false));
        assert_eq!(scroll.handle().offset(), manual);
        scroll.advance(strip(7), now + Duration::from_secs(2), true);
        assert_eq!(scroll.handle().offset().x, px(-600.));
        assert!(scroll.pan.get().is_none());
    }

    #[test]
    fn first_layout_and_resize_snap_without_replaying_the_selection() {
        let scroll = TabScroll::default();
        let strip =
            |width| TabStrip::measure(width, (0..5).map(|index| (80., index == 3))).unwrap();
        let now = Instant::now();
        scroll.advance(strip(160.), now, false);
        assert_eq!(scroll.handle().offset().x, px(-200.));
        scroll.advance(strip(240.), now, false);
        assert_eq!(scroll.handle().offset().x, px(-160.));
        assert!(scroll.pan.get().is_none());
        assert!(TabStrip::measure(240., [(80., false)].into_iter()).is_none());
    }

    #[test]
    fn the_selected_tab_is_centered_or_stops_at_a_scroll_edge() {
        let strip = |viewport, active| {
            let tabs = [82., 121., 88., 62., 110., 76.];
            TabStrip::measure(
                viewport,
                tabs.into_iter().enumerate().map(|(i, w)| (w, active == i)),
            )
            .unwrap()
        };
        assert_eq!(strip(270., 0).offset(), 0.);
        assert_eq!(strip(270., 2).offset(), -112.);
        assert_eq!(strip(270., 5).offset(), -269.);
        assert_eq!(strip(900., 5).offset(), 0.);
        for width in [200., 270., 340., 539., 700.] {
            for i in 0..6 {
                let strip = strip(width, i);
                let x = strip.offset() + strip.center;
                assert!((0.0..=width).contains(&x));
            }
        }
    }
}
