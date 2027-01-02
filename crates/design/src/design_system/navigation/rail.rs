// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
//! Mochi RailInteraction.kt and TabDragTracker, using the bound GPUI pointer chain.
use super::{Curve, MarkerFrame, NavigationMarker, SidebarLayout};
use crate::design_system::{MotionPreset, MotionSpring, tokens::logical};
use gpui_kit::{
    App, HitboxBehavior, IntoElement, PointerKind, PointerPass, Styled, TouchId, TouchPhase,
    Window, canvas, px,
};
use std::{cell::Cell, rc::Rc};

#[derive(Clone, Copy)]
struct Drag {
    id: TouchId,
    generation: u64,
    down: f32,
    last: f32,
    index: f32,
    dragging: bool,
}

impl Drag {
    fn advance(&mut self, y: f32, pitch: f32, scale: f32) {
        if !self.dragging {
            let dy = y - self.down;
            let slop = logical::SPACE_S1 * scale;
            if dy.abs() <= slop {
                return;
            }
            self.last = self.down + slop.copysign(dy);
            self.dragging = true;
        }
        let delta = y - self.last;
        let gap = self.index - self.last / pitch;
        self.last = y;
        let raw = y / pitch;
        self.index = if gap.abs() <= 1e-4 {
            raw
        } else if gap * delta > 0. {
            // When moving toward the snapped center, let the finger catch up.
            let lead = self.index + delta / pitch * 0.25;
            if (lead - raw) * gap <= 0. { raw } else { lead }
        } else {
            let catchup = delta.abs() * 0.6 / (logical::SPACE_S4 * scale).max(1.);
            raw + (gap.abs() - catchup).max(0.).copysign(gap)
        };
    }

    fn shown(self, last: f32) -> f32 {
        let edge = self.index.clamp(0., last);
        let over = self.index - edge;
        let pull = 1. - 1. / (1. + over.abs() * 0.55);
        edge + (pull / (1. + pull / 0.35)).copysign(over)
    }
}

impl NavigationMarker {
    pub fn rail_frame(
        &self,
        target: Option<[f32; 2]>,
        held: bool,
        layout: SidebarLayout,
        count: usize,
        window: &mut Window,
        cx: &mut App,
    ) -> MarkerFrame {
        #[cfg(target_os = "android")]
        let previous = self.0.get().map(|ink| ink.sample());
        let mut frame = self.frame(target, Curve::Control, window, cx);
        #[cfg(target_os = "android")]
        {
            let ticks =
                window.use_keyed_state("rail-ticks", cx, |_, _| crate::android::Ticks::default());
            if held
                && crate::android::launcher(cx)
                && window.last_input_was_touch()
                && window.is_window_active()
                && let Some(previous) = previous
                && layout.crossed(previous, [frame.left, frame.width], count)
            {
                ticks.read(cx).tick(cx);
            }
        }
        #[cfg(not(target_os = "android"))]
        let _ = (layout, count);
        let state =
            window.use_keyed_state("rail-lift", cx, |_, _| Cell::new(MotionSpring::rest(1.)));
        let spring = state.read(cx);
        let mut lift = spring.get();
        let now = std::time::Instant::now();
        let reduced = cx.reduce_motion();
        let preset = if held {
            MotionPreset::PressDown
        } else {
            MotionPreset::PressRelease
        };
        lift.aim(
            if held && !reduced { 1.12 } else { 1. },
            now,
            preset,
            reduced,
        );
        frame.lift = lift.sample(now, reduced);
        spring.set(lift);
        if lift.running() {
            window.request_animation_frame();
        }
        self.0.set(self.0.get().map(|ink| ink.held(held)));
        frame
    }
}

impl SidebarLayout {
    // TabBarState uses the rendered spring head, not the raw finger target.
    #[cfg(any(test, target_os = "android"))]
    fn crossed(self, before: [f32; 2], after: [f32; 2], count: usize) -> bool {
        let center = self.margin + self.header + self.row * 0.5;
        let slot = |[top, height]: [f32; 2]| {
            ((top + height * 0.5 - center) / (self.row + self.gap))
                .round()
                .clamp(0., count.saturating_sub(1) as f32)
        };
        before[1] > 0. && after[1] > 0. && slot(before) != slot(after)
    }

    pub fn rail_input<F>(
        self,
        count: usize,
        selected: Option<usize>,
        scrollable: bool,
        window: &mut Window,
        cx: &mut App,
        select: F,
    ) -> (Option<f32>, impl IntoElement + use<F>)
    where
        F: Fn(&usize, &mut Window, &mut App) + 'static,
    {
        let pitch = self.row + self.gap;
        let last = count.saturating_sub(1) as f32;
        let scale = self.scale;
        let state =
            window.use_keyed_state("rail-drag", cx, |_, _| Rc::new(Cell::new(None::<Drag>)));
        let active = state.read(cx).clone();
        let position = active.get().map(|d| d.shown(last));
        let input = canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |bounds, hit, window, _| {
                let view = window.current_view();
                let center = bounds.top() + px(self.row * 0.5);
                let size = window.viewport_size();
                crate::pointer::tap_and_press(&hit, window, move |e, pass, window, cx| {
                    use TouchPhase::*;
                    // The sensor is painted last. Claim in Main before the row handles
                    // release, so tap_and_press also records ownership of the drag.
                    if pass != PointerPass::Main && e.phase != Cancelled {
                        return;
                    }
                    let y = f32::from(e.position.y - center);
                    let touch = e.kind == PointerKind::Touch;
                    let generation = window.touch_generation();
                    if e.phase == Started {
                        let index = (y / pitch).round().clamp(0., last);
                        if active.get().is_some()
                            || (touch && window.active_touch_count() > 1)
                            || (scrollable && selected != Some(index as usize))
                        {
                            return;
                        }
                        active.set(Some(Drag {
                            id: e.id,
                            generation,
                            down: y,
                            last: y,
                            index,
                            dragging: false,
                        }));
                        cx.notify(view);
                        return;
                    }
                    let Some(mut drag) = active.get().filter(|d| d.id == e.id) else {
                        return;
                    };
                    if e.phase == Cancelled
                        || !window.is_window_active()
                        || window.viewport_size() != size
                        || generation != drag.generation
                        || (!drag.dragging && e.move_consumed())
                    {
                        active.set(None);
                        cx.notify(view);
                        return;
                    }
                    if e.phase == Moved {
                        drag.advance(y, pitch, scale);
                        if drag.dragging {
                            e.consume_move();
                            active.set(Some(drag));
                            cx.notify(view);
                        }
                    } else if e.phase == Ended {
                        active.set(None);
                        if drag.dragging {
                            e.consume_move();
                            let target = drag.index.round().clamp(0., last) as usize;
                            select(&target, window, cx);
                        }
                        cx.notify(view);
                    }
                });
            },
        )
        .absolute()
        .left(px(self.inset))
        .top(px(self.margin + self.header))
        .w(px(self.width))
        .h(px(pitch * count as f32 - self.gap));
        (position, input)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detents_use_rendered_centers_and_clamp_edge_bounce() {
        let layout = SidebarLayout::new(false, true, 1., 360., 6);
        let at = |x| layout.face([layout.margin + (layout.row + layout.gap) * x, layout.row]);
        assert!(!layout.crossed(at(0.), at(0.49), 4));
        assert!(layout.crossed(at(0.49), at(0.51), 4));
        assert!(layout.crossed(at(0.51), at(0.49), 4));
        assert!(!layout.crossed(at(3.), at(3.8), 4));
        assert!(!layout.crossed([0., 0.], at(2.), 4));
    }

    fn press(y: f32, pitch: f32) -> Drag {
        Drag {
            id: TouchId(1),
            generation: 1,
            down: y,
            last: y,
            index: (y / pitch).round(),
            dragging: false,
        }
    }

    #[test]
    fn off_center_grabs_absorb_slop_then_catch_up_without_reversing() {
        for scale in [0.875, 1., 1.5] {
            let pitch = 60. * scale;
            let mut drag = press(22. * scale, pitch);
            drag.advance(26. * scale, pitch, scale);
            assert!(!drag.dragging);
            let mut last = drag.index;
            for y in 27..=120 {
                drag.advance(y as f32 * scale, pitch, scale);
                assert!(drag.index >= last);
                last = drag.index;
            }
            assert!((drag.index - 2.).abs() < 0.001);
            drag.advance(pitch, pitch, scale);
            assert_eq!(drag.index, 1.);
        }
    }

    #[test]
    fn travel_toward_a_center_starts_gently_and_overscroll_is_bounded() {
        let mut drag = press(20., 60.);
        drag.advance(12., 60., 1.);
        assert!((drag.index + 1. / 60.).abs() < 0.001);
        drag.advance(-600., 60., 1.);
        assert!((-0.35..0.).contains(&drag.shown(3.)));
        drag.advance(900., 60., 1.);
        assert!((3.0..3.35).contains(&drag.shown(3.)));
        drag.advance(120., 60., 1.);
        assert_eq!(drag.shown(3.), 2.);
    }
}
