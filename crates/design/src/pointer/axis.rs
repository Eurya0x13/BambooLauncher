use crate::design_system::{AxisDrag, gesture_tuning};
use gpui_kit::{
    App, Hitbox, MouseButton, Pixels, PointerEvent, PointerKind, PointerPass, TouchId, TouchPhase,
    Window,
};
use std::{
    cell::Cell,
    rc::{Rc, Weak},
};

#[derive(Clone, Copy)]
struct Active {
    id: TouchId,
    owned: bool,
}

impl Active {
    fn preview(self, direction: Option<AxisDrag>, phase: TouchPhase) -> bool {
        !self.owned && direction.is_none() && phase == TouchPhase::Moved
    }

    // A coalesced Up may be the first sample outside slop. Neither a tap
    // nor a drag started. Once owned, a stroke can reverse on either axis.
    fn rejects(self, axis: AxisDrag, direction: Option<AxisDrag>, phase: TouchPhase) -> bool {
        !self.owned && direction.is_some_and(|d| phase == TouchPhase::Ended || d != axis)
    }
}

/// Prepare on Down. A rejected sample leaves the parent free to scroll.
#[track_caller]
pub fn axis_drag(
    hit: &Hitbox,
    axis: AxisDrag,
    window: &mut Window,
    mut handle: impl FnMut(&PointerEvent, &mut Window, &mut App) -> bool + 'static,
) {
    observe(hit, axis, false, window, move |event, _, window, cx| {
        handle(event, window, cx)
    });
}

/// A scrubber's own timer must acquire the same pointer before showing a
/// selection or issuing feedback. A cancelled timer cannot claim a later press.
pub struct HoldClaim {
    preview: bool,
    slop: Pixels,
    id: TouchId,
    state: Weak<Cell<Option<Active>>>,
}

impl HoldClaim {
    /// The same window-pixel radius used by this stroke's axis recognizer.
    pub fn slop(&self) -> Pixels {
        self.slop
    }

    pub fn try_claim(self, window: &mut Window) -> bool {
        let Some(state) = self.state.upgrade() else {
            return false;
        };
        if !window.is_window_active()
            || !window.is_visible()
            || !state.get().is_some_and(|s| s.id == self.id && !s.owned)
            || !window.claim_pointer_move(self.id)
        {
            return false;
        }
        state.set(Some(Active {
            id: self.id,
            owned: true,
        }));
        true
    }
}

/// Also deliver sub-slop moves for visual feedback. When the second argument
/// is true, do not consume the pointer, write values, or activate the control.
#[track_caller]
pub fn axis_drag_with_preview(
    hit: &Hitbox,
    axis: AxisDrag,
    window: &mut Window,
    mut handle: impl FnMut(&PointerEvent, bool, &mut Window, &mut App) -> bool + 'static,
) {
    observe(hit, axis, true, window, move |event, claim, window, cx| {
        handle(event, claim.preview, window, cx)
    });
}

/// Stationary holds may take over a scrubber, regardless of the next axis.
#[track_caller]
pub fn axis_drag_with_hold(
    hit: &Hitbox,
    axis: AxisDrag,
    window: &mut Window,
    handle: impl FnMut(&PointerEvent, HoldClaim, &mut Window, &mut App) -> bool + 'static,
) {
    observe(hit, axis, true, window, handle);
}

#[track_caller]
fn observe(
    hit: &Hitbox,
    axis: AxisDrag,
    include_preview: bool,
    window: &mut Window,
    mut handle: impl FnMut(&PointerEvent, HoldClaim, &mut Window, &mut App) -> bool + 'static,
) {
    let active = Rc::new(Cell::new(None::<Active>));
    let touch_slop = gesture_tuning(window).touch_slop;
    let mouse_slop = AxisDrag::mouse_slop(f32::from(window.rem_size()) / 16.);
    window.on_pointer(hit, move |e, pass, window, cx| {
        use TouchPhase::*;
        if pass == PointerPass::Initial {
            return;
        }
        let touch = e.kind == PointerKind::Touch;
        let slop = if touch { touch_slop } else { mouse_slop };
        let claim = |preview| HoldClaim {
            preview,
            slop,
            id: e.id,
            state: Rc::downgrade(&active),
        };
        if e.phase == Started && pass == PointerPass::Main {
            if active.get().is_some()
                || e.down_consumed()
                || !window.is_window_active()
                || (!touch && e.button != Some(MouseButton::Left))
                || !handle(e, claim(false), window, cx)
            {
                return;
            }
            let id = e.id;
            active.set(Some(Active { id, owned: false }));
            return;
        }
        let Some(mut stroke) = active.get().filter(|s| s.id == e.id) else {
            return;
        };
        let direction = AxisDrag::dominant(e.position - e.start_position, slop);
        let rejected = stroke.rejects(axis, direction, e.phase);
        if rejected && e.phase == Ended {
            e.consume_down();
        }
        if e.phase == Cancelled
            || !window.is_window_active()
            || rejected
            || (!stroke.owned && (e.move_consumed() || e.down_consumed()))
        {
            active.set(None);
            let mut cancel = e.clone();
            cancel.event.phase = Cancelled;
            handle(&cancel, claim(false), window, cx);
            return;
        }
        if pass != PointerPass::Main {
            return;
        }
        let preview = stroke.preview(direction, e.phase);
        if preview && !include_preview {
            return;
        }
        if !handle(e, claim(preview), window, cx) {
            active.set(None);
            return;
        }
        if !stroke.owned && (direction.is_some() || e.move_consumed()) {
            stroke.owned = true;
            e.consume_move();
        }
        active.set((e.phase != Ended).then_some(stroke));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn previews_end_at_takeover_and_never_restart_when_crossing_the_origin() {
        use TouchPhase::{Ended, Moved};
        let mut stroke = Active {
            id: TouchId(1),
            owned: false,
        };
        assert!(stroke.preview(None, Moved));
        assert!(!stroke.preview(None, Ended));
        assert!(!stroke.preview(Some(AxisDrag::Horizontal), Moved));
        stroke.owned = true;
        assert!(!stroke.preview(None, Moved));
    }

    #[test]
    fn only_a_claimed_stroke_can_end_far_away_or_cross_the_other_axis() {
        use AxisDrag::{Horizontal, Vertical};
        use TouchPhase::{Ended, Moved};
        let mut stroke = Active {
            id: TouchId(1),
            owned: false,
        };
        for (axis, cross) in [(Horizontal, Vertical), (Vertical, Horizontal)] {
            stroke.owned = false;
            assert!(!stroke.rejects(axis, None, Ended));
            assert!(!stroke.rejects(axis, Some(axis), Moved));
            assert!(stroke.rejects(axis, Some(cross), Moved));
            assert!(stroke.rejects(axis, Some(axis), Ended));
            assert!(stroke.rejects(axis, Some(cross), Ended));

            stroke.owned = true;
            assert!(!stroke.rejects(axis, Some(cross), Moved));
            assert!(!stroke.rejects(axis, Some(cross), Ended));
            assert!(!stroke.rejects(axis, Some(axis), Ended));
        }
    }
}
