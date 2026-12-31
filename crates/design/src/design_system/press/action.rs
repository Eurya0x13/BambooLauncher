// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
//! ButtonCore's release tolerance for a fixed row of independent actions.
//! GPUI turns unclaimed finger movement into a pan even over a fixed footer.
//! Only a button with its own activation may claim this gesture.
use super::*;
use gpui_kit::{ClickEvent, FocusHandle, MouseClickEvent};

#[derive(Clone, Copy)]
pub(in crate::design_system) enum FixedButton {
    Regular,
    Hero,
}

impl FixedButton {
    fn accepts(self, bounds: Bounds<Pixels>, point: Point<Pixels>, scale: f32) -> bool {
        // MochiButtonDefaults.cancelSlop applies on release. Keep the seams of
        // the horizontal strip strict, including the launch/menu split.
        let tolerance = match self {
            Self::Regular => 48.,
            Self::Hero => 56.,
        };
        let slop = px(tolerance * scale);
        point.x >= bounds.left()
            && point.x < bounds.right()
            && point.y > bounds.top() - slop
            && point.y < bounds.bottom() + slop
    }
}

type Click = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

#[derive(Clone)]
pub(in crate::design_system) struct PressAction {
    kind: Option<FixedButton>,
    focus: FocusHandle,
    click: Click,
}

impl PressAction {
    pub(in crate::design_system) fn new(
        kind: Option<FixedButton>,
        focus: FocusHandle,
        click: Click,
    ) -> Self {
        Self { kind, focus, click }
    }

    fn activate(&self, event: ClickEvent, window: &mut Window, cx: &mut App) {
        self.focus.focus(window, cx);
        (self.click)(&event, window, cx);
        cx.stop_propagation();
    }

    pub(super) fn accepts(&self, bounds: Bounds<Pixels>, point: Point<Pixels>, scale: f32) -> bool {
        self.kind
            .is_some_and(|kind| kind.accepts(bounds, point, scale))
    }

    pub(super) fn fixed(&self) -> bool {
        self.kind.is_some()
    }

    pub(super) fn tap(&self, event: &gpui_kit::PointerEvent, window: &mut Window, cx: &mut App) {
        let click = if let Some(button) = event.button {
            let down = gpui_kit::MouseDownEvent {
                position: event.start_position,
                button,
                modifiers: window.modifiers(),
                click_count: event.click_count,
                first_mouse: false,
            };
            let up = gpui_kit::MouseUpEvent {
                position: event.position,
                button,
                modifiers: window.modifiers(),
                click_count: event.click_count,
            };
            ClickEvent::Mouse(MouseClickEvent { down, up })
        } else {
            ClickEvent::Touch(gpui_kit::TouchClickEvent {
                position: event.position,
                tap_count: 1,
                long_press: false,
            })
        };
        self.activate(click, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tolerance_is_scaled_and_never_reaches_into_the_next_action() {
        for scale in [0.88, 1., 1.5] {
            let p = |x, y| point(px(x * scale), px(y * scale));
            let bounds = Bounds::new(p(0., 0.), gpui_kit::size(px(100. * scale), px(44. * scale)));
            let regular = FixedButton::Regular;
            let hero = FixedButton::Hero;
            assert!(regular.accepts(bounds, p(50., -47.), scale));
            assert!(!regular.accepts(bounds, p(50., -49.), scale));
            assert!(hero.accepts(bounds, p(50., -55.), scale));
            assert!(!hero.accepts(bounds, p(50., -57.), scale));
            assert!(!hero.accepts(bounds, p(100., 22.), scale));
            assert!(!regular.accepts(bounds, p(-1., 22.), scale));
        }
    }
}
