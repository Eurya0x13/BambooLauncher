//! Position and editing depth are independent, so a reversal keeps the current pose.
use crate::design_system::{Spring, tokens::*};
use crate::desktop::page_scaffold::PageTurn;
use std::time::{Duration, Instant};

#[derive(Clone, Copy)]
pub(super) struct Transition {
    step: Spring,
    editing: bool,
    horizontal: Option<PageTurn>,
    vertical: Option<PageTurn>,
}

#[derive(Clone, Copy)]
pub(super) struct Frame {
    pub position: f32,
    pub step_elapsed: Option<Duration>,
    pub x: f32,
    pub y: f32,
    pub remaining: f32,
    pub moving: bool,
}

impl Transition {
    pub fn new(step: f32, edit: bool, now: Instant) -> Self {
        Self {
            step: Spring::rest(step, now),
            editing: edit,
            horizontal: None,
            vertical: None,
        }
    }

    pub fn update(&mut self, step: f32, edit: bool, now: Instant, reduced: bool) -> Frame {
        if reduced {
            *self = Self::new(step, edit, now);
        } else if self.step.target() != step {
            let direction = (step - self.step.target()).signum();
            self.horizontal = Some(PageTurn::start(
                self.horizontal,
                direction,
                now,
                MOTION_NORMAL,
            ));
            self.step = self.step.aim(step, now, MOTION_NORMAL);
        } else if edit != self.editing {
            let direction = if edit { 1. } else { -1. };
            self.vertical = Some(PageTurn::start(self.vertical, direction, now, MOTION_FAST));
        }
        self.editing = edit;

        let horizontal = self.horizontal.and_then(|turn| turn.pose(now));
        let vertical = self.vertical.and_then(|turn| turn.pose(now));
        let (x, x_fade) = horizontal.unwrap_or_default();
        let (y, y_fade) = vertical.unwrap_or_default();

        let step_elapsed = self.step.moving(now).then(|| self.step.elapsed(now));
        Frame {
            position: self.step.position(now).clamp(0., 2.),
            step_elapsed,
            x,
            y,
            remaining: x_fade.max(y_fade),
            moving: step_elapsed.is_some() || horizontal.is_some() || vertical.is_some(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn step_reversal_starts_at_the_visible_marker_and_returns_to_rest() {
        let start = Instant::now();
        let mut animation = Transition::new(0., false, start);
        let first = animation.update(2., false, start, false);
        assert_eq!(first.x, 1.);
        let reverse = start + Duration::from_millis(36);
        let visible = animation.update(2., false, reverse, false);
        let back = animation.update(0., false, reverse, false);
        assert_eq!(visible.position, back.position);
        assert_eq!(visible.x, back.x);
        assert_eq!(visible.remaining, back.remaining);
        let redirected = animation.update(0., false, reverse + MOTION_NORMAL / 2, false);
        assert!(redirected.x < 0.);
        let rest = animation.update(0., false, reverse + MOTION_NORMAL, false);
        assert_eq!(rest.remaining, 0.);
        assert!(!rest.moving);
    }

    #[test]
    fn back_from_a_settled_step_animates_in_the_opposite_direction() {
        let start = Instant::now();
        let mut animation = Transition::new(2., false, start);
        let back = animation.update(1., false, start, false);
        assert!(back.moving);
        assert_eq!(back.x, -1.);
        assert_eq!(back.position, 2.);

        let settled = animation.update(1., false, start + MOTION_NORMAL * 2, false);
        assert!(!settled.moving);
        assert_eq!(settled.position, 1.);
        assert_eq!(settled.x, 0.);
    }

    #[test]
    fn editing_keeps_the_marker_still_and_reduce_motion_cancels_both_axes() {
        let start = Instant::now();
        let mut animation = Transition::new(2., false, start);
        let edit = animation.update(2., true, start, false);
        assert_eq!(edit.position, 2.);
        assert_eq!(edit.y, 1.);
        let rest = animation.update(0., false, start + Duration::from_millis(20), true);
        assert_eq!(rest.position, 0.);
        assert_eq!(rest.remaining, 0.);
        assert!(!rest.moving);
    }
}
