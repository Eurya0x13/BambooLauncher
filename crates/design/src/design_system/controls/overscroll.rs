//! Elastic vertical overflow. Keep GPUI's measured range and scrollbar stationary,
//! moving the painted viewport and its input geometry together inside the original clip.
mod physics;

use crate::design_system::motion::lost_mouse_press;
use gpui_kit::base::ScrollbarHandle;
use gpui_kit::{
    AnyElement, App, Bounds, ContentMask, Div, Element, ElementId, GlobalElementId, Hitbox,
    HitboxBehavior, InspectorElementId, IntoElement, LayoutId, ListState, MouseButton,
    MouseDownEvent, MouseExitEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, RenderOnce,
    ScrollEvent, ScrollHandle, ScrollSource, Stateful, StatefulInteractiveElement as _,
    TouchDragEvent, TouchPhase, UniformListScrollHandle, Window, point, px,
};
use physics::Motion;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Instant,
};

// Paint visits parents before their children. Short content can stretch on a
// standalone page, but an empty inner viewport must defer to its parent.
fn with_viewport(range: f32, paint: impl FnOnce(bool)) {
    thread_local! {
        static INSIDE_VIEWPORT: Cell<bool> = const { Cell::new(false) };
    }
    let nested = INSIDE_VIEWPORT.replace(true);
    paint(!nested || range > 0.);
    INSIDE_VIEWPORT.set(nested);
}

/// Attach a persistent scroll handle without adding a layout node.
pub fn elastic_viewport(content: Stateful<Div>) -> impl Element {
    ManagedViewport(content).into_element()
}

#[derive(IntoElement)]
struct ManagedViewport(Stateful<Div>);

impl RenderOnce for ManagedViewport {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let key = self.0.id().expect("stateful viewport has an id");
        let scroll = window.with_element_namespace(key, |window| {
            window.use_keyed_state("elastic-scroll-handle", cx, |_, _| ScrollHandle::new())
        });
        let handle = scroll.read(cx);
        Elastic::new(
            handle.clone(),
            self.0.overflow_y_scroll().track_scroll(handle),
        )
    }
}

pub fn elastic_scroll(scroll: &ScrollHandle, content: impl IntoElement) -> impl Element {
    Elastic::new(scroll.clone(), content)
}

pub(super) fn elastic_uniform(
    scroll: &UniformListScrollHandle,
    content: impl IntoElement,
) -> impl Element {
    let state = scroll.0.borrow();
    let mut list = Elastic::new(state.base_handle.clone(), content);
    list.repositioned = state.deferred_scroll_to_item.is_some();
    list
}

/// Wheel-only smoothing for controls that own pointer tracking and paint
/// selection against their scroll handle. Never translate past the range.
#[derive(Default)]
pub struct ClampedWheel(Motion);

impl ClampedWheel {
    pub fn reset(&mut self) {
        self.0 = Motion::default();
    }

    pub fn handle(
        &mut self,
        scroll: &ScrollHandle,
        event: &ScrollEvent,
        line: Pixels,
        window: &mut Window,
        cx: &mut App,
    ) {
        if cx.reduce_motion() || event.delta.precise() {
            self.reset();
            return;
        }
        let delta = event.delta.pixel_delta(line);
        let dy = f32::from(delta.y);
        if !dy.is_finite() || dy == 0. || delta.x.abs() > delta.y.abs() {
            return;
        }
        let now = Instant::now();
        let refresh = window
            .refresh_interval(cx)
            .unwrap_or(std::time::Duration::from_millis(16));
        let step = self.0.notch(dy, line.into(), now, refresh);
        self.update(scroll, Some(step), now);
        cx.stop_propagation();
        window.refresh();
    }

    /// Advance before computing both the rows and their selection overlay.
    pub fn advance(&mut self, scroll: &ScrollHandle, now: Instant, window: &Window) {
        if self.0.advancing() {
            self.update(scroll, None, now);
            if self.0.advancing() {
                window.request_animation_frame();
            }
        }
    }

    fn update(&mut self, scroll: &ScrollHandle, step: Option<f32>, now: Instant) {
        let mut offset = scroll.offset();
        let limit = f32::from(scroll.max_offset().y).max(0.);
        let height = scroll.bounds().size.height.into();
        let y = f32::from(offset.y).clamp(-limit, 0.);
        let next = match step {
            Some(dy) => self.0.pan(y, limit, height, dy, now, true),
            None => self.0.advance_wheel(y, limit, height, now),
        };
        if self.0.displaced() {
            self.reset();
        }
        offset.y = px(next);
        scroll.set_offset(offset);
    }
}

/// A virtual list can interrupt pending motion when replacing its results.
#[derive(Clone, Default)]
pub struct ElasticWheel(Rc<RefCell<Input>>);

impl ElasticWheel {
    pub fn is_active(&self) -> bool {
        self.0.borrow().motion.active()
    }

    pub fn reset(&self) {
        *self.0.borrow_mut() = Input::default();
    }
}

pub fn elastic_list(
    scroll: &ListState,
    content: impl IntoElement,
    wheel: ElasticWheel,
) -> impl Element {
    let mut list = Elastic::new(scroll.clone(), content);
    list.wheel = Some(wheel);
    list
}

impl Elastic {
    fn new(scroll: impl ScrollbarHandle, content: impl IntoElement) -> Self {
        let content = content.into_element();
        Self {
            key: content.id().unwrap_or_else(|| "scroll".into()),
            scroll: Rc::new(scroll),
            content: content.into_any(),
            wheel: None,
            repositioned: false,
        }
    }
}

struct Elastic {
    key: ElementId,
    scroll: Rc<dyn ScrollbarHandle>,
    content: AnyElement,
    wheel: Option<ElasticWheel>,
    repositioned: bool,
}

#[derive(Default)]
struct Input {
    motion: Motion,
    contact: Option<Contact>,
    momentum: bool,
    bounced: bool,
    tick: Option<Instant>,
}

struct Contact {
    start: Point<Pixels>,
    touch: bool,
    claimed: bool,
}

impl Input {
    fn begin(&mut self, start: Point<Pixels>, touch: bool) {
        self.motion.hold(Instant::now());
        self.momentum = false;
        self.bounced = false;
        self.contact = Some(Contact {
            start,
            touch,
            claimed: touch || self.motion.displaced(),
        });
    }

    fn drag_delta(
        &mut self,
        point: Point<Pixels>,
        touch: bool,
        start: f32,
        range: f32,
    ) -> Option<f32> {
        let contact = self.contact.as_mut().filter(|p| p.touch == touch)?;
        let delta = point - contact.start;
        let dy = f32::from(delta.y);
        if !contact.claimed {
            // Leave clicks, text selection and horizontal controls alone. A mouse
            // pull only starts at an edge, in the direction of the overshoot.
            if dy.abs() < 8. && delta.x.abs() < px(8.) {
                return None;
            }
            if delta.x.abs() > delta.y.abs()
                || (dy > 0. && start < -physics::RESIDUE)
                || (dy < 0. && start > -range + physics::RESIDUE)
            {
                self.contact = None;
                return None;
            }
            contact.claimed = true;
        }
        contact.start = point;
        Some(dy)
    }

    fn end(&mut self, touch: bool, cancel: bool) -> bool {
        let Some(contact) = self.contact.take_if(|p| p.touch == touch) else {
            return false;
        };
        self.motion.release(Instant::now(), cancel);
        contact.claimed
    }
}

struct Viewport {
    input: Rc<RefCell<Input>>,
    scroll: Rc<dyn ScrollbarHandle>,
    hit: Hitbox,
}

impl Viewport {
    fn range(&self) -> f32 {
        let height = self.scroll.viewport_bounds().size.height;
        f32::from(self.scroll.content_size().height - height).max(0.)
    }

    fn offset(&self) -> f32 {
        f32::from(self.scroll.offset().y).clamp(-self.range(), 0.)
    }

    fn pan(&self, input: &mut Input, before: f32, dy: f32, now: Instant, wheel: bool) {
        let y = input.motion.pan(
            before,
            self.range(),
            self.hit.size.height.into(),
            dy,
            now,
            wheel,
        );
        self.set_y(y);
    }

    fn set_y(&self, y: f32) {
        // Avoid resetting a virtual list's logical anchor on a normal scroll.
        let mut offset = self.scroll.offset();
        if offset.y != px(y) {
            offset.y = px(y);
            self.scroll.set_offset(offset);
        }
    }

    fn listen(self: &Rc<Self>, window: &mut Window, reduced: bool, list: bool) {
        // GPUI List uses a fixed 20 px line. Div and UniformList resolve the
        // inherited line height at paint time, before the input event runs.
        let line_height = if list { px(20.) } else { window.line_height() };
        let view = window.current_view();
        let area = self.clone();
        let mut before = None;
        window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
            // Observe the offset before GPUI scrolls. During bubbling the child has
            // already handled wheel acceleration, axis locking and its own listeners.
            if phase.capture() {
                before = area.hit.should_handle_scroll(window).then(|| area.offset());
                return;
            }
            let Some(start) = before.take() else { return };
            let delta = event.delta.pixel_delta(line_height);
            let mut dy = f32::from(delta.y);
            if delta.x.abs() > delta.y.abs() || !dy.is_finite() {
                return;
            }
            // GPUI scrolls every hovered ancestor unless the inner viewport
            // consumes the event. Contain even in-range and momentum steps.
            if dy != 0. && area.range() > 0. {
                cx.stop_propagation();
            }
            if reduced {
                return;
            }
            let mut input = area.input.borrow_mut();
            let now = Instant::now();
            if !event.delta.precise() {
                // Div leaves the pre-clamp offset in its handle. Reuse the
                // exact native step, including local text scaling. A translated
                // viewport can expose a gap where no child received the event.
                let applied = f32::from(area.scroll.offset().y) - start;
                if !list && applied != 0. {
                    dy = applied;
                }
                if dy != 0. {
                    let interval = window
                        .refresh_interval(cx)
                        .unwrap_or(std::time::Duration::from_millis(16));
                    let step = input.motion.notch(dy, line_height.into(), now, interval);
                    // Replace the native full step before the next layout. A
                    // second notch in the same frame only adds to the tail.
                    area.pan(&mut input, start, step, now, true);
                    cx.notify(view);
                    cx.stop_propagation();
                }
                return;
            }
            input.motion.interrupt_wheel();
            let wheel = event.source == ScrollSource::Pointer;
            let elapsed = input.tick.replace(now).map(|last| now.duration_since(last));
            if event.touch_phase == TouchPhase::Started {
                input.motion.hold(now);
                if cfg!(target_os = "android") && !wheel {
                    let tuning = crate::design_system::gesture_tuning(window);
                    input.motion.android_touch(
                        area.hit.size.height.into(),
                        tuning.max_fling_velocity,
                        window.scale_factor(),
                    );
                }
                input.momentum = false;
                input.bounced = false;
            }
            if !wheel && input.momentum {
                // GPUI emits momentum after Ended. Only the first unconsumed
                // velocity launches the spring. Later ticks must not push it again.
                let target = start + dy;
                let limit = area.range();
                let clamped = target.clamp(-limit, 0.);
                if target != clamped && dy != 0. {
                    if !input.bounced {
                        let dt = elapsed.unwrap_or(std::time::Duration::from_secs_f32(1. / 60.));
                        input.motion.impact(now, dt, dy, target - clamped);
                        input.bounced = true;
                    }
                    if cfg!(target_os = "android") {
                        // The viewport consumed the outward fling. GPUI must
                        // not keep scheduling ticks or catch the next tap.
                        window.stop_touch_momentum();
                        input.momentum = false;
                    }
                    area.set_y(clamped);
                    cx.notify(view);
                    cx.stop_propagation();
                }
                return;
            }
            let displaced = input.motion.displaced();
            area.pan(&mut input, start, dy, now, wheel);
            if matches!(event.touch_phase, TouchPhase::Ended | TouchPhase::Cancelled) {
                input
                    .motion
                    .release(now, wheel || event.touch_phase == TouchPhase::Cancelled);
                input.momentum = !wheel && event.touch_phase == TouchPhase::Ended;
                input.bounced = input.motion.displaced();
            }
            if displaced || input.motion.displaced() {
                cx.notify(view);
                cx.stop_propagation();
            }
        });

        if reduced {
            return;
        }

        let down = self.clone();
        window.on_mouse_event(move |e: &MouseDownEvent, phase, window, _| {
            if phase.bubble()
                && e.button == MouseButton::Left
                && !window.last_input_was_touch()
                && down.hit.is_hovered(window)
                // GPUI focusable rows prevent the default on down to keep focus.
                // Only a pointer capture reserves the following movement.
                && window.captured_hitbox().is_none()
            {
                down.input.borrow_mut().begin(e.position, false);
            }
        });
        let moving = self.clone();
        window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
            // Up may have gone to another window. A free move on return cancels a
            // mouse pull, but must never release the spring held by a finger.
            if e.pressed_button != Some(MouseButton::Left) {
                if phase.capture() && moving.input.borrow_mut().end(false, true) {
                    cx.notify(view);
                }
                return;
            }
            if phase.bubble()
                && !cx.has_active_drag()
                && window.captured_hitbox().is_none()
                && !window.default_prevented()
                && moving.drag(e.position, false)
            {
                cx.notify(view);
                cx.stop_propagation();
            }
        });

        // Normal touch panning belongs to GPUI. Only intercept a new down when
        // it catches a moving spring, so tapping to stop cannot activate a row.
        let touch = self.clone();
        window.on_mouse_event(move |e: &TouchDragEvent, phase, window, cx| {
            if !phase.bubble() {
                return;
            }
            if e.phase == TouchPhase::Started {
                if window.default_prevented()
                    || !touch.hit.is_hovered(window)
                    || !touch.input.borrow().motion.catching()
                {
                    return;
                }
                touch.input.borrow_mut().begin(e.position, true);
            } else if !touch
                .input
                .borrow()
                .contact
                .as_ref()
                .is_some_and(|p| p.touch)
            {
                return;
            } else if e.phase == TouchPhase::Moved {
                touch.drag(e.position, true);
            } else {
                touch
                    .input
                    .borrow_mut()
                    .end(true, e.phase == TouchPhase::Cancelled);
            }
            window.prevent_default();
            cx.stop_propagation();
            cx.notify(view);
        });
    }

    fn drag(&self, point: Point<Pixels>, touch: bool) -> bool {
        let mut input = self.input.borrow_mut();
        let start = self.offset();
        let Some(dy) = input.drag_delta(point, touch, start, self.range()) else {
            return false;
        };
        self.pan(&mut input, start, dy, Instant::now(), false);
        true
    }

    fn finish(self: &Rc<Self>, window: &mut Window) {
        let view = window.current_view();
        let up = self.clone();
        let mut claimed = false;
        window.on_mouse_event(move |e: &MouseUpEvent, phase, _, cx| {
            if e.button != MouseButton::Left {
                return;
            }
            if phase.capture() {
                claimed = up.input.borrow_mut().end(false, false);
                if claimed || up.input.borrow().motion.active() {
                    cx.notify(view);
                }
            } else if claimed {
                // Child controls cleared their pressed state in capture. Do not
                // turn a completed pull into a click when the row follows it.
                cx.stop_propagation();
            }
        });
        let exit = self.clone();
        window.on_mouse_event(move |e: &MouseExitEvent, phase, _, cx| {
            if phase.capture() && lost_mouse_press(e) && exit.input.borrow_mut().end(false, true) {
                cx.notify(view);
            }
        });
    }
}

impl Element for Elastic {
    type RequestLayoutState = Rc<RefCell<Input>>;
    type PrepaintState = Rc<Viewport>;

    fn id(&self) -> Option<ElementId> {
        None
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
        let state = if let Some(wheel) = &self.wheel {
            wheel.0.clone()
        } else {
            window.with_element_namespace(self.key.clone(), |window| {
                window
                    .use_keyed_state("elastic-y", cx, |_, _| ElasticWheel::default())
                    .read(cx)
                    .0
                    .clone()
            })
        };
        (self.content.request_layout(window, cx), state)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        if cx.reduce_motion() || self.repositioned {
            *state.borrow_mut() = Input::default();
        } else if !window.is_window_active() {
            let mut input = state.borrow_mut();
            input.end(false, true);
            input.end(true, true);
        }
        let viewport = Rc::new(Viewport {
            input: state.clone(),
            scroll: self.scroll.clone(),
            hit: window.insert_hitbox(bounds, HitboxBehavior::Normal),
        });
        let now = Instant::now();
        let height = bounds.size.height.into();
        let offset = {
            let mut input = state.borrow_mut();
            if input.motion.advancing() {
                let y =
                    input
                        .motion
                        .advance_wheel(viewport.offset(), viewport.range(), height, now);
                viewport.set_y(y);
            }
            let offset = input.motion.frame(now, height, false);
            if input.motion.active() && window.is_visible() && window.is_window_active() {
                window.request_animation_frame();
            }
            offset
        };
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            window.with_element_offset(point(px(0.), px(offset)), |window| {
                self.content.prepaint(window, cx);
            });
        });
        viewport
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        viewport: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let reduced = cx.reduce_motion();
        with_viewport(viewport.range(), |owns_scroll| {
            if owns_scroll {
                viewport.listen(window, reduced, self.wheel.is_some());
            } else {
                *viewport.input.borrow_mut() = Input::default();
            }
            window.with_content_mask(Some(ContentMask { bounds }), |window| {
                self.content.paint(window, cx);
            });
            if owns_scroll && !reduced {
                viewport.finish(window);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_scrollable_children_take_over_the_parent_gesture() {
        with_viewport(120., |page| {
            assert!(page);
            with_viewport(0., |short| assert!(!short));
            with_viewport(32., |results| {
                assert!(results);
                with_viewport(0., |empty| assert!(!empty));
            });
            with_viewport(0., |sibling| assert!(!sibling));
        });
        with_viewport(0., |standalone| assert!(standalone));
    }

    #[test]
    fn mouse_pull_starts_outward_at_either_edge_then_tracks_the_reversal() {
        let mut input = Input::default();
        let origin = point(px(0.), px(0.));
        for (edge, dy) in [(0., 16.), (-200., -16.)] {
            let target = point(px(0.), px(dy));
            input.begin(origin, false);
            assert_eq!(input.drag_delta(target, false, edge, 200.), Some(dy));
            assert_eq!(input.drag_delta(origin, false, edge, 200.), Some(-dy));
            assert!(input.end(false, false));

            input.begin(origin, false);
            assert_eq!(input.drag_delta(target, false, -100., 200.), None);
            assert!(!input.end(false, false));
        }
    }

    #[test]
    fn only_the_active_input_can_finish_a_pull() {
        for touch in [true, false] {
            let mut input = Input {
                contact: Some(Contact {
                    start: point(px(0.), px(0.)),
                    touch,
                    claimed: true,
                }),
                ..Default::default()
            };
            assert!(!input.end(!touch, true));
            assert!(input.contact.is_some());
            assert!(input.end(touch, false));
            assert!(input.contact.is_none());
            assert!(!input.end(touch, false));
        }
    }
}
