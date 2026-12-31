//! A synchronous prepaint scope records only viewport ancestry. No pointer
//! state survives outside the window's bound target chain.
use super::*;

thread_local! {
    static PARENT: RefCell<Option<Rc<Viewport>>> = const { RefCell::new(None) };
}

pub(super) fn parent() -> Option<Rc<Viewport>> {
    PARENT.with_borrow(Clone::clone)
}

pub(super) fn with_parent(viewport: Rc<Viewport>, paint: impl FnOnce()) {
    struct Restore(Option<Rc<Viewport>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            PARENT.set(self.0.take());
        }
    }

    let _restore = Restore(PARENT.replace(Some(viewport)));
    paint();
}

fn split(offset: f32, limit: f32, delta: f32) -> (f32, f32) {
    let target = offset + delta;
    let next = target.clamp(-limit, 0.);
    (next, target - next)
}

impl Viewport {
    pub(super) fn root(&self) -> &Self {
        let mut area = self;
        while let Some(parent) = &area.parent {
            area = parent;
        }
        area
    }

    /// The child has already received GPUI's full step in bubble phase.
    /// Recompute from its capture offset and apply only the remainder upward.
    pub(super) fn distribute(&self, mut offset: f32, mut delta: f32, cx: &mut App) -> (f32, f32) {
        let mut area = self;
        while let Some(parent) = &area.parent {
            let (next, rest) = split(offset, area.range(), delta);
            area.set_y(next);
            if next != offset {
                cx.notify(area.view);
            }
            delta = rest;
            area = parent;
            offset = area.offset();
        }
        (offset, delta)
    }

    pub(super) fn touch_scroll(
        &self,
        start: f32,
        dy: f32,
        phase: TouchPhase,
        reduced: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        let root = self.root();
        let limit = root.range();
        if reduced {
            let (offset, rest) = self.distribute(start, dy, cx);
            let (next, excess) = split(offset, limit, rest);
            root.set_y(next);
            // There is no edge spring to take over this outward fling.
            // Stop only after all scrollable ancestors have had their turn.
            if excess != 0. && phase == TouchPhase::Moved {
                window.stop_touch_momentum();
            }
            if next != offset {
                cx.notify(root.view);
            }
            return;
        }

        let mut input = root.input.borrow_mut();
        let now = Instant::now();
        let elapsed = input
            .tick
            .replace(now)
            .map(|t| now.saturating_duration_since(t));
        let height = root.hit.size.height.into();
        input.motion.interrupt_wheel();
        if phase == TouchPhase::Started {
            input.motion.hold(now);
            if cfg!(target_os = "android") {
                let tuning = crate::design_system::gesture_tuning(window);
                input.motion.android_touch(
                    height,
                    tuning.max_fling_velocity,
                    window.scale_factor(),
                );
            }
            input.momentum = false;
            input.bounced = false;
            input.contact = None;
        }
        let displaced = input.motion.displaced();
        let available = if !input.momentum && displaced {
            input.motion.unwind(height, dy)
        } else {
            dy
        };
        let (offset, rest) = self.distribute(start, available, cx);
        if input.momentum {
            let (next, excess) = split(offset, limit, rest);
            root.set_y(next);
            if excess != 0. && dy != 0. {
                if !input.bounced {
                    let dt = elapsed.unwrap_or(std::time::Duration::from_secs_f32(1. / 60.));
                    input.motion.impact(now, dt, dy, excess);
                    input.bounced = true;
                }
                window.stop_touch_momentum();
                input.momentum = false;
            }
            if next != offset || excess != 0. {
                cx.notify(root.view);
            }
            return;
        }
        root.pan(&mut input, offset, rest, now, false);
        if matches!(phase, TouchPhase::Ended | TouchPhase::Cancelled) {
            input.motion.release(now, phase == TouchPhase::Cancelled);
            input.momentum = phase == TouchPhase::Ended;
            input.bounced = input.motion.displaced();
        }
        if rest != 0. || displaced || input.motion.displaced() {
            cx.notify(root.view);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_nested_viewport_consumes_only_its_available_distance() {
        for (sign, child, parent) in [(1., -10., -20.), (-1., -90., -180.)] {
            let (c, rest) = split(child, 100., sign * 42.);
            let (p, excess) = split(parent, 200., rest);
            assert_eq!(c - child, sign * 10.);
            assert_eq!(p - parent, sign * 20.);
            assert_eq!(excess, sign * 12.);
            assert_eq!(c - child + (p - parent) + excess, sign * 42.);
        }
    }

    #[test]
    fn empty_middle_list_passes_the_remainder_to_a_scrollable_ancestor() {
        let (_, rest) = split(-4., 50., 14.);
        let (_, rest) = split(0., 0., rest);
        assert_eq!(split(-40., 100., rest), (-30., 0.));
        assert_eq!(split(-20., 50., -10.), (-30., 0.));
    }

    #[test]
    fn reverse_releases_android_stretch_before_moving_the_inner_list() {
        let mut motion = Motion::default();
        motion.android_touch(400., 6000., 2.);
        motion.pan(0., 80., 400., 25., Instant::now(), false);
        assert_eq!(split(0., 120., motion.unwind(400., -15.)), (0., 0.));
        assert_eq!(split(0., 120., motion.unwind(400., -22.)), (-12., 0.));
        assert!(!motion.displaced() && !motion.active());
    }
}
