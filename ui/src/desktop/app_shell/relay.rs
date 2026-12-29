//! Only the three library routes share this timeline. The selected page owns input,
//! the outgoing layers borrow their existing controls and the last local camera frame.
use std::time::Instant;

use bamboo_ui_home::layout::Layout;
use bamboo_ui_home::stage::ParkedScene;
use gpui_kit::{
    App, Context, Div, InteractiveElement as _, IntoElement, ParentElement as _, Pixels,
    Styled as _, Window, div, px,
};

use super::{AppShell, Route};
use crate::design_system::{Spring, tokens::MOTION_RELAY_WAIT};
use crate::desktop::home::Wings;
use crate::desktop::page_scaffold::{PageExposure, WorkspaceLayout};

const PAGES: [Route; 3] = [Route::Instances, Route::Resources, Route::Multiplayer];

fn index(route: Route) -> Option<usize> {
    PAGES.iter().position(|&page| page == route)
}

struct Turn {
    layers: [Spring; 3],
    warmup: Option<Instant>,
}

impl Turn {
    fn new(from: usize, now: Instant) -> Self {
        Self {
            layers: std::array::from_fn(|i| Spring::rest(f32::from(i == from), now)),
            warmup: Some(now),
        }
    }

    fn sample(&mut self, target: usize, ready: bool, now: Instant) -> [f32; 3] {
        if self
            .warmup
            .is_some_and(|start| !ready && now.duration_since(start) < MOTION_RELAY_WAIT)
        {
            return self.layers.map(|s| s.position(now));
        }
        self.warmup = None;
        let duration = PageExposure::duration();
        for (i, spring) in self.layers.iter_mut().enumerate() {
            *spring = spring.aim(f32::from(i == target), now, duration);
        }
        self.layers.map(|s| s.position(now).clamp(0., 1.))
    }
}

#[derive(Default)]
pub(in crate::desktop) struct Relay {
    current: Option<usize>,
    viewport: [f32; 3],
    turn: Option<Turn>,
    weights: [f32; 3],
    wings: [Option<Wings>; 3],
    stills: [Option<ParkedScene>; 3],
}

impl Relay {
    pub fn exposure(&self, route: Route) -> PageExposure {
        let i = index(route).expect("relay page");
        PageExposure::sample(self.weights[i], self.wings[i].is_some())
    }

    pub(super) fn controls_hidden(&self) -> bool {
        self.current
            .is_some_and(|i| self.exposure(PAGES[i]).controls < 0.1)
    }

    pub fn wings(&self, route: Route) -> Option<Wings> {
        self.wings[index(route)?]
    }

    pub fn still(&self, route: Route) -> Option<&ParkedScene> {
        self.stills[index(route)?].as_ref()
    }

    fn outgoing(&self) -> impl Iterator<Item = Route> + use<> {
        let (weights, current) = (self.weights, self.current);
        PAGES.into_iter().enumerate().filter_map(move |(i, route)| {
            (Some(i) != current && weights[i] > 0.001).then_some(route)
        })
    }

    fn clear(&mut self, i: usize, window: &mut Window, cx: &mut App) {
        self.wings[i] = None;
        if let Some(still) = self.stills[i].take() {
            still.release(window, cx);
        }
    }
}

impl AppShell {
    // Keep the keyed thumbnail slots and the scroll position alive on reversal.
    pub(super) fn workspace_id(route: Route) -> &'static str {
        match route {
            Route::Instances => "instance-workspace",
            Route::Multiplayer => "multiplayer-workspace",
            _ => "workspace",
        }
    }

    // Observe rendered destinations, not navigation requests or asynchronous result updates.
    pub(super) fn prepare_relay(
        &mut self,
        viewport: [f32; 3],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let relay = &mut self.relay;
        let target = index(self.route);
        let previous = std::mem::replace(&mut relay.current, target);
        let resized = std::mem::replace(&mut relay.viewport, viewport) != viewport;
        if resized
            || target.is_none()
            || cx.reduce_motion()
            || window.is_a11y_active()
            || !window.is_window_active()
        {
            relay.turn = None;
        } else if let Some(from) = previous
            && previous != target
        {
            if relay.wings[from].is_some() {
                relay.stills[from] = self.home.scene.update(cx, |stage, _| stage.park());
            }
            relay
                .turn
                .get_or_insert_with(|| Turn::new(from, Instant::now()));
        }
    }

    pub(super) fn advance_relay(
        &mut self,
        wings: Option<Wings>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let relay = &mut self.relay;
        if let Some(i) = relay.current {
            relay.wings[i] = wings;
            if let Some(still) = relay.stills[i].take() {
                self.home
                    .scene
                    .update(cx, |stage, cx| stage.resume(still, window, cx));
            }
            if let Some(turn) = &mut relay.turn {
                // Lay out the new page once before starting. Wait briefly for local GPU
                // work only. Remote data uses the page's regular skeleton and never gates us.
                let now = Instant::now();
                let scene = self.home.scene.read(cx);
                let ready = wings.is_none() || scene.ready(scene.world());
                relay.weights = turn.sample(i, ready, now);
                if turn.warmup.is_some() || turn.layers.iter().any(|s| s.moving(now)) {
                    window.request_animation_frame();
                } else {
                    relay.turn = None;
                }
            }
        }
        if relay.turn.is_none() {
            relay.weights = std::array::from_fn(|i| f32::from(relay.current == Some(i)));
        }
        for (i, route) in PAGES.into_iter().enumerate() {
            if relay.current != Some(i) && relay.weights[i] <= 0.001 {
                if route == Route::Multiplayer {
                    self.lounge.leave(window, cx);
                }
                relay.clear(i, window, cx);
            }
        }
    }

    pub(super) fn retiring_pages(
        &mut self,
        layout: WorkspaceLayout,
        chrome: Layout,
        wings: Wings,
        safe_height: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Div> {
        let mut retiring = Vec::new();
        for route in self.relay.outgoing() {
            let wings = self.relay.wings(route).unwrap_or(wings);
            let alpha = self.relay.exposure(route);
            let body = match route {
                Route::Instances => self
                    .instances_page(safe_height, window, cx)
                    .in_workspace(layout, None, self.appearance.has_backdrop(), px(0.))
                    .into_any_element(),
                Route::Resources => self.resources.update(cx, |view, cx| {
                    view.resources_stage(wings, chrome, alpha, window, cx)
                        .into_any_element()
                }),
                Route::Multiplayer => self
                    .multiplayer_stage(wings, chrome, window, cx)
                    .into_any_element(),
                _ => unreachable!(),
            };
            let mut layer = div().absolute().inset_0().overflow_hidden();
            if route == Route::Resources
                && let Some(still) = self.relay.still(route)
            {
                layer = layer.child(still.paint().opacity(alpha.scene));
            }
            retiring.push(
                layer.child(
                    div()
                        .id(Self::workspace_id(route))
                        .absolute()
                        .inset_0()
                        .top(px(chrome.header))
                        .child(body),
                ),
            );
        }
        if !retiring.is_empty() {
            // Old controls must never receive a click or scroll over the destination.
            retiring.push(div().absolute().inset_0().occlude());
        }
        retiring
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn only_library_routes_share_the_turn() {
        assert_eq!(index(Route::Home), None);
        assert_eq!(index(Route::Settings), None);
        assert_eq!(index(Route::Accounts), None);
        assert_eq!(index(Route::Create), None);
        for (i, route) in PAGES.into_iter().enumerate() {
            assert_eq!(index(route), Some(i));
        }
    }

    #[test]
    fn early_clicks_wait_for_the_controls_but_other_routes_are_not_blocked() {
        let mut relay = Relay::default();
        assert!(!relay.controls_hidden());
        relay.current = index(Route::Resources);
        relay.wings[1] = Some(Wings::new(1260., 1.));
        relay.weights = [0.6, 0.4, 0.];
        assert!(relay.exposure(Route::Resources).scene > 0.);
        assert!(relay.controls_hidden());
        relay.weights = [0.25, 0.75, 0.];
        assert!(!relay.controls_hidden());
    }

    #[test]
    fn warmup_has_a_deadline_and_late_results_cannot_restart_the_turn() {
        let now = Instant::now();
        let mut turn = Turn::new(0, now);
        let limit = now + MOTION_RELAY_WAIT;
        assert_eq!(
            turn.sample(1, false, limit - Duration::from_millis(1)),
            [1., 0., 0.]
        );
        assert_eq!(turn.sample(1, false, limit), [1., 0., 0.]);
        let halfway = limit + Duration::from_millis(80);
        let loading = turn.sample(1, false, halfway);
        assert!(loading[1] > 0. && loading[1] < 1.);
        assert_eq!(turn.sample(1, true, halfway), loading);
        assert_eq!(
            turn.sample(1, true, limit + PageExposure::duration()),
            [0., 1., 0.]
        );
    }

    #[test]
    fn reversing_during_warmup_keeps_the_displayed_page() {
        let now = Instant::now();
        let mut turn = Turn::new(0, now);
        turn.sample(1, false, now);
        let back = now + Duration::from_millis(30);
        assert_eq!(turn.sample(0, true, back), [1., 0., 0.]);
        assert!(!turn.layers.iter().any(|s| s.moving(back)));
    }

    #[test]
    fn reversal_and_third_page_keep_position_and_momentum() {
        let now = Instant::now();
        let mut turn = Turn::new(0, now);
        turn.sample(1, true, now);
        let back = now + Duration::from_millis(75);
        let before = turn.sample(1, true, back);
        assert_eq!(turn.sample(0, true, back), before);
        assert!(turn.sample(0, true, back + Duration::from_millis(1))[1] > before[1]);
        let next = back + Duration::from_millis(36);
        let before = turn.sample(0, true, next);
        assert_eq!(turn.sample(2, false, next), before);
        let mid = turn.sample(2, true, next + Duration::from_millis(40));
        assert!(mid.iter().all(|p| *p > 0. && *p < 1.));
        assert!((mid.iter().sum::<f32>() - 1.).abs() < 0.0001);
        assert_eq!(
            turn.sample(2, true, next + PageExposure::duration()),
            [0., 0., 1.]
        );
    }
}
