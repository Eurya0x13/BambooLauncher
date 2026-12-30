// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// Adapted from MochiDisplacement.kt. Keep the natural child size during a reveal.
use crate::design_system::{
    MotionPreset, MotionSpring,
    motion::{animation_frame, response::Spring},
    scaled_panel,
    tokens::{SPACE_S2, ui_length},
};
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

/// Two content slots separated by one moving boundary. Both participate in
/// flex layout, so intrinsic minimums and wrapping still apply at the extremes.
pub fn linked_split(
    id: impl Into<ElementId>,
    fraction: f32,
    leading: impl IntoElement,
    trailing: impl IntoElement,
) -> LinkedSplit {
    LinkedSplit {
        id: id.into(),
        fraction: fraction.clamp(0., 1.),
        leading: leading.into_any_element(),
        trailing: trailing.into_any_element(),
        middle: None,
        captions: None,
    }
}

#[derive(IntoElement)]
pub struct LinkedSplit {
    id: ElementId,
    fraction: f32,
    leading: AnyElement,
    trailing: AnyElement,
    middle: Option<(bool, AnyElement)>,
    captions: Option<[AnyElement; 2]>,
}

impl LinkedSplit {
    /// Align captions and values with the same moving gutters. Switching
    /// items_start/items_center on the entire column would jump on frame one.
    pub fn captions(mut self, leading: impl IntoElement, trailing: impl IntoElement) -> Self {
        self.captions = Some([leading.into_any_element(), trailing.into_any_element()]);
        self
    }

    /// Reserve one equal column for an optional readout. The outer readouts
    /// move out to the ends of the row as this column disappears.
    pub fn middle(mut self, visible: bool, content: impl IntoElement) -> Self {
        self.middle = Some((visible, content.into_any_element()));
        self
    }
}

fn weights(track: &mut MotionSpring, target: f32, now: Instant, snap: bool) -> [f32; 2] {
    // During a drag each frame can carry a new target. Spend the elapsed
    // interval on the previous trajectory before inheriting its velocity.
    track.sample(now, snap);
    track.aim(target, now, MotionPreset::Control, snap);
    let first = track.value().clamp(0., 1.);
    [first, 1. - first]
}

fn shares(pair: [f32; 2], presence: f32) -> [f32; 3] {
    // Taffy treats grow sums below one as partial free-space distribution.
    // Normalized thirds round across that boundary during motion and make the
    // outer columns jump by a fraction of the gap. Use three units throughout.
    let outer = 3. - presence;
    [pair[0] * outer, presence, pair[1] * outer]
}

impl RenderOnce for LinkedSplit {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let snap = cx.reduce_motion()
            || window.is_a11y_active()
            || !window.is_window_active()
            || !window.is_visible();
        let present = f32::from(self.middle.as_ref().is_some_and(|(show, _)| *show));
        let state = window.use_keyed_state(self.id, cx, |_, _| {
            Cell::new((
                MotionSpring::rest(self.fraction),
                MotionSpring::rest(present),
            ))
        });
        let (mut track, mut extra) = state.read(cx).get();
        let now = Instant::now();
        let pair = weights(&mut track, self.fraction, now, snap);
        let [presence, _] = weights(&mut extra, present, now, snap);
        let [first, middle, second] = shares(pair, presence);
        state.read(cx).set((track, extra));

        let [left, right] = self.captions.map_or([None, None], |pair| pair.map(Some));
        let slot = |weight, child: AnyElement, caption: Option<AnyElement>, before, after| {
            let line = |content: AnyElement| {
                div()
                    .flex()
                    .child(div().flex_grow(before))
                    // Preserve intrinsic width while the middle column disappears.
                    .child(div().flex_none().child(content))
                    .child(div().flex_grow(after))
            };
            div()
                .flex()
                .flex_col()
                .flex_basis(Pixels::ZERO)
                .flex_grow(weight)
                .children(caption.map(line))
                .child(line(child))
        };
        let outer = if self.middle.is_some() { presence } else { 1. };
        let gap = if presence > 0. {
            SPACE_S2 * ((1. + presence) * 0.5)
        } else {
            SPACE_S2
        };
        div()
            .relative()
            .flex()
            .flex_wrap()
            .items_center()
            .w_full()
            .justify_center()
            .gap(ui_length(gap))
            .child(slot(first, self.leading, left, outer, 1.))
            .children(self.middle.and_then(|(_, child)| {
                (presence > 0.).then(|| {
                    let cell = slot(middle, child, None, 1., 1.).opacity(entered(presence));
                    if presence < 1. {
                        cell.min_w_0().overflow_hidden()
                    } else {
                        cell
                    }
                })
            }))
            .child(slot(second, self.trailing, right, 1., outer))
            .children((track.running() || extra.running()).then(animation_frame))
    }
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
    fn optional_column_returns_all_of_its_space_to_the_pair() {
        assert_eq!(shares([0.5, 0.5], 1.), [1.; 3]);
        let [left, middle, right] = shares([0.8, 0.2], 0.);
        assert_eq!(middle, 0.);
        assert!((left / right - 4.).abs() < f32::EPSILON);
    }

    #[test]
    fn changing_columns_never_cross_the_partial_flex_growth_boundary() {
        for pair in [[0.5, 0.5], [0.8, 0.2]] {
            let mut previous = 0.;
            for step in 0..=1024 {
                let widths = shares(pair, step as f32 / 1024.);
                let total = widths.iter().sum::<f32>();
                assert!(total > 1. && (total - 3.).abs() < 1e-6);
                let middle = widths[1] / total;
                assert!(middle >= previous);
                previous = middle;
            }
        }
    }

    #[test]
    fn split_tracks_a_shared_edge_across_reversals_and_snaps_without_motion() {
        let now = Instant::now();
        let mut track = MotionSpring::rest(0.5);
        assert_eq!(weights(&mut track, 0.8, now, false), [0.5; 2]);
        let at = now + std::time::Duration::from_millis(90);
        let [a, b] = weights(&mut track, 0.8, at, false);
        assert!(a > 0.5 && a < 0.8 && b < 0.5);
        assert_eq!(a + b, 1.);
        let velocity = track.velocity();
        assert_eq!(weights(&mut track, 0.2, at, false), [a, b]);
        assert_eq!(track.velocity(), velocity);
        assert_eq!(weights(&mut track, 0., at, true), [0., 1.]);
        assert!(!track.running());
    }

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
