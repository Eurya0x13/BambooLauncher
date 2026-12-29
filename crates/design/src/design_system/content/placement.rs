// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// Adapted from MochiDisplacement.kt. Keep the natural child size during a reveal.
use crate::design_system::{motion::response::Spring, scaled_panel, tokens::ui_length};
use gpui_kit::{
    AnyElement, App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId,
    InteractiveElement as _, IntoElement, LayoutId, ParentElement as _, Pixels, Point, RenderOnce,
    Styled as _, Window, base::ElementExt as _, div, point, px,
};
use std::{cell::Cell, time::Instant};

#[derive(Clone, Copy)]
pub enum Axis {
    Horizontal,
    Vertical,
}

#[derive(IntoElement)]
struct Room {
    id: ElementId,
    visible: bool,
    axis: Axis,
    child: AnyElement,
}

/// Include any gap in the child so the slot disappears completely when closed.
pub fn room(
    id: impl Into<ElementId>,
    visible: bool,
    axis: Axis,
    child: impl IntoElement,
) -> impl IntoElement {
    Room {
        id: id.into(),
        visible,
        axis,
        child: child.into_any_element(),
    }
}

fn entered(open: f32) -> f32 {
    let t = ((open - 0.35) / 0.65).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

struct RoomState {
    progress: Cell<Spring>,
    extent: Cell<Option<Pixels>>,
}

impl RenderOnce for Room {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let now = Instant::now();
        let goal = f32::from(self.visible);
        let state = window.use_keyed_state(self.id, cx, |_, _| RoomState {
            progress: Cell::new(Spring::rest(goal)),
            extent: Cell::new(None),
        });
        let data = state.read(cx);
        let mut spring = data.progress.get();
        if cx.reduce_motion() || window.is_a11y_active() {
            spring = Spring::rest(goal);
        } else {
            spring.advance(now, goal, 0.34, 0.86, 0.0005);
            if spring.running() {
                window.request_animation_frame();
            }
        }
        data.progress.set(spring);
        let open = spring.frame.position.max(0.);
        let alpha = entered(open);
        let scale = 0.86 + 0.14 * alpha;
        let mut clip = div().flex().flex_none();
        if !self.visible && open <= 0.001 {
            return clip.size(Pixels::ZERO);
        }
        let horizontal = matches!(self.axis, Axis::Horizontal);
        if open != 1. {
            let extent = data.extent.get().unwrap_or_default() * open;
            clip = if horizontal {
                clip.w(extent)
            } else {
                clip.h(extent)
            };
            clip = clip.overflow_hidden();
        }
        if !horizontal {
            clip = clip.flex_col().w_full();
        }
        let body = div()
            .flex_none()
            .opacity(alpha)
            .child(scaled_panel(self.child, scale))
            .on_prepaint(move |bounds, window, cx| {
                let extent = if horizontal {
                    bounds.size.width
                } else {
                    bounds.size.height
                };
                let measured = &state.read(cx).extent;
                // Do not feed scaled intermediate bounds back into the next layout.
                if scale == 1. || measured.get().is_none() {
                    let size = extent / scale;
                    if measured.replace(Some(size)) != Some(size) && open != 1. {
                        window.request_animation_frame();
                    }
                }
            });
        clip = clip.child(body);
        if !self.visible {
            clip = clip
                .relative()
                .child(div().absolute().inset_0().block_mouse_except_scroll());
        }
        clip
    }
}

/// Key by business identity rather than by list index. Only the placement moves.
pub fn shift(id: impl Into<ElementId>, child: impl IntoElement) -> impl Element {
    Shift {
        id: id.into(),
        child: child.into_any_element(),
    }
}

struct Shift {
    id: ElementId,
    child: AnyElement,
}

#[derive(Clone, Copy)]
struct Placement {
    origin: Point<Pixels>,
    x: Spring,
    y: Spring,
}

impl Placement {
    fn rest(origin: Point<Pixels>) -> Self {
        Self {
            origin,
            x: Spring::rest(0.),
            y: Spring::rest(0.),
        }
    }

    fn advance(&mut self, origin: Point<Pixels>, now: Instant, threshold: Pixels) -> bool {
        let delta = self.origin - origin;
        self.origin = origin;
        let dx = f32::from(delta.x);
        let dy = f32::from(delta.y);
        let moved = dx.hypot(dy) > f32::from(threshold);
        for (spring, delta) in [(&mut self.x, dx), (&mut self.y, dy)] {
            if moved {
                let pose = spring.frame;
                *spring = Spring::rest(pose.position + delta);
                spring.frame.velocity = pose.velocity;
            }
            spring.advance(now, 0., std::f32::consts::TAU / 341.5_f32.sqrt(), 0.86, 0.5);
        }
        self.x.running() || self.y.running()
    }
}

impl Element for Shift {
    type RequestLayoutState = gpui_kit::Entity<Cell<Option<Placement>>>;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let state = window.use_keyed_state("item-shift", cx, |_, _| Cell::new(None));
        (self.child.request_layout(window, cx), state)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let origin = bounds.origin - window.element_offset();
        let now = Instant::now();
        let mut pose = state
            .read(cx)
            .get()
            .unwrap_or_else(|| Placement::rest(origin));
        let threshold = ui_length(px(12.)).to_pixels(window.rem_size());
        if cx.reduce_motion() || window.is_a11y_active() {
            pose = Placement::rest(origin);
        } else if pose.advance(origin, now, threshold) {
            window.request_animation_frame();
        }
        state.read(cx).set(Some(pose));
        let offset = point(
            px(pose.x.frame.position.round()),
            px(pose.y.frame.position.round()),
        );
        window.with_element_offset(offset, |window| {
            self.child.prepaint(window, cx);
        });
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shift_observes_threshold_and_reorders_from_visible_origin() {
        let mut now = Instant::now();
        let xy = |x| point(px(x), px(0.));
        let mut p = Placement::rest(xy(0.));
        assert!(!p.advance(xy(12.), now, px(12.)));
        assert!(p.advance(xy(60.), now, px(12.)));
        assert_eq!(p.x.frame.position, -48.);
        now += std::time::Duration::from_millis(24);
        p.advance(xy(60.), now, px(12.));
        let previous = p.x.frame;
        p.advance(xy(20.), now, px(12.));
        assert_eq!(p.x.frame.velocity, previous.velocity);
        assert!((previous.position - p.x.frame.position + 40.).abs() < 0.001);
    }

    #[test]
    fn room_makes_space_before_showing_the_child() {
        assert_eq!(entered(0.35), 0.);
        assert_eq!(entered(1.), 1.);
    }
}
