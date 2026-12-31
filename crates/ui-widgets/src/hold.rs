//! The original hit receives the entire hold even after opening an overlay.
use super::*;
use bamboo_design::pointer::hold_and_menu::{MenuEvent, PressSlide, Trigger, hold_and_menu};
use gpui_kit::{ElementId, HitboxBehavior, Point, RenderOnce, TouchPhase, canvas};
use std::rc::Rc;

type Action = Rc<dyn Fn(MenuEvent, &mut Window, &mut App)>;

#[derive(IntoElement)]
struct Observer {
    id: ElementId,
    action: Action,
}

pub fn on_hold(
    id: impl Into<ElementId>,
    action: impl Fn(Point<Pixels>, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    menu_hold(id, move |event, window, cx| {
        if event.phase == PressSlide::Open {
            action(event.position, window, cx);
        }
    })
}

pub fn on_hold_drag(
    id: impl Into<ElementId>,
    action: impl Fn(TouchPhase, Point<Pixels>, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    menu_hold(id, move |event, window, cx| {
        let phase = match event.phase {
            PressSlide::Open => TouchPhase::Started,
            PressSlide::Follow | PressSlide::Track => TouchPhase::Moved,
            PressSlide::Tap | PressSlide::Release => TouchPhase::Ended,
            PressSlide::Cancel => TouchPhase::Cancelled,
        };
        action(phase, event.position, window, cx);
    })
}

pub(crate) fn menu_hold(
    id: impl Into<ElementId>,
    action: impl Fn(MenuEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    Observer {
        id: id.into(),
        action: Rc::new(action),
    }
}

impl RenderOnce for Observer {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let action = self.action;
        div().id(self.id).absolute().inset_0().child(
            canvas(
                |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
                move |_, hit, window, _| {
                    hold_and_menu(&hit, Trigger::Hold, window, move |event, window, cx| {
                        action(event, window, cx);
                        true
                    });
                },
            )
            .absolute()
            .inset_0(),
        )
    }
}

pub fn dragged(start: Point<Pixels>, position: Point<Pixels>, slop: Pixels) -> bool {
    (position - start).magnitude() > f64::from(slop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::px;

    #[test]
    fn small_jitter_keeps_the_hold_but_a_diagonal_drag_cancels_it() {
        let start = point(px(15.), px(20.));
        assert!(!dragged(start, point(px(16.), px(19.)), px(8.)));
        assert!(dragged(start, point(px(21.), px(26.)), px(8.)));
        assert!(!dragged(start, point(px(21.), px(26.)), px(10.)));
    }
}
