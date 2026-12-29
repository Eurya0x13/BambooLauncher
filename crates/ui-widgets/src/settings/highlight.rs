// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// MochiListCard: prepaint all visible rows before drawing the card's highlight
// and adjacent separators. The card's G2 path is shared by every pressed row.
use super::{Button, Curve, SectionRule, palette, ui_length};
use gpui_kit::{
    AnyElement, App, Bounds, ContentMask, Element, ElementId, GlobalElementId, InspectorElementId,
    IntoElement, LayoutId, Pixels, Styled, Window, canvas, fill, point,
};
use std::{cell::RefCell, rc::Rc};

#[derive(Default)]
struct Frame {
    bounds: Bounds<Pixels>,
    pressed: Vec<(Bounds<Pixels>, f32)>,
}

impl Frame {
    fn rule_alpha(&self, y: Pixels) -> f32 {
        let hidden = self
            .pressed
            .iter()
            .filter(|(area, _)| area.top() <= y && y <= area.bottom())
            .map(|(_, amount)| *amount)
            .fold(0., f32::max);
        1. - hidden
    }
}

#[derive(Clone, Default)]
pub(super) struct Card(Rc<RefCell<Frame>>);

impl Card {
    pub(super) fn measure(&self) -> impl IntoElement + use<> {
        let frame = self.0.clone();
        canvas(
            move |bounds, _, _| {
                let mut frame = frame.borrow_mut();
                frame.bounds = bounds;
                frame.pressed.clear();
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
    }

    pub(super) fn row(
        &self,
        face: impl IntoElement,
        rule: Option<SectionRule>,
    ) -> impl IntoElement {
        Row {
            card: self.clone(),
            content: face.into_any_element(),
            rule,
        }
    }
}

struct Row {
    card: Card,
    content: AnyElement,
    rule: Option<SectionRule>,
}

impl Element for Row {
    type RequestLayoutState = f32;
    type PrepaintState = ();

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
    ) -> (LayoutId, f32) {
        Button::measure_row(&mut self.content, window, cx)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        amount: &mut f32,
        window: &mut Window,
        cx: &mut App,
    ) {
        if *amount > 0. {
            self.card.0.borrow_mut().pressed.push((bounds, *amount));
        }
        self.content.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        amount: &mut f32,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if *amount > 0. {
            let color = palette(cx).text.opacity(*amount * 0.1);
            let card = self.card.0.borrow().bounds;
            window.with_content_mask(Some(ContentMask { bounds }), |window| {
                Curve::Group.paint(card, color, window);
            });
        }
        self.content.paint(window, cx);
        let Some(rule) = &self.rule else {
            return;
        };
        let (extent, opacity) = SectionRule::coverage(window.scale_factor());
        let x = bounds.left() + ui_length(rule.inset).to_pixels(window.rem_size());
        let y = bounds.top();
        let alpha = self.card.0.borrow().rule_alpha(y);
        if alpha > 0. && bounds.right() > x {
            let line =
                Bounds::from_corners(point(x, y - extent), point(bounds.right(), y + extent));
            window.paint_quad(fill(line, palette(cx).divider().opacity(alpha * opacity)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::px;

    #[test]
    fn both_neighbouring_lines_follow_the_stronger_press() {
        let mut frame = Frame::default();
        let row = |y| Bounds::from_corners(point(px(0.), px(y)), point(px(320.), px(y + 52.)));
        frame.pressed.push((row(52.), 0.5));
        frame.pressed.push((row(104.), 0.75));
        assert_eq!(frame.rule_alpha(px(0.)), 1.);
        assert_eq!(frame.rule_alpha(px(52.)), 0.5);
        assert_eq!(frame.rule_alpha(px(104.)), 0.25);
        assert_eq!(frame.rule_alpha(px(156.)), 0.25);
        assert_eq!(frame.rule_alpha(px(208.)), 1.);
    }
}
